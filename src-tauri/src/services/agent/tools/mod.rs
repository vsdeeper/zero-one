//! 工具 trait、注册表与只读工具。

mod glob;
mod grep;
mod list_dir;
mod read_file;
mod sandbox;

use std::path::PathBuf;
use std::sync::Arc;

use async_trait::async_trait;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::services::llm::ToolDefinition;

pub use sandbox::resolve_in_workspace;

pub const READ_GUIDANCE: &str =
    "查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。";

/// 工具访问级别，供权限策略和子 agent 取子集
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    ReadOnly,
    Write,
    Execute,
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
#[derive(Debug, Clone)]
pub struct ToolContext {
    /// 当前工作区可写根目录；只读工具默认也限制在此目录内
    pub workspace_root: PathBuf,
    /// 本会话附加的额外只读根；M2 为空
    pub extra_read_roots: Vec<PathBuf>,
    pub cancel: CancellationToken,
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

    fn context(root: &std::path::Path) -> ToolContext {
        ToolContext {
            workspace_root: root.to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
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
            .contains(READ_GUIDANCE));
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

    #[tokio::test]
    async fn unknown_tool_and_invalid_json_return_errors() {
        let tools = ToolRegistry::readonly().all();
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext {
            workspace_root: dir.path().to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
        };
        let unknown = tools.execute(&ctx, "write_file", "{}").await;
        assert!(unknown.is_error);
        assert!(unknown.output.contains("未知工具"));
        let invalid = tools.execute(&ctx, "read_file", "{").await;
        assert!(invalid.is_error);
        assert!(invalid.output.contains("JSON"));
    }
}
