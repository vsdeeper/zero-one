use std::time::SystemTime;

use async_trait::async_trait;
use globset::{Glob, GlobMatcher};
use ignore::WalkBuilder;
use serde_json::{json, Value};

use super::sandbox::{ensure_exists, resolve_for_read, FileTarget};
use super::sensitive;
use super::{
    cancelled_output, join_results, relative_display, required_string, string_arg, Access, Tool,
    ToolContext, ToolOutput, PATH_RESULT_LIMIT,
};
use crate::dto::agent::ApprovalScope;
use crate::services::agent::permission;

pub struct GlobTool;

#[async_trait]
impl Tool for GlobTool {
    fn name(&self) -> &'static str {
        "glob"
    }

    fn description(&self) -> &'static str {
        "按文件名模式查找文件，结果按修改时间从新到旧排序，遵守 .gitignore，绕过涉密位置。最多返回最新的 1000 条，超出时提示缩小范围。模式不含 / 时匹配任意目录下的文件名，例如 *.rs；包含 / 时匹配相对于搜索目录的路径，例如 src/**/*.ts。工作区内直接查找，区外目录需要用户审批。path 省略时从工作区根目录查找。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "glob 模式，例如 **/*.rs 或 *.md" },
                "path": { "type": "string", "description": "搜索起点目录，相对于工作区根目录或绝对路径；省略时为工作区根目录" }
            },
            "required": ["pattern"]
        })
    }

    fn access(&self) -> Access {
        Access::ReadOnly
    }

    async fn preauthorize(&self, ctx: &ToolContext, args: &Value) -> Result<(), ToolOutput> {
        let pattern = required_string(args, "pattern")?;
        let path_arg = string_arg(args, "path")?;
        let path_arg = path_arg.unwrap_or_else(|| ".".to_string());
        build_matcher(&pattern).map_err(ToolOutput::error)?;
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
        let pattern = match required_string(&args, "pattern") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let path_arg = match string_arg(&args, "path") {
            Ok(value) => value.unwrap_or_else(|| ".".to_string()),
            Err(output) => return output,
        };
        let matcher = match build_matcher(&pattern) {
            Ok(matcher) => matcher,
            Err(message) => return ToolOutput::error(message),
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
        let match_basename = !pattern.contains('/') && !pattern.contains('\\');
        match tokio::task::spawn_blocking(move || {
            find(&ctx, &path, &matcher, match_basename, &pattern)
        })
        .await
        {
            Ok(output) => output,
            Err(err) => ToolOutput::error(format!("查找文件失败: {err}")),
        }
    }
}

fn build_matcher(pattern: &str) -> Result<GlobMatcher, String> {
    let normalized = pattern.replace('\\', "/");
    let normalized = normalized.strip_prefix("./").unwrap_or(&normalized);
    Glob::new(normalized)
        .map(|glob| glob.compile_matcher())
        .map_err(|err| format!("glob 模式 {pattern} 无效: {err}"))
}

fn find(
    ctx: &ToolContext,
    path: &std::path::Path,
    matcher: &GlobMatcher,
    match_basename: bool,
    pattern: &str,
) -> ToolOutput {
    let root = crate::services::workspace::normalize_for_compare(&ctx.workspace_root);
    let paths = ctx.paths.clone();
    let mut found: Vec<(SystemTime, String)> = Vec::new();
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
        .build();
    for entry in walker {
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        let Ok(entry) = entry else {
            continue;
        };
        if entry.depth() == 0 || entry.file_type().is_some_and(|kind| kind.is_dir()) {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(path)
            .unwrap_or(entry.path())
            .to_string_lossy()
            .replace('\\', "/");
        let matched = if match_basename {
            entry
                .path()
                .file_name()
                .is_some_and(|name| matcher.is_match(name.to_string_lossy().as_ref()))
        } else {
            matcher.is_match(&relative)
        };
        if !matched {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        found.push((modified, relative_display(&root, entry.path())));
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    if found.is_empty() {
        return ToolOutput::ok(format!("没有匹配 {pattern} 的文件"));
    }
    let total = found.len();
    let hint = (total > PATH_RESULT_LIMIT).then(|| {
        format!("共 {total} 条，只返回最近修改的 {PATH_RESULT_LIMIT} 条。请缩小搜索目录或换更精确的文件名模式后重新查找。")
    });
    let paths = found
        .into_iter()
        .take(PATH_RESULT_LIMIT)
        .map(|(_, path)| path)
        .collect();
    ToolOutput::ok(join_results(paths, hint.as_deref()))
}
