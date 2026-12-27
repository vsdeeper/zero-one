use async_trait::async_trait;
use ignore::WalkBuilder;
use serde_json::{json, Value};

use super::sandbox::{ensure_exists, resolve_in_workspace};
use super::{
    cancelled_output, relative_display, string_arg, Access, Tool, ToolContext, ToolOutput,
};

pub struct ListDir;

#[async_trait]
impl Tool for ListDir {
    fn name(&self) -> &'static str {
        "list_dir"
    }

    fn description(&self) -> &'static str {
        "列出工作区内某个目录下的全部层级和条目，遵守 .gitignore。不限制深度和条目数。目录以 / 结尾。path 省略时列出工作区根目录。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "要列出的目录，相对于工作区根目录；省略时为工作区根目录" }
            }
        })
    }

    fn access(&self) -> Access {
        Access::ReadOnly
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let path_arg = match string_arg(&args, "path") {
            Ok(value) => value.unwrap_or_else(|| ".".to_string()),
            Err(output) => return output,
        };
        let path = match resolve_in_workspace(ctx, &path_arg) {
            Ok(path) => path,
            Err(message) => return ToolOutput::error(message),
        };
        if let Err(message) = ensure_exists(&path, &path_arg) {
            return ToolOutput::error(message);
        }
        if !path.is_dir() {
            return ToolOutput::error(format!("{path_arg} 不是目录"));
        }
        let ctx = ctx.clone();
        match tokio::task::spawn_blocking(move || list(&ctx, &path, &path_arg)).await {
            Ok(output) => output,
            Err(err) => ToolOutput::error(format!("列出目录失败: {err}")),
        }
    }
}

fn list(ctx: &ToolContext, path: &std::path::Path, display: &str) -> ToolOutput {
    let root = crate::services::workspace::normalize_for_compare(&ctx.workspace_root);
    let mut entries = Vec::new();
    let walker = WalkBuilder::new(path)
        .hidden(false)
        .follow_links(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .require_git(false)
        .parents(true)
        .filter_entry(|entry| entry.file_name() != ".git")
        .sort_by_file_path(|a, b| a.cmp(b))
        .build();
    for entry in walker {
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                entries.push(format!("[无法读取: {err}]"));
                continue;
            }
        };
        if entry.depth() == 0 {
            continue;
        }
        let mut shown = relative_display(&root, entry.path());
        if entry.file_type().is_some_and(|kind| kind.is_dir()) {
            shown.push('/');
        }
        entries.push(shown);
    }
    if entries.is_empty() {
        return ToolOutput::ok(format!(
            "{display} 是空目录，或其中的条目都被 .gitignore 忽略"
        ));
    }
    ToolOutput::ok(entries.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn lists_all_levels_and_respects_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".gitignore"), "ignored/\n*.log\n").unwrap();
        std::fs::create_dir_all(dir.path().join("src/deep/deeper")).unwrap();
        std::fs::write(dir.path().join("src/deep/deeper/a.rs"), "a").unwrap();
        std::fs::create_dir_all(dir.path().join("ignored")).unwrap();
        std::fs::write(dir.path().join("ignored/x.txt"), "x").unwrap();
        std::fs::write(dir.path().join("debug.log"), "x").unwrap();
        for index in 0..350 {
            std::fs::write(dir.path().join(format!("src/f{index}.txt")), "x").unwrap();
        }
        let ctx = ToolContext {
            workspace_root: dir.path().to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: crate::dto::agent::RunMode::Execute,
            current_plan: None,
            read_state: std::sync::Arc::new(crate::services::agent::tools::ReadState::new()),
            plan_turn: std::sync::Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        };
        let output = ListDir.run(&ctx, json!({})).await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("src/deep/deeper/a.rs"));
        assert!(output.output.contains("src/deep/deeper/"));
        assert!(output.output.contains("src/f349.txt"));
        assert!(!output.output.contains("ignored/"));
        assert!(!output.output.contains("debug.log"));
        assert!(output.output.contains(".gitignore"));
    }
}
