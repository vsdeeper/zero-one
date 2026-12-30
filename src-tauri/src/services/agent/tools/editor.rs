//! 文本文件编辑工具：精确替换、整体写入、读后变化检查与原子落盘。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use async_trait::async_trait;
use serde_json::{json, Value};
use uuid::Uuid;

use super::sandbox::{reject_git_write, resolve_for_write, FileTarget};
use super::{cancelled_output, required_string, Access, Tool, ToolContext, ToolOutput};
use crate::services::agent::{permission, plan};

pub struct EditFile;
pub struct WriteFile;

#[async_trait]
impl Tool for EditFile {
    fn name(&self) -> &'static str {
        "edit_file"
    }

    fn description(&self) -> &'static str {
        "精确替换文本文件中的一段内容。old_text 必须在文件中唯一出现；不存在或出现多次都会失败。编辑前必须先读取文件，读取后文件发生变化时也要重新读取。计划模式下只能修改当前计划文件；区外文件每次修改都需要用户审批。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "文件路径" },
                "old_text": { "type": "string", "description": "要替换的原文本，必须在文件中唯一出现" },
                "new_text": { "type": "string", "description": "替换后的文本" }
            },
            "required": ["path", "old_text", "new_text"]
        })
    }

    fn access(&self) -> Access {
        Access::Write
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let path_arg = match required_string(&args, "path") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let old_text = match args.get("old_text").and_then(Value::as_str) {
            Some(value) if !value.is_empty() => value.to_string(),
            _ => return ToolOutput::error("参数 old_text 必须是非空字符串"),
        };
        let new_text = match args.get("new_text").and_then(Value::as_str) {
            Some(value) => value.to_string(),
            None => return ToolOutput::error("参数 new_text 必须是字符串"),
        };
        let (path, target) = match resolve_for_write(ctx, &path_arg).await {
            Ok(value) => value,
            Err(message) => return ToolOutput::error(message),
        };
        let prepare_ctx = ToolContext::clone(ctx);
        let prepared = tokio::task::spawn_blocking(move || {
            prepare_edit(&prepare_ctx, &path, target, &path_arg, &old_text, &new_text)
        })
        .await;
        let prepared = match prepared {
            Ok(Ok(prepared)) => prepared,
            Ok(Err(output)) => return output,
            Err(err) => return ToolOutput::error(format!("编辑文件失败: {err}")),
        };
        if prepared.target == FileTarget::Outside {
            if let Err(output) = permission::authorize_outside_write(
                ctx,
                &prepared.path,
                prepared.old_text.clone(),
                prepared.new_text.clone(),
            )
            .await
            {
                return output;
            }
        }
        persist_async(ToolContext::clone(ctx), prepared).await
    }
}

#[async_trait]
impl Tool for WriteFile {
    fn name(&self) -> &'static str {
        "write_file"
    }

    fn description(&self) -> &'static str {
        "新建文本文件，或整体重写已有文件。重写已有文件前必须先读取，读取后发生变化时也要重新读取。计划模式下只能写当前计划文件；区外文件每次修改都需要用户审批。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "文件路径" },
                "content": { "type": "string", "description": "写入后的完整文本" }
            },
            "required": ["path", "content"]
        })
    }

    fn access(&self) -> Access {
        Access::Write
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let path_arg = match required_string(&args, "path") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let content = match args.get("content").and_then(Value::as_str) {
            Some(value) => value.to_string(),
            None => return ToolOutput::error("参数 content 必须是字符串"),
        };
        let (path, target) = match resolve_for_write(ctx, &path_arg).await {
            Ok(value) => value,
            Err(message) => return ToolOutput::error(message),
        };
        let prepare_ctx = ToolContext::clone(ctx);
        let prepared = tokio::task::spawn_blocking(move || {
            prepare_write(&prepare_ctx, &path, target, &path_arg, content)
        })
        .await;
        let prepared = match prepared {
            Ok(Ok(prepared)) => prepared,
            Ok(Err(output)) => return output,
            Err(err) => return ToolOutput::error(format!("写入文件失败: {err}")),
        };
        if prepared.target == FileTarget::Outside {
            if let Err(output) = permission::authorize_outside_write(
                ctx,
                &prepared.path,
                prepared.old_text.clone(),
                prepared.new_text.clone(),
            )
            .await
            {
                return output;
            }
        }
        persist_async(ToolContext::clone(ctx), prepared).await
    }
}

struct PreparedWrite {
    target: FileTarget,
    path: PathBuf,
    display: String,
    old_bytes: Option<Vec<u8>>,
    new_bytes: Vec<u8>,
    old_text: Option<String>,
    new_text: String,
}

fn prepare_edit(
    ctx: &ToolContext,
    path: &Path,
    target: FileTarget,
    display: &str,
    old_text: &str,
    new_text: &str,
) -> Result<PreparedWrite, ToolOutput> {
    if ctx.cancel.is_cancelled() {
        return Err(cancelled_output());
    }
    authorize_write(ctx, target, path).map_err(ToolOutput::error)?;
    let old_bytes =
        fs::read(path).map_err(|err| ToolOutput::error(format!("无法读取 {display}: {err}")))?;
    if !ctx.read_state.is_fresh(path, &old_bytes) {
        return Err(ToolOutput::error(format!(
            "{display} 尚未读取，或读取后已被修改；请重新读取后再编辑"
        )));
    }
    let text = decode_text(&old_bytes, display)?;
    let output = match replace_preserving_newlines(&text, old_text, new_text) {
        Ok(value) => value,
        Err(ReplaceError::Missing) => {
            return Err(ToolOutput::error(format!(
                "{display} 中没有找到要替换的内容"
            )));
        }
        Err(ReplaceError::Ambiguous(matches)) => {
            return Err(ToolOutput::error(format!(
                "{display} 中匹配到 {matches} 处相同内容；请补充上下文使其唯一"
            )));
        }
    };
    Ok(PreparedWrite {
        target,
        path: path.to_path_buf(),
        display: display.to_string(),
        old_bytes: Some(old_bytes),
        new_bytes: output.as_bytes().to_vec(),
        old_text: Some(text),
        new_text: output,
    })
}

fn prepare_write(
    ctx: &ToolContext,
    path: &Path,
    target: FileTarget,
    display: &str,
    content: String,
) -> Result<PreparedWrite, ToolOutput> {
    if ctx.cancel.is_cancelled() {
        return Err(cancelled_output());
    }
    authorize_write(ctx, target, path).map_err(ToolOutput::error)?;
    let (old_bytes, old_text) = match fs::read(path) {
        Ok(bytes) => {
            if !ctx.read_state.is_fresh(path, &bytes) {
                return Err(ToolOutput::error(format!(
                    "{display} 尚未读取，或读取后已被修改；请重新读取后再重写"
                )));
            }
            let text = decode_text(&bytes, display)?;
            (Some(bytes), Some(text))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if ctx.read_state.has_record(path) {
                return Err(ToolOutput::error(format!(
                    "{display} 读取后已被删除；请先重新读取或核对是否重新创建"
                )));
            }
            (None, None)
        }
        Err(err) => return Err(ToolOutput::error(format!("无法读取 {display}: {err}"))),
    };
    Ok(PreparedWrite {
        target,
        path: path.to_path_buf(),
        display: display.to_string(),
        old_bytes,
        new_bytes: content.as_bytes().to_vec(),
        old_text,
        new_text: content,
    })
}

fn authorize_write(ctx: &ToolContext, target: FileTarget, path: &Path) -> Result<(), String> {
    let gate_target = if target == FileTarget::Outside {
        FileTarget::Workspace
    } else {
        target
    };
    plan::write_gate(ctx, gate_target)?;
    reject_git_write(path)
}

async fn persist_async(ctx: ToolContext, prepared: PreparedWrite) -> ToolOutput {
    let task = tokio::task::spawn_blocking(move || persist(&ctx, prepared)).await;
    task.unwrap_or_else(|err| ToolOutput::error(format!("保存文件失败: {err}")))
}

fn persist(ctx: &ToolContext, prepared: PreparedWrite) -> ToolOutput {
    if prepared.target == FileTarget::Outside {
        let current = fs::read(&prepared.path);
        let unchanged = match (&prepared.old_bytes, current) {
            (None, Err(err)) if err.kind() == std::io::ErrorKind::NotFound => true,
            (Some(old), Ok(bytes)) => *old == bytes,
            _ => false,
        };
        if !unchanged {
            return ToolOutput::error(format!(
                "{} 在审批期间已变化，请重新读取后再修改",
                prepared.display
            ));
        }
    }
    let old = prepared.old_bytes.as_deref().unwrap_or_default();
    if let Err(err) = atomic_write(&prepared.path, &prepared.new_bytes) {
        return ToolOutput::error(format!("写入 {} 失败: {err}", prepared.display));
    }
    ctx.read_state.record(&prepared.path, &prepared.new_bytes);
    if prepared.target == FileTarget::Plan {
        if let Some(plan) = &ctx.current_plan {
            plan.record.blocking_lock().observed_body = Some(prepared.new_bytes.clone());
        }
    }
    ToolOutput::ok(format!(
        "已写入 {}（{}）",
        prepared.display,
        diff_summary(old, &prepared.new_bytes)
    ))
}

fn decode_text(bytes: &[u8], display: &str) -> Result<String, ToolOutput> {
    if bytes.contains(&0) {
        return Err(ToolOutput::error(format!(
            "{display} 是二进制文件，无法编辑"
        )));
    }
    String::from_utf8(bytes.to_vec())
        .map_err(|_| ToolOutput::error(format!("{display} 不是 UTF-8 编码，无法编辑")))
}

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

enum ReplaceError {
    Missing,
    Ambiguous(usize),
}

/// 按规范化文本定位唯一匹配，写回时保留未改动行的原换行。
fn replace_preserving_newlines(
    text: &str,
    old_text: &str,
    new_text: &str,
) -> Result<String, ReplaceError> {
    let (normalized, orig_at_norm) = normalized_with_origins(text);
    let old_normalized = normalize_newlines(old_text);
    let matches = count_matches(&normalized, &old_normalized);
    if matches == 0 {
        return Err(ReplaceError::Missing);
    }
    if matches > 1 {
        return Err(ReplaceError::Ambiguous(matches));
    }
    let start = normalized
        .find(&old_normalized)
        .expect("唯一匹配应能定位到起点");
    let end = start + old_normalized.len();
    let orig_start = orig_at_norm[start];
    let orig_end = orig_at_norm[end];
    let newline = replacement_newline(&text[orig_start..orig_end], text);
    let replacement = apply_newline(&normalize_newlines(new_text), newline);
    Ok(format!(
        "{}{}{}",
        &text[..orig_start],
        replacement,
        &text[orig_end..]
    ))
}

fn normalized_with_origins(text: &str) -> (String, Vec<usize>) {
    let mut normalized = String::new();
    let mut orig_at_norm = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\r' {
            orig_at_norm.push(index);
            normalized.push('\n');
            index += if index + 1 < bytes.len() && bytes[index + 1] == b'\n' {
                2
            } else {
                1
            };
            continue;
        }
        let ch = text[index..].chars().next().expect("剩余字节应能解码");
        for _ in 0..ch.len_utf8() {
            orig_at_norm.push(index);
        }
        normalized.push(ch);
        index += ch.len_utf8();
    }
    orig_at_norm.push(text.len());
    (normalized, orig_at_norm)
}

fn replacement_newline(replaced: &str, file: &str) -> &'static str {
    if replaced.contains("\r\n") {
        "\r\n"
    } else if replaced.contains('\n') || replaced.contains('\r') {
        "\n"
    } else if file.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    }
}

fn apply_newline(text: &str, newline: &str) -> String {
    if newline == "\n" {
        text.to_string()
    } else {
        text.replace('\n', newline)
    }
}

/// 同时计入重叠匹配，避免只出现一次的错误判断绕过唯一性校验。
fn count_matches(haystack: &str, needle: &str) -> usize {
    let step = needle.chars().next().map(char::len_utf8).unwrap_or(1);
    let mut count = 0;
    let mut from = 0;
    while let Some(offset) = haystack[from..].find(needle) {
        count += 1;
        from += offset + step;
        if from >= haystack.len() {
            break;
        }
    }
    count
}

fn diff_summary(old: &[u8], new: &[u8]) -> String {
    let old = normalize_newlines(&String::from_utf8_lossy(old));
    let new = normalize_newlines(&String::from_utf8_lossy(new));
    let old: Vec<_> = if old.is_empty() {
        Vec::new()
    } else {
        old.split_inclusive('\n').collect()
    };
    let new: Vec<_> = if new.is_empty() {
        Vec::new()
    } else {
        new.split_inclusive('\n').collect()
    };
    let mut prefix = 0;
    while prefix < old.len() && prefix < new.len() && old[prefix] == new[prefix] {
        prefix += 1;
    }
    let mut suffix = 0;
    while suffix < old.len().saturating_sub(prefix)
        && suffix < new.len().saturating_sub(prefix)
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let removed = old.len() - prefix - suffix;
    let added = new.len() - prefix - suffix;
    format!("+{added} -{removed} 行")
}

/// 同目录临时文件写完后整体替换，避免读取方看到写了一半的内容。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("file");
    let temp = path.with_file_name(format!(".{name}.{}.tmp", Uuid::new_v4()));
    let write_result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if let Ok(metadata) = fs::metadata(path) {
            fs::set_permissions(&temp, metadata.permissions())?;
        }
        replace_file(&temp, path)
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    write_result
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let source: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(destination.as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|err| std::io::Error::from_raw_os_error(err.code().0))
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> std::io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::agent::{PlanStatus, RunMode};
    use crate::services::agent::events::EventSink;
    use crate::services::agent::plan::PlanRecord;
    use crate::services::agent::tools::{PlanContext, ReadState, ToolRegistry};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    #[cfg(windows)]
    fn link_dir(target: &Path, link: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    fn link_dir(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    #[cfg(windows)]
    fn link_file(target: &Path, link: &Path) -> bool {
        std::process::Command::new("cmd")
            .args(["/C", "mklink"])
            .arg(link)
            .arg(target)
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    }

    #[cfg(not(windows))]
    fn link_file(target: &Path, link: &Path) -> bool {
        std::os::unix::fs::symlink(target, link).is_ok()
    }

    use tokio_util::sync::CancellationToken;

    fn context(root: &Path, mode: RunMode, plan: Option<PlanContext>) -> ToolContext {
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
            mode,
            current_plan: plan,
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        }
    }

    const STEPS_BODY: &str = "## 待办\n- [ ] edit\n";

    fn plan_context(root: &Path, body: &[u8], refresh_required: bool) -> PlanContext {
        let plans = root.join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new(
            "plan".to_string(),
            "session".to_string(),
            "workspace".to_string(),
            plans.clone(),
            path.clone(),
        );
        record.title = "原计划".to_string();
        record.summary = "原摘要".to_string();
        record.status = PlanStatus::Running;
        record.execution_body = Some(body.to_vec());
        record.submitted_body = Some(b"old".to_vec());
        record.observed_body = Some(b"old".to_vec());
        record.refresh_required = refresh_required;
        PlanContext {
            path,
            record: Arc::new(Mutex::new(record)),
        }
    }

    #[tokio::test]
    async fn write_and_edit_require_read_keep_crlf_and_redact_summary() {
        let dir = tempfile::tempdir().unwrap();
        let tools = ToolRegistry::agent().all();
        let ctx = context(dir.path(), RunMode::Execute, None);

        let created = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"new.txt","content":"new\n"}"#,
            )
            .await;
        assert!(!created.is_error, "{}", created.output);
        assert!(created.output.contains("+1 -0 行"));

        fs::write(dir.path().join("note.txt"), "a\r\nb\r\n").unwrap();

        let stale = tools
            .execute(
                &ctx,
                "edit_file",
                r#"{"path":"note.txt","old_text":"b","new_text":"c"}"#,
            )
            .await;
        assert!(stale.is_error);
        assert!(stale.output.contains("重新读取"));

        let read = tools
            .execute(&ctx, "read_file", r#"{"path":"note.txt"}"#)
            .await;
        assert!(!read.is_error, "{}", read.output);
        let edited = tools
            .execute(
                &ctx,
                "edit_file",
                r#"{"path":"note.txt","old_text":"b","new_text":"c"}"#,
            )
            .await;
        assert!(!edited.is_error, "{}", edited.output);
        assert_eq!(
            fs::read(dir.path().join("note.txt")).unwrap(),
            b"a\r\nc\r\n"
        );
        assert!(edited.output.contains("+1 -1 行"));

        fs::write(dir.path().join("mixed.txt"), "keep\r\nedit\nstay\n").unwrap();
        let _ = tools
            .execute(&ctx, "read_file", r#"{"path":"mixed.txt"}"#)
            .await;
        let mixed = tools
            .execute(
                &ctx,
                "edit_file",
                r#"{"path":"mixed.txt","old_text":"edit","new_text":"done"}"#,
            )
            .await;
        assert!(!mixed.is_error, "{}", mixed.output);
        assert_eq!(
            fs::read(dir.path().join("mixed.txt")).unwrap(),
            b"keep\r\ndone\nstay\n"
        );

        fs::write(dir.path().join("duplicate.txt"), "same\nsame\n").unwrap();
        let _ = tools
            .execute(&ctx, "read_file", r#"{"path":"duplicate.txt"}"#)
            .await;
        let ambiguous = tools
            .execute(
                &ctx,
                "edit_file",
                r#"{"path":"duplicate.txt","old_text":"same","new_text":"changed"}"#,
            )
            .await;
        assert!(ambiguous.is_error);
        assert!(ambiguous.output.contains("2 处"));

        fs::write(dir.path().join("changed.txt"), "before\n").unwrap();
        let _ = tools
            .execute(&ctx, "read_file", r#"{"path":"changed.txt"}"#)
            .await;
        fs::write(dir.path().join("changed.txt"), "manual\n").unwrap();
        let changed = tools
            .execute(
                &ctx,
                "edit_file",
                r#"{"path":"changed.txt","old_text":"manual","new_text":"tool"}"#,
            )
            .await;
        assert!(changed.is_error);
        assert!(changed.output.contains("读取后已被修改"));
    }

    #[tokio::test]
    async fn write_file_refuses_to_recreate_a_read_file_deleted_externally() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("note.txt");
        fs::write(&path, "before\n").unwrap();
        let tools = ToolRegistry::agent().all();
        let ctx = context(dir.path(), RunMode::Execute, None);

        let read = tools
            .execute(&ctx, "read_file", r#"{"path":"note.txt"}"#)
            .await;
        assert!(!read.is_error, "{}", read.output);
        fs::remove_file(&path).unwrap();

        let blocked = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"stale model content\n"}"#,
            )
            .await;
        assert!(blocked.is_error);
        assert!(blocked.output.contains("读取后已被删除"));
        assert!(!path.exists());

        let reread = tools
            .execute(&ctx, "read_file", r#"{"path":"note.txt"}"#)
            .await;
        assert!(reread.is_error);
        assert!(reread.output.contains("不存在"));
        let created = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"new file\n"}"#,
            )
            .await;
        assert!(!created.is_error, "{}", created.output);
        assert_eq!(fs::read(&path).unwrap(), b"new file\n");
    }

    #[tokio::test]
    async fn git_guard_blocks_writes_but_not_reads_or_gitignore() {
        let dir = tempfile::tempdir().unwrap();
        let tools = ToolRegistry::agent().all();
        let ctx = context(dir.path(), RunMode::Execute, None);
        fs::create_dir_all(dir.path().join(".git")).unwrap();
        fs::write(dir.path().join(".git/config"), "safe").unwrap();

        let blocked = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":".git/config","content":"changed"}"#,
            )
            .await;
        assert!(blocked.is_error);
        assert!(blocked.output.contains(".git"));
        let read = tools
            .execute(&ctx, "read_file", r#"{"path":".git/config"}"#)
            .await;
        assert!(!read.is_error, "{}", read.output);
        let ignored = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":".gitignore","content":"target/\n"}"#,
            )
            .await;
        assert!(!ignored.is_error, "{}", ignored.output);
        if cfg!(any(windows, target_os = "macos")) {
            let variant = tools
                .execute(
                    &ctx,
                    "write_file",
                    r#"{"path":".GiT/config","content":"changed"}"#,
                )
                .await;
            assert!(variant.is_error);
        }
        let git = dir.path().join("repo/.git");
        fs::create_dir_all(&git).unwrap();
        fs::write(git.join("config"), "safe").unwrap();
        let alias = dir.path().join("repo-alias");
        if link_dir(&git, &alias) {
            let linked = tools
                .execute(
                    &ctx,
                    "write_file",
                    r#"{"path":"repo-alias/config","content":"changed"}"#,
                )
                .await;
            assert!(linked.is_error);
            assert!(linked.output.contains(".git"));
        }
    }

    #[tokio::test]
    async fn plan_mode_writes_only_current_plan_and_refresh_gates_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plan = plan_context(dir.path(), STEPS_BODY.as_bytes(), true);
        let tools = ToolRegistry::agent().all();

        let ask = context(&workspace, RunMode::Ask, Some(plan.clone()));
        assert!(
            tools
                .execute(
                    &ask,
                    "write_file",
                    &json!({ "path": plan.path, "content": "x" }).to_string(),
                )
                .await
                .is_error
        );

        let plan_mode = context(&workspace, RunMode::Plan, Some(plan.clone()));
        let blocked = tools
            .execute(
                &plan_mode,
                "write_file",
                r#"{"path":"note.txt","content":"x"}"#,
            )
            .await;
        assert!(blocked.is_error);
        assert!(blocked.output.contains("当前计划文件"));

        let refresh = context(&workspace, RunMode::Execute, Some(plan.clone()));
        let blocked = tools
            .execute(
                &refresh,
                "write_file",
                r#"{"path":"note.txt","content":"x"}"#,
            )
            .await;
        assert!(blocked.is_error);
        assert!(blocked.output.contains("submit_plan"));

        let read = tools
            .execute(
                &refresh,
                "read_file",
                &json!({ "path": plan.path }).to_string(),
            )
            .await;
        assert!(!read.is_error, "{}", read.output);
        let submitted = tools
            .execute(
                &refresh,
                "submit_plan",
                r#"{"title":"新计划","summary":"新摘要"}"#,
            )
            .await;
        assert!(!submitted.is_error, "{}", submitted.output);
        {
            let record = plan.record.lock().await;
            assert_eq!(record.title, "新计划");
            assert_eq!(record.summary, "新摘要");
            assert!(!record.refresh_required);
            assert_eq!(
                record.submitted_body.as_deref(),
                Some(STEPS_BODY.as_bytes())
            );
        }
        let allowed = tools
            .execute(
                &refresh,
                "write_file",
                r#"{"path":"note.txt","content":"x"}"#,
            )
            .await;
        assert!(!allowed.is_error, "{}", allowed.output);
    }

    #[tokio::test]
    async fn plan_mode_creates_the_plan_file_when_missing() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plans = dir.path().join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        assert!(!path.exists());
        let record = PlanRecord::new(
            "plan".to_string(),
            "session".to_string(),
            "workspace".to_string(),
            plans.clone(),
            path.clone(),
        );
        let plan = PlanContext {
            path: path.clone(),
            record: Arc::new(Mutex::new(record)),
        };
        let ctx = context(&workspace, RunMode::Plan, Some(plan));
        let output = ToolRegistry::agent()
            .all()
            .execute(
                &ctx,
                "write_file",
                &json!({ "path": path, "content": "# 新计划\n" }).to_string(),
            )
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert_eq!(fs::read_to_string(path).unwrap(), "# 新计划\n");
    }

    #[tokio::test]
    async fn deleted_read_plan_can_be_recreated_after_reread_confirms_missing() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plans = dir.path().join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        fs::write(&path, "# 原计划\n").unwrap();
        let record = PlanRecord::new(
            "plan".into(),
            "session".into(),
            "workspace".into(),
            plans.clone(),
            path.clone(),
        );
        let plan = PlanContext {
            path: path.clone(),
            record: Arc::new(Mutex::new(record)),
        };
        let ctx = context(&workspace, RunMode::Plan, Some(plan));
        let tools = ToolRegistry::agent().all();

        let read = tools
            .execute(&ctx, "read_file", &json!({ "path": path }).to_string())
            .await;
        assert!(!read.is_error, "{}", read.output);
        fs::remove_file(&path).unwrap();

        let blocked = tools
            .execute(
                &ctx,
                "write_file",
                &json!({ "path": path, "content": "# 新计划\n" }).to_string(),
            )
            .await;
        assert!(blocked.is_error);
        assert!(blocked.output.contains("重新读取"));

        let reread = tools
            .execute(&ctx, "read_file", &json!({ "path": path }).to_string())
            .await;
        assert!(reread.is_error);
        assert!(reread.output.contains("不存在"));
        assert!(!ctx.read_state.has_record(&path));

        let recreated = tools
            .execute(
                &ctx,
                "write_file",
                &json!({ "path": path, "content": "# 新计划\n" }).to_string(),
            )
            .await;
        assert!(!recreated.is_error, "{}", recreated.output);
        assert_eq!(fs::read_to_string(path).unwrap(), "# 新计划\n");
    }

    #[tokio::test]
    async fn ordinary_workspace_write_keeps_pending_plan() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plans = dir.path().join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        let body = STEPS_BODY.as_bytes();
        fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new(
            "plan".to_string(),
            "session".to_string(),
            "workspace".to_string(),
            plans.clone(),
            path.clone(),
        );
        record.title = "计划".into();
        record.summary = "摘要".into();
        record.submitted_body = Some(body.to_vec());
        record.observed_body = Some(body.to_vec());
        let plan = PlanContext {
            path,
            record: Arc::new(Mutex::new(record)),
        };
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let captured = events.clone();
        let ctx = ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
            workspace_root: workspace,
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: RunMode::Execute,
            current_plan: Some(plan.clone()),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: Some(EventSink::main(
                "session",
                Arc::new(move |event| captured.lock().unwrap().push(event)),
            )),
        };

        let output = ToolRegistry::agent()
            .all()
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"changed\n"}"#,
            )
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Pending);
        assert!(!ctx.plan_turn.attempted());
        assert!(!events.lock().unwrap().iter().any(|event| matches!(
            event,
            crate::dto::agent::AgentEventDto::PlanUpdated { plan, .. }
                if plan.status == PlanStatus::Running
        )));

        let started = ToolRegistry::agent()
            .all()
            .execute(&ctx, "start_plan", "{}")
            .await;
        assert!(!started.is_error, "{}", started.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Running);

        let held = plan.record.clone().lock_owned().await;
        let ctx_clone = ctx.clone();
        let write = tokio::spawn(async move {
            ToolRegistry::agent()
                .all()
                .execute(
                    &ctx_clone,
                    "write_file",
                    r#"{"path":"later.txt","content":"again\n"}"#,
                )
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        drop(held);
        let later = write.await.unwrap();
        assert!(!later.is_error, "{}", later.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Running);
        assert!(ctx.plan_turn.attempted());
    }

    #[tokio::test]
    async fn message_driven_start_reports_changed_files_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        fs::write(workspace.join("seen.txt"), "old\n").unwrap();
        let plans = dir.path().join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        let body = STEPS_BODY.as_bytes();
        fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new(
            "plan".to_string(),
            "session".to_string(),
            "workspace".to_string(),
            plans,
            path,
        );
        record.submitted_body = Some(body.to_vec());
        record.observed_body = Some(body.to_vec());
        let plan = PlanContext {
            path: record.body_path.clone(),
            record: Arc::new(Mutex::new(record)),
        };
        let ctx = context(&workspace, RunMode::Execute, Some(plan.clone()));
        let tools = ToolRegistry::agent().all();
        let read = tools
            .execute(&ctx, "read_file", r#"{"path":"seen.txt"}"#)
            .await;
        assert!(!read.is_error, "{}", read.output);
        fs::write(workspace.join("seen.txt"), "new\n").unwrap();

        let ordinary = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"changed\n"}"#,
            )
            .await;
        assert!(!ordinary.is_error, "{}", ordinary.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Pending);

        let started = tools.execute(&ctx, "start_plan", "{}").await;
        assert!(!started.is_error, "{}", started.output);
        assert!(started.output.contains("seen.txt"));
        assert!(started.output.contains("请先重新读取"));
        assert_eq!(plan.record.lock().await.status, PlanStatus::Running);

        let reread = tools
            .execute(&ctx, "read_file", r#"{"path":"seen.txt"}"#)
            .await;
        assert!(!reread.is_error, "{}", reread.output);
        let note = tools
            .execute(&ctx, "read_file", r#"{"path":"note.txt"}"#)
            .await;
        assert!(!note.is_error, "{}", note.output);
        let written = tools
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"planned\n"}"#,
            )
            .await;
        assert!(!written.is_error, "{}", written.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Running);
    }

    #[tokio::test]
    async fn missing_plan_body_does_not_start_plan_execution() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        let plans = dir.path().join("plans");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("missing.md");
        let mut record = PlanRecord::new(
            "plan".into(),
            "session".into(),
            "workspace".into(),
            plans,
            path.clone(),
        );
        record.submitted_body = Some(b"old".to_vec());
        let turn_state = Arc::new(crate::services::agent::tools::PlanTurnState::default());
        let ctx = ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
            workspace_root: workspace,
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: RunMode::Execute,
            current_plan: Some(PlanContext {
                path,
                record: Arc::new(Mutex::new(record)),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: turn_state.clone(),
            events: None,
        };

        let output = ToolRegistry::agent()
            .all()
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"changed\n"}"#,
            )
            .await;
        assert!(!output.is_error, "{}", output.output);
        let plan = ctx.current_plan.as_ref().unwrap();
        assert_eq!(plan.record.lock().await.status, PlanStatus::Pending);
        assert!(plan.record.lock().await.execution_body.is_none());
        assert!(!turn_state.attempted());

        let started = ToolRegistry::agent()
            .all()
            .execute(&ctx, "start_plan", "{}")
            .await;
        assert!(started.is_error, "{}", started.output);
        assert!(started.output.contains("计划正文"), "{}", started.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Pending);
    }

    #[tokio::test]
    async fn running_plan_reads_the_snapshot_and_rejects_plan_writes() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plans = dir.path().join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        fs::write(&path, b"frozen").unwrap();
        let mut record = PlanRecord::new(
            "plan".into(),
            "session".into(),
            "workspace".into(),
            plans,
            path.clone(),
        );
        record.status = PlanStatus::Running;
        record.submitted_body = Some(b"frozen".to_vec());
        record.execution_body = Some(b"frozen".to_vec());
        let plan = PlanContext {
            path: path.clone(),
            record: Arc::new(Mutex::new(record)),
        };
        let ctx = context(&workspace, RunMode::Execute, Some(plan.clone()));
        fs::write(&path, b"external edit").unwrap();

        let read = ToolRegistry::agent()
            .all()
            .execute(&ctx, "read_file", &json!({ "path": path }).to_string())
            .await;
        assert!(!read.is_error, "{}", read.output);
        assert!(read.output.contains("frozen"));
        assert!(!read.output.contains("external edit"));

        let held = plan.record.clone().lock_owned().await;
        let ctx_clone = ctx.clone();
        let path_clone = path.clone();
        let pending_read = tokio::spawn(async move {
            ToolRegistry::agent()
                .all()
                .execute(
                    &ctx_clone,
                    "read_file",
                    &json!({ "path": path_clone }).to_string(),
                )
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        drop(held);
        let locked_read = pending_read.await.unwrap();
        assert!(!locked_read.is_error, "{}", locked_read.output);
        assert!(locked_read.output.contains("frozen"));
        assert!(!locked_read.output.contains("external edit"));

        let workspace_write = ToolRegistry::agent()
            .all()
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"changed\n"}"#,
            )
            .await;
        assert!(!workspace_write.is_error, "{}", workspace_write.output);
        assert_eq!(fs::read_to_string(&path).unwrap(), "external edit");

        let locked = ToolRegistry::agent()
            .all()
            .execute(
                &ctx,
                "edit_file",
                &json!({
                    "path": path,
                    "old_text": "frozen",
                    "new_text": "changed"
                })
                .to_string(),
            )
            .await;
        assert!(locked.is_error);
        assert!(locked.output.contains("锁定"));

        plan.record.lock().await.status = PlanStatus::Pending;
        plan.record.lock().await.execution_body = None;
        fs::write(&path, b"draft").unwrap();
        let ctx_write = context(&workspace, RunMode::Plan, Some(plan.clone()));
        let primed = ToolRegistry::agent()
            .all()
            .execute(
                &ctx_write,
                "read_file",
                &json!({ "path": path }).to_string(),
            )
            .await;
        assert!(!primed.is_error, "{}", primed.output);
        let held_write = plan.record.clone().lock_owned().await;
        let path_write = path.clone();
        let pending_write = tokio::spawn(async move {
            ToolRegistry::agent()
                .all()
                .execute(
                    &ctx_write,
                    "write_file",
                    &json!({ "path": path_write, "content": "next\n" }).to_string(),
                )
                .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        drop(held_write);
        let waited = pending_write.await.unwrap();
        assert!(!waited.is_error, "{}", waited.output);
        assert_eq!(fs::read_to_string(&path).unwrap(), "next\n");
    }

    #[tokio::test]
    async fn explicit_execution_rejects_workspace_write_before_start_plan() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        fs::create_dir_all(&workspace).unwrap();
        let plans = dir.path().join("plans");
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let path = plans.join("plan.md");
        let body = STEPS_BODY.as_bytes();
        fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new(
            "plan".into(),
            "session".into(),
            "workspace".into(),
            plans,
            path,
        );
        record.submitted_body = Some(body.to_vec());
        record.observed_body = Some(body.to_vec());
        let plan = PlanContext {
            path: record.body_path.clone(),
            record: Arc::new(Mutex::new(record)),
        };
        let turn = Arc::new(crate::services::agent::tools::PlanTurnState::default());
        turn.require_start_before_write();
        let ctx = ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
            workspace_root: workspace.clone(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: RunMode::Execute,
            current_plan: Some(plan.clone()),
            read_state: Arc::new(ReadState::new()),
            plan_turn: turn,
            events: None,
        };

        let blocked = ToolRegistry::agent()
            .all()
            .execute(
                &ctx,
                "write_file",
                r#"{"path":"note.txt","content":"changed\n"}"#,
            )
            .await;
        assert!(blocked.is_error, "{}", blocked.output);
        assert!(blocked.output.contains("start_plan"));
        assert!(!workspace.join("note.txt").exists());
        assert_eq!(plan.record.lock().await.status, PlanStatus::Pending);
    }

    #[test]
    fn diff_summary_counts_a_trailing_newline_change() {
        assert_eq!(diff_summary(b"a", b"a\n"), "+1 -1 行");
        assert_eq!(diff_summary(b"a\n", b"a"), "+1 -1 行");
        assert_eq!(diff_summary(b"a\n", b"a\n"), "+0 -0 行");
    }

    #[tokio::test]
    async fn read_file_rejects_a_plan_file_symlink() {
        let dir = tempfile::tempdir().unwrap();
        let workspace = dir.path().join("workspace");
        let plans = dir.path().join("plans");
        fs::create_dir_all(&workspace).unwrap();
        fs::create_dir_all(&plans).unwrap();
        let plans = fs::canonicalize(&plans).unwrap();
        let outside = dir.path().join("outside.md");
        fs::write(&outside, "secret").unwrap();
        let path = plans.join("plan.md");
        if !link_file(&outside, &path) {
            return;
        }
        let record = PlanRecord::new(
            "plan".into(),
            "session".into(),
            "workspace".into(),
            plans.clone(),
            path.clone(),
        );
        let ctx = context(
            &workspace,
            RunMode::Execute,
            Some(PlanContext {
                path: path.clone(),
                record: Arc::new(Mutex::new(record)),
            }),
        );
        let output = ToolRegistry::agent()
            .all()
            .execute(&ctx, "read_file", &json!({ "path": path }).to_string())
            .await;
        assert!(output.is_error);
        assert!(output.output.contains("符号链接"));
        assert!(!output.output.contains("secret"));
    }
}
