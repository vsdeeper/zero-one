use async_trait::async_trait;
use ignore::WalkBuilder;
use serde_json::{json, Value};

use super::sandbox::{ensure_exists, resolve_for_read, FileTarget};
use super::sensitive;
use super::{
    cancelled_output, join_results, relative_display, string_arg, Access, Tool, ToolContext,
    ToolOutput, PATH_RESULT_LIMIT,
};
use crate::dto::agent::ApprovalScope;
use crate::services::agent::permission;

pub struct ListDir;

#[async_trait]
impl Tool for ListDir {
    fn name(&self) -> &'static str {
        "list_dir"
    }

    fn description(&self) -> &'static str {
        "列出某个目录下的全部层级和条目，遵守 .gitignore，绕过涉密位置。不限制深度，最多返回 1000 条，超出时优先保留浅层条目并提示缩小目录。目录以 / 结尾。工作区内直接列出，区外目录需要用户审批。path 省略时列出工作区根目录。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "要列出的目录，相对于工作区根目录或绝对路径；省略时为工作区根目录" }
            }
        })
    }

    fn access(&self) -> Access {
        Access::ReadOnly
    }

    async fn preauthorize(&self, ctx: &ToolContext, args: &Value) -> Result<(), ToolOutput> {
        let path_arg = string_arg(args, "path")?;
        let path_arg = path_arg.unwrap_or_else(|| ".".to_string());
        let (path, target) = resolve_for_read(ctx, &path_arg)
            .await
            .map_err(ToolOutput::error)?;
        ensure_exists(&path, &path_arg).map_err(ToolOutput::error)?;
        if !path.is_dir() {
            return Err(ToolOutput::error(format!("{path_arg} 不是目录")));
        }
        if target == FileTarget::Outside {
            permission::authorize_outside_read(ctx, &path, ApprovalScope::Directory).await?;
        }
        Ok(())
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let path_arg = match string_arg(&args, "path") {
            Ok(value) => value.unwrap_or_else(|| ".".to_string()),
            Err(output) => return output,
        };
        let (path, target) = match resolve_for_read(ctx, &path_arg).await {
            Ok(value) => value,
            Err(message) => return ToolOutput::error(message),
        };
        if let Err(message) = ensure_exists(&path, &path_arg) {
            return ToolOutput::error(message);
        }
        if !path.is_dir() {
            return ToolOutput::error(format!("{path_arg} 不是目录"));
        }
        if target == FileTarget::Outside {
            if let Err(output) =
                permission::authorize_outside_read(ctx, &path, ApprovalScope::Directory).await
            {
                return output;
            }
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
    let paths = ctx.paths.clone();
    let mut entries: Vec<(usize, String)> = Vec::new();
    let walker = WalkBuilder::new(path)
        .hidden(false)
        .follow_links(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .ignore(true)
        .require_git(false)
        .parents(true)
        .filter_entry(move |entry| {
            entry.file_name() != ".git"
                && !sensitive::is_blocked_for_traversal(entry.path(), &paths)
        })
        .sort_by_file_path(|a, b| a.cmp(b))
        .build();
    for entry in walker {
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        let entry = match entry {
            Ok(entry) => entry,
            Err(err) => {
                entries.push((err.depth().unwrap_or(1), format!("[无法读取: {err}]")));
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
        entries.push((entry.depth(), shown));
    }
    if entries.is_empty() {
        return ToolOutput::ok(format!(
            "{display} 是空目录，或其中的条目都被 .gitignore 忽略"
        ));
    }
    let total = entries.len();
    if total <= PATH_RESULT_LIMIT {
        return ToolOutput::ok(join_results(
            entries.into_iter().map(|(_, shown)| shown).collect(),
            None,
        ));
    }
    // 深度优先遍历直接截断会只剩靠前的子树，按层级挑选后再恢复原顺序
    let mut picked: Vec<usize> = (0..total).collect();
    picked.sort_by_key(|&index| entries[index].0);
    picked.truncate(PATH_RESULT_LIMIT);
    picked.sort_unstable();
    let kept = picked
        .into_iter()
        .map(|index| std::mem::take(&mut entries[index].1))
        .collect();
    let hint = format!(
        "共 {total} 条，只返回较浅层级的 {PATH_RESULT_LIMIT} 条。请指定更具体的子目录重新列出，或改用 glob 查找。"
    );
    ToolOutput::ok(join_results(kept, Some(&hint)))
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

    #[tokio::test]
    async fn keeps_shallow_entries_over_limit() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        for index in 0..PATH_RESULT_LIMIT {
            std::fs::write(dir.path().join(format!("a/f{index}.txt")), "").unwrap();
        }
        std::fs::write(dir.path().join("z.txt"), "").unwrap();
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
            read_state: std::sync::Arc::new(crate::services::agent::tools::ReadState::new()),
            plan_turn: std::sync::Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        };
        let output = ListDir.run(&ctx, json!({})).await;
        let lines: Vec<_> = output.output.lines().collect();
        assert_eq!(lines.len(), PATH_RESULT_LIMIT + 1);
        assert_eq!(lines[0], "a/");
        assert_eq!(lines[PATH_RESULT_LIMIT - 1], "z.txt");
        assert!(lines[PATH_RESULT_LIMIT].starts_with("[结果已截断]"));
    }
}
