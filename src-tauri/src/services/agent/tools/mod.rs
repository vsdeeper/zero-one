//! 工具 trait、注册表与只读工具。

mod ask_question;
mod discard_plan;
mod editor;
mod glob;
mod grep;
mod list_dir;
mod read_file;
mod run_shell;
pub mod sandbox;
pub mod sensitive;
mod start_plan;
mod submit_plan;
mod update_plan_step;

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex};

use async_trait::async_trait;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::dto::agent::{RunMode, ToolResultMetaDto};
use crate::services::agent::events::EventSink;
use crate::services::agent::interaction::InteractionBroker;
use crate::services::agent::outside::OutsideAccess;
use crate::services::agent::paths::AgentPaths;
use crate::services::agent::plan::SharedPlan;
use crate::services::agent::steer::SteerQueue;
use crate::services::llm::ToolDefinition;

pub use sandbox::{resolve_for_read, resolve_for_write, resolve_in_workspace, FileTarget};

/// 一次顶层轮次里是否在执行当前计划，以及执行相关的一次性提示状态。
#[derive(Debug, Default)]
pub struct PlanTurnState {
    attempted: AtomicBool,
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

    pub fn mark_changes_notified(&self) {
        self.changes_notified.store(true, Ordering::SeqCst);
    }

    pub fn attempted(&self) -> bool {
        self.attempted.load(Ordering::SeqCst)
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

/// 工具访问级别，供权限策略和子 agent 取子集
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    Write,
    Execute,
    Plan,
    Interact,
}

/// 工具执行结果；失败也交回模型，不中断循环
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub output: String,
    pub is_error: bool,
    pub meta: Option<ToolResultMetaDto>,
    /// 不展示的调用（前置拒绝、超时后被跳过）不广播工具事件
    pub hidden: bool,
    /// 提问卡结构化作答，写入条目供历史还原
    pub question_answers: Option<Vec<crate::dto::agent::QuestionAnswerDto>>,
}

impl ToolOutput {
    pub fn ok(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            is_error: false,
            meta: None,
            hidden: false,
            question_answers: None,
        }
    }

    pub fn error(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            is_error: true,
            meta: None,
            hidden: false,
            question_answers: None,
        }
    }

    pub fn hidden_error(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            is_error: true,
            meta: None,
            hidden: true,
            question_answers: None,
        }
    }

    pub fn with_meta(mut self, meta: ToolResultMetaDto) -> Self {
        self.meta = Some(meta);
        self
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
    pub call_id: String,
    pub paths: Arc<AgentPaths>,
    pub outside: Arc<OutsideAccess>,
    pub interaction: Arc<InteractionBroker>,
    pub steer: Option<SteerQueue>,
    /// 当前工作区标识，区外授权按它分开保存
    pub workspace_id: String,
}

impl ToolContext {
    pub fn for_call(&self, call_id: &str) -> Self {
        let mut cloned = self.clone();
        cloned.call_id = call_id.to_string();
        cloned
    }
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

    /// 只读批次并发前按调用顺序完成区外审批；执行时仍会复核。
    async fn preauthorize(&self, _ctx: &ToolContext, _args: &Value) -> Result<(), ToolOutput> {
        Ok(())
    }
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

    /// 主 agent 的完整注册表；运行模式决定哪些工具进入模型请求。
    pub fn agent() -> Self {
        let mut registry = Self::readonly();
        registry.register(Arc::new(editor::EditFile));
        registry.register(Arc::new(editor::WriteFile));
        registry.register(Arc::new(run_shell::RunShell));
        registry.register(Arc::new(ask_question::AskQuestion));
        registry.register(Arc::new(submit_plan::SubmitPlan));
        registry.register(Arc::new(discard_plan::DiscardPlan));
        registry.register(Arc::new(start_plan::StartPlan));
        registry.register(Arc::new(update_plan_step::UpdatePlanStep));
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

    /// 按工具名筛选，保持原顺序
    pub fn filter(&self, keep: impl Fn(&str) -> bool) -> Self {
        Self {
            tools: self
                .tools
                .iter()
                .filter(|tool| keep(tool.name()))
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

/// `list_dir` 与 `glob` 单次返回的条目上限
const PATH_RESULT_LIMIT: usize = 1000;

/// 拼接结果行；超出上限时在末尾追加截断提示，前缀供界面识别
fn join_results(mut lines: Vec<String>, truncated_hint: Option<&str>) -> String {
    if let Some(hint) = truncated_hint {
        lines.push(format!("[结果已截断] {hint}"));
    }
    lines.join("\n")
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

    fn context(root: &std::path::Path) -> ToolContext {
        ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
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
    async fn glob_keeps_newest_matches_over_limit() {
        let dir = tempfile::tempdir().unwrap();
        let oldest = dir.path().join("a-old.txt");
        std::fs::write(&oldest, "").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&oldest)
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        for index in 0..PATH_RESULT_LIMIT {
            std::fs::write(dir.path().join(format!("f{index}.txt")), "").unwrap();
        }
        let output = ToolRegistry::readonly()
            .all()
            .execute(&context(dir.path()), "glob", r#"{"pattern":"*.txt"}"#)
            .await;
        assert!(!output.is_error, "{}", output.output);
        let lines: Vec<_> = output.output.lines().collect();
        assert_eq!(lines.len(), PATH_RESULT_LIMIT + 1);
        assert!(!lines.contains(&"a-old.txt"));
        assert!(lines[PATH_RESULT_LIMIT].starts_with("[结果已截断]"));
    }

    #[tokio::test]
    async fn grep_caps_matches_and_supports_file_filter() {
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
        let lines: Vec<_> = output.output.lines().collect();
        assert_eq!(lines.len(), 201);
        assert!(output.output.contains("src/a.rs:1:needle 0"));
        assert!(lines[200].starts_with("[结果已截断]"));
        assert!(!output.output.contains("ignored"));

        std::fs::write(
            dir.path().join("src/long.rs"),
            format!("{}needle{}\n", "前".repeat(2000), "后".repeat(2000)),
        )
        .unwrap();
        let clipped = tools
            .execute(
                &context(dir.path()),
                "grep",
                r#"{"pattern":"needle","path":"src/long.rs"}"#,
            )
            .await;
        let text = clipped.output.strip_prefix("src/long.rs:1:").unwrap();
        assert!(text.contains("needle"));
        assert!(text.starts_with('…') && text.ends_with('…'));
        assert_eq!(text.chars().count(), 502);

        std::fs::write(dir.path().join("src/exact.rs"), "needle\n".repeat(200)).unwrap();
        let exact = tools
            .execute(
                &context(dir.path()),
                "grep",
                r#"{"pattern":"needle","path":"src/exact.rs"}"#,
            )
            .await;
        assert_eq!(exact.output.lines().count(), 200);
        assert!(!exact.output.contains("[结果已截断]"));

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
    async fn grep_reads_approved_outside_directory_and_file() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("note.txt"), "outside needle\n").unwrap();
        let ctx = context(dir.path());
        ctx.outside.record_read_grant(
            &ctx.workspace_id,
            outside.path(),
            crate::dto::agent::ApprovalScope::Directory,
        );
        let tools = ToolRegistry::readonly().all();
        let directory = tools
            .execute(
                &ctx,
                "grep",
                &serde_json::json!({
                    "pattern": "outside needle",
                    "path": outside.path().to_string_lossy(),
                })
                .to_string(),
            )
            .await;
        assert!(!directory.is_error, "{}", directory.output);
        assert!(directory.output.contains("outside needle"));

        let file = outside.path().join("solo.txt");
        std::fs::write(&file, "solo needle\n").unwrap();
        ctx.outside.record_read_grant(
            &ctx.workspace_id,
            &file,
            crate::dto::agent::ApprovalScope::File,
        );
        let single = tools
            .execute(
                &ctx,
                "grep",
                &serde_json::json!({
                    "pattern": "solo needle",
                    "path": file.to_string_lossy(),
                })
                .to_string(),
            )
            .await;
        assert!(!single.is_error, "{}", single.output);
        assert!(single.output.contains("solo needle"));
    }

    #[tokio::test]
    async fn grep_skips_symlink_escaping_approved_outside_directory() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let leaked = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("keep.txt"), "kept needle\n").unwrap();
        std::fs::write(leaked.path().join("secret.txt"), "leaked needle\n").unwrap();
        let link = outside.path().join("alias.txt");
        if !link_file(&leaked.path().join("secret.txt"), &link) {
            return;
        }
        let ctx = context(dir.path());
        ctx.outside.record_read_grant(
            &ctx.workspace_id,
            outside.path(),
            crate::dto::agent::ApprovalScope::Directory,
        );
        let output = ToolRegistry::readonly()
            .all()
            .execute(
                &ctx,
                "grep",
                &serde_json::json!({
                    "pattern": "needle",
                    "path": outside.path().to_string_lossy(),
                })
                .to_string(),
            )
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("kept needle"));
        assert!(!output.output.contains("leaked needle"));
    }

    #[tokio::test]
    async fn grep_skips_workspace_file_symlink_pointing_outside() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("keep.txt"), "kept needle\n").unwrap();
        std::fs::write(outside.path().join("secret.txt"), "leaked needle\n").unwrap();
        let link = dir.path().join("alias.txt");
        if !link_file(&outside.path().join("secret.txt"), &link) {
            return;
        }
        let output = ToolRegistry::readonly()
            .all()
            .execute(&context(dir.path()), "grep", r#"{"pattern":"needle"}"#)
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("kept needle"));
        assert!(!output.output.contains("leaked needle"));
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
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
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
