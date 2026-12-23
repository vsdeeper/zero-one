use async_trait::async_trait;
use globset::{Glob, GlobMatcher};
use grep_regex::RegexMatcherBuilder;
use grep_searcher::{BinaryDetection, Searcher, SearcherBuilder, Sink, SinkMatch};
use ignore::WalkBuilder;
use serde_json::{json, Value};

use super::sandbox::{ensure_exists, resolve_in_workspace};
use super::{
    cancelled_output, relative_display, required_string, string_arg, Access, Tool, ToolContext,
    ToolOutput, READ_GUIDANCE,
};

pub struct GrepTool;

#[async_trait]
impl Tool for GrepTool {
    fn name(&self) -> &'static str {
        "grep"
    }

    fn description(&self) -> &'static str {
        "在工作区内按正则表达式搜索文件内容，输出 路径:行号:匹配行，遵守 .gitignore。可用 glob 按文件名过滤，例如 *.rs。不限制匹配条数，不截断匹配行。查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "pattern": { "type": "string", "description": "正则表达式" },
                "path": { "type": "string", "description": "搜索的文件或目录，相对于工作区根目录；省略时为工作区根目录" },
                "glob": { "type": "string", "description": "文件过滤模式，例如 *.rs 或 **/*.ts" },
                "case_insensitive": { "type": "boolean", "description": "是否忽略大小写，默认 false" }
            },
            "required": ["pattern"]
        })
    }

    fn access(&self) -> Access {
        Access::ReadOnly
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
        let path = match resolve_in_workspace(ctx, &path_arg) {
            Ok(path) => path,
            Err(message) => return ToolOutput::error(message),
        };
        if let Err(message) = ensure_exists(&path, &path_arg) {
            return ToolOutput::error(message);
        }
        let ctx = ctx.clone();
        match tokio::task::spawn_blocking(move || {
            search(
                &ctx,
                &path,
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

struct MatchSink<'a> {
    display: &'a str,
    lines: &'a mut Vec<String>,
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
        let text = String::from_utf8_lossy(mat.bytes());
        let text = text.trim_end_matches(['\n', '\r']);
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
    matcher: &grep_regex::RegexMatcher,
    glob: Option<&(GlobMatcher, bool)>,
    glob_pattern: Option<&str>,
    pattern: &str,
) -> ToolOutput {
    let root = crate::services::workspace::normalize_for_compare(&ctx.workspace_root);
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
            .filter_entry(|entry| entry.file_name() != ".git")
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

    for file in files {
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        // 符号链接文件若指向工作区外，跳过
        if let Ok(real) = std::fs::canonicalize(&file) {
            let real = crate::services::workspace::clean_path(&real);
            if !crate::services::workspace::is_same_or_within(&real, &root) {
                continue;
            }
        }
        let display = relative_display(&root, &file);
        let (search_error, was_cancelled) = {
            let mut sink = MatchSink {
                display: &display,
                lines: &mut lines,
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
    let _ = READ_GUIDANCE;
    ToolOutput::ok(lines.join("\n"))
}
