//! 工具 trait、注册表与只读工具。

mod discard_plan;
mod editor;
mod glob;
mod grep;
mod list_dir;
mod read_file;
mod sandbox;
mod start_plan;
mod submit_plan;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::dto::agent::RunMode;
use crate::services::agent::events::EventSink;
use crate::services::agent::plan::SharedPlan;
use crate::services::llm::ToolDefinition;

pub use sandbox::{resolve_for_read, resolve_in_workspace, FileTarget};

/// 一次顶层轮次里是否尝试过计划任务、是否已真正执行工作区写入。
#[derive(Debug, Default)]
pub struct PlanTurnState {
    attempted: AtomicBool,
    executed: AtomicBool,
    changes_notified: AtomicBool,
    require_start: AtomicBool,
}

impl PlanTurnState {
    pub fn mark_attempted(&self) {
        self.attempted.store(true, Ordering::SeqCst);
    }

    /// 点「执行」的这一轮在 start_plan 成功前不能改工作区。
    pub fn require_start_before_write(&self) {
        self.require_start.store(true, Ordering::SeqCst);
    }

    pub fn requires_start_before_write(&self) -> bool {
        self.require_start.load(Ordering::SeqCst)
    }

    pub fn mark_executed(&self) {
        self.attempted.store(true, Ordering::SeqCst);
        self.executed.store(true, Ordering::SeqCst);
    }

    pub fn mark_changes_notified(&self) {
        self.changes_notified.store(true, Ordering::SeqCst);
    }

    pub fn attempted(&self) -> bool {
        self.attempted.load(Ordering::SeqCst)
    }

    pub fn executed(&self) -> bool {
        self.executed.load(Ordering::SeqCst)
    }

    pub fn changes_notified(&self) -> bool {
        self.changes_notified.load(Ordering::SeqCst)
    }
}

/// 把计划期间读过且已变化的工作区文件整理成给模型的说明。
pub fn changed_files_notice(changed: &[ChangedFile], root: &Path) -> String {
    let mut text = String::from("计划期间读过且状态已变化的工作区文件：");
    for item in changed {
        let display = item
            .path
            .strip_prefix(root)
            .unwrap_or(&item.path)
            .to_string_lossy()
            .replace('\\', "/");
        text.push_str("\n- ");
        text.push_str(&display);
        match item.reason {
            ChangedFileReason::Modified => {}
            ChangedFileReason::Missing => text.push_str("（已删除）"),
            ChangedFileReason::Unreadable => text.push_str("（无法读取或已不是文件）"),
        }
    }
    text
}

/// 所有主 agent 都提供的基础只读工具，顺序也是请求中的固定顺序。
pub const READONLY_TOOL_NAMES: [&str; 4] = ["read_file", "list_dir", "glob", "grep"];
/// 计划刷新阶段必须先重新读取并提交计划，因此暂时隐藏写工具。
pub const REFRESH_HIDDEN_TOOLS: [&str; 2] = ["write_file", "edit_file"];

/// 计划模式仍用通用写工具维护计划文件，但其他目标在广播工具事件前直接拒绝。
pub async fn plan_write_precheck(
    ctx: &ToolContext,
    name: &str,
    arguments: &str,
) -> Option<ToolOutput> {
    if ctx.mode != RunMode::Plan || !matches!(name, "write_file" | "edit_file") {
        return None;
    }
    let Ok(Value::Object(args)) = serde_json::from_str::<Value>(arguments) else {
        return None;
    };
    let path = args.get("path")?.as_str()?;
    match sandbox::resolve_for_write(ctx, path).await {
        Ok((_, sandbox::FileTarget::Plan)) => None,
        Ok((_, sandbox::FileTarget::Workspace)) => {
            Some(ToolOutput::error("计划模式只能修改当前计划文件"))
        }
        Err(message) => Some(ToolOutput::error(message)),
    }
}

/// 按运行模式、是否存在当前计划及刷新阶段计算本轮允许的工具名单。
pub fn agent_tool_names(
    mode: RunMode,
    has_plan: bool,
    refresh_required: bool,
) -> Vec<&'static str> {
    let mut names = READONLY_TOOL_NAMES.to_vec();
    match mode {
        RunMode::Ask => {}
        RunMode::Plan if has_plan => {
            names.extend(["edit_file", "write_file", "submit_plan", "discard_plan"])
        }
        RunMode::Plan => {}
        RunMode::Execute => {
            names.extend(["edit_file", "write_file"]);
            if has_plan {
                names.extend(["submit_plan", "discard_plan", "start_plan"]);
            }
        }
    }
    if refresh_required {
        names.retain(|name| !REFRESH_HIDDEN_TOOLS.contains(name));
    }
    names
}

/// 工具访问级别，供权限策略和子 agent 取子集
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    Write,
    Execute,
    Plan,
}

/// 工具执行结果；失败也交回模型，不中断循环
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub output: String,
    pub is_error: bool,
}

impl ToolOutput {
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            is_error: false,
        }
    }

    pub fn error(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            is_error: true,
        }
    }
}

/// 工具运行上下文：可写根与取消令牌由调用方传入，不读全局配置
#[derive(Debug)]
pub struct ReadState {
    files: StdMutex<HashMap<PathBuf, ReadFingerprint>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReadFingerprint {
    len: u64,
    hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangedFileReason {
    Modified,
    Missing,
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: PathBuf,
    pub reason: ChangedFileReason,
}

impl ReadState {
    pub fn new() -> Self {
        Self {
            files: StdMutex::new(HashMap::new()),
        }
    }

    pub fn record(&self, path: &Path, bytes: &[u8]) {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let fingerprint = ReadFingerprint {
            len: bytes.len() as u64,
            hash: hasher.finish(),
        };
        self.files
            .lock()
            .expect("读取记录锁 poisoned")
            .insert(path.to_path_buf(), fingerprint);
    }

    pub fn is_fresh(&self, path: &Path, bytes: &[u8]) -> bool {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let current = ReadFingerprint {
            len: bytes.len() as u64,
            hash: hasher.finish(),
        };
        self.files
            .lock()
            .expect("读取记录锁 poisoned")
            .get(path)
            .is_some_and(|recorded| recorded == &current)
    }

    pub fn has_record(&self, path: &Path) -> bool {
        self.files
            .lock()
            .expect("读取记录锁 poisoned")
            .contains_key(path)
    }

    pub fn forget(&self, path: &Path) {
        self.files.lock().expect("读取记录锁 poisoned").remove(path);
    }

    pub fn changed_files(&self, root: &Path) -> Vec<ChangedFile> {
        let files = self.files.lock().expect("读取记录锁 poisoned");
        let root = comparable_path(root);
        files
            .iter()
            .filter_map(|(path, recorded)| {
                if !crate::services::workspace::is_same_or_within(&comparable_path(path), &root) {
                    return None;
                }
                let current = match std::fs::read(path) {
                    Ok(bytes) => bytes,
                    Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                        return Some(ChangedFile {
                            path: path.clone(),
                            reason: ChangedFileReason::Missing,
                        });
                    }
                    Err(_) => {
                        return Some(ChangedFile {
                            path: path.clone(),
                            reason: ChangedFileReason::Unreadable,
                        });
                    }
                };
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                current.hash(&mut hasher);
                let fingerprint = ReadFingerprint {
                    len: current.len() as u64,
                    hash: hasher.finish(),
                };
                (fingerprint != *recorded).then(|| ChangedFile {
                    path: path.clone(),
                    reason: ChangedFileReason::Modified,
                })
            })
            .collect()
    }
}

impl Default for ReadState {
    fn default() -> Self {
        Self::new()
    }
}

/// 比较工作区归属时统一成可核对的路径；文件已删除时退回父目录再拼回文件名。
fn comparable_path(path: &Path) -> PathBuf {
    if let Ok(canonical) = std::fs::canonicalize(path) {
        return crate::services::workspace::clean_path(&canonical);
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name()) {
        if let Ok(canonical_parent) = std::fs::canonicalize(parent) {
            return crate::services::workspace::clean_path(&canonical_parent.join(name));
        }
    }
    crate::services::workspace::clean_path(path)
}

#[derive(Debug, Clone)]
pub struct PlanContext {
    pub path: PathBuf,
    pub record: SharedPlan,
}

#[derive(Clone)]
pub struct ToolContext {
    /// 当前工作区可写根目录；只读工具默认也限制在此目录内
    pub workspace_root: PathBuf,
    /// 本会话附加的额外只读根；M2 为空
    pub extra_read_roots: Vec<PathBuf>,
    pub cancel: CancellationToken,
    pub mode: RunMode,
    pub current_plan: Option<PlanContext>,
    pub read_state: Arc<ReadState>,
    pub plan_turn: Arc<PlanTurnState>,
    pub events: Option<EventSink>,
}

impl std::fmt::Debug for ToolContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ToolContext")
            .field("workspace_root", &self.workspace_root)
            .field("mode", &self.mode)
            .field("has_plan", &self.current_plan.is_some())
            .finish()
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn parameters(&self) -> Value;
    fn access(&self) -> Access;
    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput;
}

/// 工具注册表
#[derive(Clone, Default)]
pub struct ToolRegistry {
    tools: Vec<Arc<dyn Tool>>,
}

impl ToolRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// M2 的四个只读工具
    pub fn readonly() -> Self {
        let mut registry = Self::new();
        registry.register(Arc::new(read_file::ReadFile));
        registry.register(Arc::new(list_dir::ListDir));
        registry.register(Arc::new(glob::GlobTool));
        registry.register(Arc::new(grep::GrepTool));
        registry
    }

    /// M3 的完整注册表；运行模式决定哪些工具进入模型请求。
    pub fn agent() -> Self {
        let mut registry = Self::readonly();
        registry.register(Arc::new(editor::EditFile));
        registry.register(Arc::new(editor::WriteFile));
        registry.register(Arc::new(submit_plan::SubmitPlan));
        registry.register(Arc::new(discard_plan::DiscardPlan));
        registry.register(Arc::new(start_plan::StartPlan));
        registry
    }

    pub fn register(&mut self, tool: Arc<dyn Tool>) {
        self.tools.push(tool);
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.iter().find(|tool| tool.name() == name).cloned()
    }

    /// 按访问级别取子集
    pub fn subset_by_access(&self, access: Access) -> ToolSet {
        ToolSet {
            tools: self
                .tools
                .iter()
                .filter(|tool| tool.access() == access)
                .cloned()
                .collect(),
        }
    }

    /// 按名称取子集，保持注册顺序
    pub fn subset_by_names(&self, names: &[&str]) -> ToolSet {
        ToolSet {
            tools: self
                .tools
                .iter()
                .filter(|tool| names.contains(&tool.name()))
                .cloned()
                .collect(),
        }
    }

    pub fn all(&self) -> ToolSet {
        ToolSet {
            tools: self.tools.clone(),
        }
    }
}

/// agent 可用的工具子集
#[derive(Clone, Default)]
pub struct ToolSet {
    tools: Vec<Arc<dyn Tool>>,
}

impl ToolSet {
    /// 测试用：直接放入指定工具
    #[cfg(test)]
    pub fn from_tools(tools: Vec<Arc<dyn Tool>>) -> Self {
        Self { tools }
    }

    pub fn is_empty(&self) -> bool {
        self.tools.is_empty()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools.iter().find(|tool| tool.name() == name).cloned()
    }

    pub fn definitions(&self) -> Vec<ToolDefinition> {
        self.tools
            .iter()
            .map(|tool| ToolDefinition {
                name: tool.name().to_string(),
                description: tool.description().to_string(),
                parameters: tool.parameters(),
            })
            .collect()
    }

    pub fn contains_only_readonly(&self) -> bool {
        self.tools
            .iter()
            .all(|tool| tool.access() == Access::ReadOnly)
    }

    pub fn without(&self, names: &[&str]) -> Self {
        Self {
            tools: self
                .tools
                .iter()
                .filter(|tool| !names.contains(&tool.name()))
                .cloned()
                .collect(),
        }
    }

    /// 执行一次工具调用；未知工具、参数不是合法 JSON 都返回错误结果
    pub async fn execute(&self, ctx: &ToolContext, name: &str, arguments: &str) -> ToolOutput {
        let Some(tool) = self.get(name) else {
            return ToolOutput::error(format!("未知工具 {name}"));
        };
        let args = if arguments.trim().is_empty() {
            Value::Object(Default::default())
        } else {
            match serde_json::from_str::<Value>(arguments) {
                Ok(value) => value,
                Err(err) => return ToolOutput::error(format!("工具参数不是合法的 JSON: {err}")),
            }
        };
        if ctx.cancel.is_cancelled() {
            return ToolOutput::error("本轮已中断，未执行该工具");
        }
        tool.run(ctx, args).await
    }
}

fn string_arg(args: &Value, key: &str) -> Result<Option<String>, ToolOutput> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value.clone())),
        Some(_) => Err(ToolOutput::error(format!("参数 {key} 必须是字符串"))),
    }
}

fn required_string(args: &Value, key: &str) -> Result<String, ToolOutput> {
    match string_arg(args, key)? {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ToolOutput::error(format!("缺少必填参数 {key}"))),
    }
}

fn relative_display(root: &std::path::Path, path: &std::path::Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

fn cancelled_output() -> ToolOutput {
    ToolOutput::error("本轮已中断，工具执行已停止")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_subsets_by_access_and_name() {
        let registry = ToolRegistry::readonly();
        let readonly = registry.subset_by_access(Access::ReadOnly);
        let names: Vec<_> = readonly
            .definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["read_file", "list_dir", "glob", "grep"]);
        assert!(registry.subset_by_access(Access::Write).is_empty());
        let subset = registry.subset_by_names(&["grep", "read_file"]);
        let names: Vec<_> = subset
            .definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert_eq!(names, vec!["read_file", "grep"]);
    }

    #[test]
    fn mode_tool_names_follow_mode_plan_and_refresh_restrictions() {
        assert_eq!(
            agent_tool_names(RunMode::Ask, true, false),
            vec!["read_file", "list_dir", "glob", "grep"]
        );
        assert_eq!(
            agent_tool_names(RunMode::Plan, true, false),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "edit_file",
                "write_file",
                "submit_plan",
                "discard_plan"
            ]
        );
        assert_eq!(
            agent_tool_names(RunMode::Execute, false, false),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "edit_file",
                "write_file"
            ]
        );
        assert_eq!(
            agent_tool_names(RunMode::Execute, true, false),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "edit_file",
                "write_file",
                "submit_plan",
                "discard_plan",
                "start_plan"
            ]
        );
        assert_eq!(
            agent_tool_names(RunMode::Execute, true, true),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "submit_plan",
                "discard_plan",
                "start_plan"
            ]
        );
    }

    fn context(root: &std::path::Path) -> ToolContext {
        ToolContext {
            workspace_root: root.to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: crate::dto::agent::RunMode::Execute,
            current_plan: None,
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(PlanTurnState::default()),
            events: None,
        }
    }

    #[cfg(windows)]
    fn link_dir(target: &std::path::Path, link: &std::path::Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    fn link_dir(target: &std::path::Path, link: &std::path::Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[cfg(windows)]
    fn link_file(target: &std::path::Path, link: &std::path::Path) -> bool {
        std::os::windows::fs::symlink_file(target, link).is_ok()
    }

    #[cfg(not(windows))]
    fn link_file(target: &std::path::Path, link: &std::path::Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[tokio::test]
    async fn glob_returns_all_matches_sorted_by_modified_time() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src/nested")).unwrap();
        std::fs::write(dir.path().join(".gitignore"), "skip.rs\n").unwrap();
        std::fs::write(dir.path().join("src/old.rs"), "fn old() {}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(dir.path().join("src/nested/new.rs"), "fn new() {}").unwrap();
        std::fs::write(dir.path().join("skip.rs"), "").unwrap();
        std::fs::write(dir.path().join("readme.md"), "").unwrap();
        for index in 0..320 {
            std::fs::write(dir.path().join(format!("src/many{index}.rs")), "").unwrap();
        }
        let tools = ToolRegistry::readonly().all();
        let output = tools
            .execute(&context(dir.path()), "glob", r#"{"pattern":"*.rs"}"#)
            .await;
        assert!(!output.is_error, "{}", output.output);
        let lines: Vec<_> = output.output.lines().collect();
        assert_eq!(lines.len(), 322);
        assert!(!output.output.contains("skip.rs"));
        assert!(!output.output.contains("readme.md"));
        let old = lines.iter().position(|line| *line == "src/old.rs").unwrap();
        let new = lines
            .iter()
            .position(|line| *line == "src/nested/new.rs")
            .unwrap();
        assert!(new < old);

        let nested = tools
            .execute(
                &context(dir.path()),
                "glob",
                r#"{"pattern":"src/nested/*.rs"}"#,
            )
            .await;
        assert_eq!(nested.output, "src/nested/new.rs");
    }

    #[tokio::test]
    async fn grep_returns_all_matches_with_file_filter_and_full_lines() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored.txt\n").unwrap();
        std::fs::write(dir.path().join("ignored.txt"), "needle ignored\n").unwrap();
        let long = format!("needle {}", "x".repeat(5000));
        let mut content = String::new();
        for index in 0..400 {
            content.push_str(&format!("needle {index}\n"));
        }
        content.push_str(&long);
        content.push('\n');
        std::fs::write(dir.path().join("src/a.rs"), &content).unwrap();
        std::fs::write(dir.path().join("src/b.txt"), "Needle text\n").unwrap();
        let tools = ToolRegistry::readonly().all();

        let output = tools
            .execute(&context(dir.path()), "grep", r#"{"pattern":"needle"}"#)
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert_eq!(output.output.lines().count(), 401);
        assert!(output.output.contains("src/a.rs:1:needle 0"));
        assert!(output.output.contains(&long));
        assert!(!output.output.contains("ignored"));

        let filtered = tools
            .execute(
                &context(dir.path()),
                "grep",
                r#"{"pattern":"needle","glob":"*.txt","case_insensitive":true}"#,
            )
            .await;
        assert_eq!(filtered.output, "src/b.txt:1:Needle text");

        let invalid = tools
            .execute(&context(dir.path()), "grep", r#"{"pattern":"("}"#)
            .await;
        assert!(invalid.is_error);
        assert!(tools
            .get("grep")
            .unwrap()
            .description()
            .contains(
                "查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。"
            ));
    }

    #[tokio::test]
    async fn grep_follows_workspace_file_symlink() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.txt"), "linked needle\n").unwrap();
        let link = dir.path().join("alias.txt");
        if !link_file(&dir.path().join("note.txt"), &link) {
            return;
        }
        let tools = ToolRegistry::readonly().all();
        let output = tools
            .execute(
                &context(dir.path()),
                "grep",
                r#"{"pattern":"linked needle"}"#,
            )
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("note.txt:1:linked needle"));
        assert!(output.output.contains("alias.txt:1:linked needle"));
    }

    #[tokio::test]
    async fn symlink_escape_is_rejected_and_directory_cycle_terminates() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "outside secret").unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        std::fs::write(dir.path().join("src/a.txt"), "inside needle\n").unwrap();

        let escape = dir.path().join("escape");
        if link_dir(outside.path(), &escape) {
            let tools = ToolRegistry::readonly().all();
            let read = tools
                .execute(
                    &context(dir.path()),
                    "read_file",
                    r#"{"path":"escape/secret.txt"}"#,
                )
                .await;
            assert!(read.is_error, "{}", read.output);
            assert!(read.output.contains("工作区之外"));
            let listed = tools.execute(&context(dir.path()), "list_dir", "{}").await;
            assert!(!listed.output.contains("secret.txt"));
            let found = tools
                .execute(&context(dir.path()), "grep", r#"{"pattern":"secret"}"#)
                .await;
            assert!(!found.output.contains("outside secret"));
        }

        let cycle = dir.path().join("src").join("loop");
        if link_dir(dir.path(), &cycle) {
            let tools = ToolRegistry::readonly().all();
            let listed = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                tools.execute(&context(dir.path()), "list_dir", "{}"),
            )
            .await
            .expect("符号链接循环导致目录遍历无法结束");
            assert!(!listed.is_error);
            assert!(listed.output.contains("src/a.txt"));

            let found = tokio::time::timeout(
                std::time::Duration::from_secs(10),
                tools.execute(&context(dir.path()), "glob", r#"{"pattern":"*.txt"}"#),
            )
            .await
            .expect("符号链接循环导致 glob 无法结束");
            assert!(found.output.contains("src/a.txt"));
        }
    }

    #[tokio::test]
    async fn dangling_directory_symlink_cycle_returns() {
        let dir = tempfile::tempdir().unwrap();
        let left = dir.path().join("left");
        let right = dir.path().join("right");
        // 互指且目标都不是真实目录时 canonicalize 失败，解析必须自己停住
        if !link_dir(&right, &left) || !link_dir(&left, &right) {
            return;
        }
        let tools = ToolRegistry::readonly().all();
        let listed = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tools.execute(&context(dir.path()), "list_dir", r#"{"path":"left"}"#),
        )
        .await
        .expect("互指目录链接导致路径解析无法结束");
        assert!(listed.is_error, "{}", listed.output);

        let read = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            tools.execute(&context(dir.path()), "read_file", r#"{"path":"left"}"#),
        )
        .await
        .expect("互指目录链接导致路径解析无法结束");
        assert!(read.is_error, "{}", read.output);
    }

    #[test]
    fn changed_files_include_deleted_and_unreadable_targets() {
        let dir = tempfile::tempdir().unwrap();
        let deleted = dir.path().join("deleted.txt");
        let replaced = dir.path().join("replaced.txt");
        std::fs::write(&deleted, "old").unwrap();
        std::fs::write(&replaced, "old").unwrap();
        let state = ReadState::new();
        state.record(&deleted, b"old");
        state.record(&replaced, b"old");
        std::fs::remove_file(&deleted).unwrap();
        std::fs::remove_file(&replaced).unwrap();
        std::fs::create_dir(&replaced).unwrap();

        let changed = state.changed_files(dir.path());
        assert!(changed
            .iter()
            .any(|item| { item.path == deleted && item.reason == ChangedFileReason::Missing }));
        assert!(changed
            .iter()
            .any(|item| { item.path == replaced && item.reason == ChangedFileReason::Unreadable }));
    }

    #[tokio::test]
    async fn unknown_tool_and_invalid_json_return_errors() {
        let tools = ToolRegistry::readonly().all();
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            workspace_root: dir.path().to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: crate::dto::agent::RunMode::Execute,
            current_plan: None,
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(PlanTurnState::default()),
            events: None,
        };
        let unknown = tools.execute(&ctx, "write_file", "{}").await;
        assert!(unknown.is_error);
        assert!(unknown.output.contains("未知工具"));
        let invalid = tools.execute(&ctx, "read_file", "{").await;
        assert!(invalid.is_error);
        assert!(invalid.output.contains("JSON"));
    }
}
