use async_trait::async_trait;
use globset::{Glob, GlobMatcher};
use grep_matcher::Matcher;
use grep_regex::RegexMatcherBuilder;
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkMatch};
use ignore::WalkBuilder;
use serde_json::{json, Value};

use super::sandbox::{ensure_exists, resolve_for_read, FileTarget};
use super::sensitive;
use super::{
    cancelled_output, join_results, relative_display, required_string, string_arg, Access, Tool,
    ToolContext, ToolOutput,
};
use crate::dto::agent::ApprovalScope;
use crate::services::agent::permission;

const MATCH_LIMIT: usize = 200;
const LINE_CHAR_LIMIT: usize = 500;

pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &'static str {
        "grep"
    }

    fn description(&self) -> &'static str {
        "按正则表达式搜索文件内容，输出 路径:行号:匹配行，遵守 .gitignore，绕过涉密位置。可用 glob 按文件名过滤，例如 *.rs。最多返回 200 处匹配，超出时停止搜索并提示缩小范围；单行超过 500 个字符时只保留匹配附近的内容。工作区内直接搜索，区外文件或目录需要用户审批。查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "正则表达式" },
                "path": { "type": "string", "description": "搜索的文件或目录，相对于工作区根目录或绝对路径；省略时为工作区根目录" },
                "glob": { "type": "string", "description": "文件过滤模式，例如 *.rs 或 **/*.ts" },
                "case_insensitive": { "type": "boolean", "description": "是否忽略大小写，默认 false" }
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
        let glob = string_arg(args, "glob")?;
        let case_insensitive = match args.get("case_insensitive") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return Err(ToolOutput::error("参数 case_insensitive 必须是布尔值")),
        };
        RegexMatcherBuilder::new()
            .case_insensitive(case_insensitive)
            .build(&pattern)
            .map_err(|err| ToolOutput::error(format!("正则表达式 {pattern} 无效: {err}")))?;
        if let Some(glob) = glob.as_deref() {
            build_glob(glob).map_err(ToolOutput::error)?;
        }
        let (path, target) = resolve_for_read(ctx, &path_arg)
            .await
            .map_err(ToolOutput::error)?;
        ensure_exists(&path, &path_arg).map_err(ToolOutput::error)?;
        if target == FileTarget::Outside {
            let scope = if path.is_file() {
                ApprovalScope::File
            } else {
                ApprovalScope::Directory
            };
            permission::authorize_outside_read(ctx, &path, scope).await?;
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
        let glob = match string_arg(&args, "glob") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let case_insensitive = match args.get("case_insensitive") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(value)) => *value,
            Some(_) => return ToolOutput::error("参数 case_insensitive 必须是布尔值"),
        };
        let matcher = match RegexMatcherBuilder::new()
            .case_insensitive(case_insensitive)
            .build(&pattern)
        {
            Ok(matcher) => matcher,
            Err(err) => return ToolOutput::error(format!("正则表达式 {pattern} 无效: {err}")),
        };
        let glob_matcher = match glob.as_deref().map(build_glob).transpose() {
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
        if target == FileTarget::Outside {
            let scope = if path.is_file() {
                ApprovalScope::File
            } else {
                ApprovalScope::Directory
            };
            if let Err(output) = permission::authorize_outside_read(ctx, &path, scope).await {
                return output;
            }
        }
        let ctx = ctx.clone();
        match tokio::task::spawn_blocking(move || {
            search(
                &ctx,
                &path,
                target,
                &matcher,
                glob_matcher.as_ref(),
                glob.as_deref(),
                &pattern,
            )
        })
        .await
        {
            Ok(output) => output,
            Err(err) => ToolOutput::error(format!("搜索失败: {err}")),
        }
    }
}

fn build_glob(pattern: &str) -> Result<(GlobMatcher, bool), String> {
    let normalized = pattern.replace('\\', "/");
    let basename = !normalized.contains('/');
    Glob::new(&normalized)
        .map(|glob| (glob.compile_matcher(), basename))
        .map_err(|err| format!("文件过滤模式 {pattern} 无效: {err}"))
}

/// 过长的匹配行截取匹配位置附近的一段，截掉的一侧用省略号标出
fn clip_line(text: &str, matcher: &grep_regex::RegexMatcher) -> String {
    if text.len() <= LINE_CHAR_LIMIT {
        return text.to_string();
    }
    let total = text.chars().count();
    if total <= LINE_CHAR_LIMIT {
        return text.to_string();
    }
    let match_at = matcher
        .find(text.as_bytes())
        .ok()
        .flatten()
        .and_then(|found| text.get(..found.start()))
        .map_or(0, |before| before.chars().count());
    let start = match_at
        .saturating_sub(LINE_CHAR_LIMIT / 4)
        .min(total - LINE_CHAR_LIMIT);
    let body: String = text.chars().skip(start).take(LINE_CHAR_LIMIT).collect();
    let head = if start > 0 { "…" } else { "" };
    let tail = if start + LINE_CHAR_LIMIT < total {
        "…"
    } else {
        ""
    };
    format!("{head}{body}{tail}")
}

struct MatchSink<'a> {
    display: &'a str,
    matcher: &'a grep_regex::RegexMatcher,
    lines: &'a mut Vec<String>,
    matches: &'a mut usize,
    truncated: &'a mut bool,
    cancel: &'a tokio_util::sync::CancellationToken,
    cancelled: bool,
}

impl Sink for MatchSink<'_> {
    type Error = std::io::Error;

    fn matched(&mut self, _searcher: &Searcher, mat: &SinkMatch<'_>) -> Result<bool, Self::Error> {
        if self.cancel.is_cancelled() {
            self.cancelled = true;
            return Ok(false);
        }
        // 多遇到一处才算截断，恰好达到上限时不提示
        if *self.matches >= MATCH_LIMIT {
            *self.truncated = true;
            return Ok(false);
        }
        *self.matches += 1;
        let text = String::from_utf8_lossy(mat.bytes());
        let text = clip_line(text.trim_end_matches(['\n', '\r']), self.matcher);
        let line = mat.line_number().unwrap_or(0);
        self.lines.push(format!("{}:{line}:{text}", self.display));
        Ok(true)
    }
}

/// 普通文件，或指向文件的符号链接；目录链接不跟随
fn is_searchable_file(entry: &ignore::DirEntry) -> bool {
    match entry.file_type() {
        Some(kind) if kind.is_file() => true,
        Some(kind) if kind.is_symlink() => entry.path().is_file(),
        _ => false,
    }
}

fn search(
    ctx: &ToolContext,
    path: &std::path::Path,
    target: FileTarget,
    matcher: &grep_regex::RegexMatcher,
    glob: Option<&(GlobMatcher, bool)>,
    glob_pattern: Option<&str>,
    pattern: &str,
) -> ToolOutput {
    let root = crate::services::workspace::normalize_for_compare(&ctx.workspace_root);
    // 工作区内搜索以工作区为界；计划文件和已批准的区外搜索只允许本次解析到的路径
    let allowed_root = if target == FileTarget::Workspace {
        root.clone()
    } else {
        crate::services::workspace::normalize_for_compare(path)
    };
    let paths = ctx.paths.clone();
    let mut lines = Vec::new();
    let mut searcher = SearcherBuilder::new()
        .line_number(true)
        .binary_detection(BinaryDetection::quit(b'\x00'))
        .build();

    let mut files = Vec::new();
    if path.is_file() {
        files.push(path.to_path_buf());
    } else {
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
            let Ok(entry) = entry else {
                continue;
            };
            if !is_searchable_file(&entry) {
                continue;
            }
            if let Some((glob, basename)) = glob {
                let matched = if *basename {
                    entry
                        .path()
                        .file_name()
                        .is_some_and(|name| glob.is_match(name.to_string_lossy().as_ref()))
                } else {
                    let relative = entry
                        .path()
                        .strip_prefix(path)
                        .unwrap_or(entry.path())
                        .to_string_lossy()
                        .replace('\\', "/");
                    glob.is_match(&relative)
                };
                if !matched {
                    continue;
                }
            }
            files.push(entry.into_path());
        }
    }

    let mut matches = 0;
    let mut truncated = false;
    for file in files {
        if truncated {
            break;
        }
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        // 符号链接若把真实路径带出本次已授权范围，跳过以免读到未批准内容
        if let Ok(real) = std::fs::canonicalize(&file) {
            let real = crate::services::workspace::clean_path(&real);
            if !crate::services::workspace::is_same_or_within(&real, &allowed_root) {
                continue;
            }
        }
        let display = relative_display(&root, &file);
        let (search_error, was_cancelled) = {
            let mut sink = MatchSink {
                display: &display,
                matcher,
                lines: &mut lines,
                matches: &mut matches,
                truncated: &mut truncated,
                cancel: &ctx.cancel,
                cancelled: false,
            };
            let search_error = searcher.search_path(matcher, &file, &mut sink).err();
            (search_error, sink.cancelled)
        };
        if let Some(err) = search_error {
            lines.push(format!("{display}: [无法搜索: {err}]"));
        }
        if was_cancelled {
            return cancelled_output();
        }
    }

    if lines.is_empty() {
        let filter = glob_pattern
            .map(|glob| format!("，文件过滤 {glob}"))
            .unwrap_or_default();
        return ToolOutput::ok(format!("没有找到匹配 {pattern} 的内容{filter}"));
    }
    let hint = truncated.then(|| {
        format!("匹配超过 {MATCH_LIMIT} 处，只返回前 {MATCH_LIMIT} 处。请缩小搜索目录、用 glob 限定文件类型或换更精确的关键词后重新搜索。")
    });
    ToolOutput::ok(join_results(lines, hint.as_deref()))
}
