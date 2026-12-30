use std::fs;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::sandbox::{resolve_for_read, FileTarget};
use super::{cancelled_output, required_string, Access, Tool, ToolContext, ToolOutput};
use crate::dto::agent::{ApprovalScope, PlanStatus};
use crate::services::agent::permission;

pub struct ReadFile;

#[async_trait]
impl Tool for ReadFile {
    fn name(&self) -> &'static str {
        "read_file"
    }

    fn description(&self) -> &'static str {
        "读取文本文件，输出带行号。可用 start_line 和 end_line 指定行范围（从 1 开始，包含两端）；指定行范围时返回该范围内的全部内容，未指定时返回整个文件。不限制读取大小。工作区内直接读取，区外文件需要用户审批；二进制、非 UTF-8 文件与受保护位置会被拒绝。查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "path": { "type": "string", "description": "相对于工作区根目录的文件路径，或绝对路径" },
                "start_line": { "type": "integer", "minimum": 1, "description": "起始行号，从 1 开始，包含该行" },
                "end_line": { "type": "integer", "minimum": 1, "description": "结束行号，从 1 开始，包含该行" }
            },
            "required": ["path"]
        })
    }

    fn access(&self) -> Access {
        Access::ReadOnly
    }

    async fn preauthorize(&self, ctx: &ToolContext, args: &Value) -> Result<(), ToolOutput> {
        let path_arg = required_string(args, "path")?;
        let (path, target) = resolve_for_read(ctx, &path_arg)
            .await
            .map_err(ToolOutput::error)?;
        if target != FileTarget::Outside {
            return Ok(());
        }
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {}
            Ok(_) => {
                return Err(ToolOutput::error(format!(
                    "{path_arg} 是目录，请使用 list_dir"
                )))
            }
            Err(err) => return Err(ToolOutput::error(format!("无法访问 {path_arg}: {err}"))),
        }
        permission::authorize_outside_read(ctx, &path, ApprovalScope::File).await
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let path_arg = match required_string(&args, "path") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let start = match line_arg(&args, "start_line") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let end = match line_arg(&args, "end_line") {
            Ok(value) => value,
            Err(output) => return output,
        };
        if let (Some(start), Some(end)) = (start, end) {
            if start > end {
                return ToolOutput::error("start_line 不能大于 end_line");
            }
        }
        let (path, target) = match resolve_for_read(ctx, &path_arg).await {
            Ok(value) => value,
            Err(message) => return ToolOutput::error(message),
        };
        let snapshot = if target == FileTarget::Plan {
            match ctx.current_plan.as_ref() {
                Some(plan) => {
                    let record = plan.record.lock().await;
                    if record.status == PlanStatus::Running {
                        match record.execution_body.clone() {
                            Some(body) => Some(body),
                            None => {
                                return ToolOutput::error("计划执行快照不可用");
                            }
                        }
                    } else {
                        None
                    }
                }
                None => None,
            }
        } else {
            None
        };
        if snapshot.is_none() {
            match fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    return ToolOutput::error(format!("{path_arg} 是目录，请使用 list_dir"));
                }
                Ok(_) => {}
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                    ctx.read_state.forget(&path);
                    return ToolOutput::error(format!("路径 {path_arg} 不存在"));
                }
                Err(err) => {
                    return ToolOutput::error(format!("无法访问 {path_arg}: {err}"));
                }
            }
        }
        if target == FileTarget::Outside {
            if let Err(output) =
                permission::authorize_outside_read(ctx, &path, ApprovalScope::File).await
            {
                return output;
            }
        }

        let state_ctx = ctx.clone();
        let ctx = ctx.clone();
        let ranged = start.is_some() || end.is_some();
        let task_path = path.clone();
        let task_bytes = snapshot;
        let task = tokio::task::spawn_blocking(move || {
            read_lines(&ctx, &task_path, &path_arg, task_bytes, start, end, ranged)
        });
        match task.await {
            Ok((output, bytes)) => {
                if !output.is_error {
                    if let Some(bytes) = bytes {
                        state_ctx.read_state.record(&path, &bytes);
                        if target == FileTarget::Plan {
                            if let Some(plan) = &state_ctx.current_plan {
                                let mut record = plan.record.lock().await;
                                if record.status == PlanStatus::Running {
                                    if record.refresh_required {
                                        record.refresh_read_body = Some(bytes.clone());
                                    }
                                } else {
                                    record.observed_body = Some(bytes);
                                }
                            }
                        }
                    }
                }
                output
            }
            Err(err) => ToolOutput::error(format!("读取文件失败: {err}")),
        }
    }
}

fn line_arg(args: &Value, key: &str) -> Result<Option<u64>, ToolOutput> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => match number.as_u64() {
            Some(value) if value >= 1 => Ok(Some(value)),
            _ => Err(ToolOutput::error(format!("{key} 必须是从 1 开始的整数"))),
        },
        Some(_) => Err(ToolOutput::error(format!("{key} 必须是从 1 开始的整数"))),
    }
}

fn read_lines(
    ctx: &ToolContext,
    path: &std::path::Path,
    display: &str,
    snapshot: Option<Vec<u8>>,
    start: Option<u64>,
    end: Option<u64>,
    ranged: bool,
) -> (ToolOutput, Option<Vec<u8>>) {
    if ctx.cancel.is_cancelled() {
        return (cancelled_output(), None);
    }
    let bytes = match snapshot {
        Some(bytes) => bytes,
        None => match fs::read(path) {
            Ok(bytes) => bytes,
            Err(err) => {
                return (
                    ToolOutput::error(format!("无法打开 {display}: {err}")),
                    None,
                )
            }
        },
    };
    if bytes.contains(&0) {
        return (
            ToolOutput::error(format!("{display} 是二进制文件，无法按文本读取")),
            None,
        );
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(_) => {
            return (
                ToolOutput::error(format!("{display} 不是 UTF-8 编码，无法按文本读取")),
                None,
            )
        }
    };

    let first = start.unwrap_or(1);
    let last = end.unwrap_or(u64::MAX);
    let mut output = String::new();
    let mut line_no = 0u64;
    let mut selected = 0u64;
    if !text.is_empty() {
        for line in text.split_inclusive('\n') {
            if ctx.cancel.is_cancelled() {
                return (cancelled_output(), None);
            }
            line_no += 1;
            if line_no < first {
                continue;
            }
            if line_no > last {
                break;
            }
            let line = line.strip_suffix('\n').unwrap_or(line);
            let line = line.strip_suffix('\r').unwrap_or(line);
            output.push_str(&format!("{line_no:>6}|{line}\n"));
            selected += 1;
        }
    }

    if line_no == 0 && !ranged {
        return (ToolOutput::ok(format!("{display} 是空文件")), Some(bytes));
    }
    if ranged && selected == 0 {
        return (
            ToolOutput::error(format!("{display} 共 {line_no} 行，指定的行范围没有内容")),
            None,
        );
    }
    (ToolOutput::ok(output), Some(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio_util::sync::CancellationToken;

    fn ctx(root: &std::path::Path) -> ToolContext {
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
            read_state: std::sync::Arc::new(crate::services::agent::tools::ReadState::new()),
            plan_turn: std::sync::Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        }
    }

    #[tokio::test]
    async fn reads_whole_file_with_line_numbers_and_requested_range() {
        let dir = tempfile::tempdir().unwrap();
        let content: String = (1..=500).map(|n| format!("line {n}\r\n")).collect();
        std::fs::write(dir.path().join("big.txt"), content).unwrap();
        let tool = ReadFile;

        let whole = tool
            .run(&ctx(dir.path()), json!({ "path": "big.txt" }))
            .await;
        assert!(!whole.is_error);
        assert_eq!(whole.output.lines().count(), 500);
        assert!(whole.output.starts_with("     1|line 1\n"));
        assert!(whole.output.contains("   500|line 500\n"));

        let range = tool
            .run(
                &ctx(dir.path()),
                json!({ "path": "big.txt", "start_line": 10, "end_line": 12 }),
            )
            .await;
        assert!(!range.is_error);
        assert_eq!(
            range.output,
            "    10|line 10\n    11|line 11\n    12|line 12\n"
        );
    }

    #[tokio::test]
    async fn rejects_binary_non_utf8_missing_and_escape() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bin.dat"), [0x41, 0x00, 0x42]).unwrap();
        std::fs::write(dir.path().join("gbk.txt"), [0xC4, 0xE3, 0xBA, 0xC3]).unwrap();
        let tool = ReadFile;
        let binary = tool
            .run(&ctx(dir.path()), json!({ "path": "bin.dat" }))
            .await;
        assert!(binary.is_error && binary.output.contains("二进制"));
        let encoding = tool
            .run(&ctx(dir.path()), json!({ "path": "gbk.txt" }))
            .await;
        assert!(encoding.is_error && encoding.output.contains("UTF-8"));
        let missing = tool
            .run(&ctx(dir.path()), json!({ "path": "none.txt" }))
            .await;
        assert!(missing.is_error && missing.output.contains("不存在"));
        let escape = tool
            .run(&ctx(dir.path()), json!({ "path": "../outside.txt" }))
            .await;
        assert!(escape.is_error);
        let outside = tempfile::tempdir().unwrap();
        let outside_file = outside.path().join("secret.txt");
        std::fs::write(&outside_file, "secret").unwrap();
        let absolute = tool
            .run(
                &ctx(dir.path()),
                json!({ "path": outside_file.to_string_lossy() }),
            )
            .await;
        assert!(absolute.is_error && absolute.output.contains("工作区之外"));
    }

    #[tokio::test]
    async fn cancelled_read_returns_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "hello").unwrap();
        let context = ctx(dir.path());
        context.cancel.cancel();
        let output = ReadFile.run(&context, json!({ "path": "a.txt" })).await;
        assert!(output.is_error);
        assert!(output.output.contains("中断"));
    }

    #[test]
    fn description_guides_range_reading() {
        assert!(ReadFile.description().contains(
            "查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。"
        ));
    }
}
