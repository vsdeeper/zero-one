//! run_shell：逐条审批的工作区命令执行工具。

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::{json, Value};

use super::sandbox::resolve_in_workspace;
use super::sensitive::{self, Intent};
use super::{cancelled_output, required_string, Access, Tool, ToolContext, ToolOutput};
use crate::dto::agent::{ApprovalDto, ApprovalScriptDto, ToolResultMetaDto};
use crate::services::agent::permission::{self, Capability};
use crate::services::agent::{plan, shell};

pub struct RunShell;

/// 审批卡只附脚本开头，避免超长文件拖慢渲染。
const SCRIPT_PREVIEW_CHARS: usize = 4000;

struct ScriptAttachment {
    display_path: String,
    full_text: String,
    truncated_text: String,
    truncated: bool,
    digest: u64,
    path: PathBuf,
}

#[async_trait]
impl Tool for RunShell {
    fn name(&self) -> &'static str {
        "run_shell"
    }

    fn description(&self) -> &'static str {
        "在当前工作区根目录执行命令，需要用户逐条审批。默认最多运行 120 秒，可用 timeout_seconds 指定 1 到 600 秒；测试、构建、安装依赖等较慢命令请预先调大时限。命令不支持交互，也不支持常驻后台进程；请只运行会自行退出、不需要输入的命令。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "command": { "type": "string", "description": "要执行的完整命令" },
                "timeout_seconds": { "type": "integer", "minimum": 1, "maximum": 600, "description": "最长运行秒数，默认 120，最大 600" }
            },
            "required": ["command"]
        })
    }

    fn access(&self) -> Access {
        Access::Execute
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let command = match required_string(&args, "command") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let timeout_seconds = match timeout_arg(&args) {
            Ok(value) => value,
            Err(output) => return output,
        };
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        if let Err(message) = permission::check_capability(ctx.mode, Capability::RunShell) {
            return ToolOutput::error(message);
        }
        // 与写工作区共用计划闸门：点执行后先 start_plan，刷新阶段不能运行命令。
        // write_gate 需要阻塞读计划锁，放到阻塞线程执行。
        let gate_ctx = ctx.clone();
        let gate = tokio::task::spawn_blocking(move || {
            plan::write_gate(&gate_ctx, super::FileTarget::Workspace)
        })
        .await;
        match gate {
            Ok(Ok(())) => {}
            Ok(Err(message)) => return ToolOutput::error(message),
            Err(err) => return ToolOutput::error(format!("检查计划状态失败: {err}")),
        }

        let scripts = extract_scripts(ctx, &command);
        let risk_scripts: Vec<(String, String)> = scripts
            .iter()
            .map(|script| (script.display_path.clone(), script.full_text.clone()))
            .collect();
        let approval = ApprovalDto::Shell {
            command: command.clone(),
            timeout_seconds,
            scripts: scripts
                .iter()
                .map(|script| ApprovalScriptDto {
                    path: script.display_path.clone(),
                    content: script.truncated_text.clone(),
                    truncated: script.truncated,
                })
                .collect(),
            risks: sensitive::shell_risk_hints(&command, &risk_scripts),
        };
        if let Err(output) = permission::authorize_shell(ctx, approval).await {
            return output;
        }
        if ctx.cancel.is_cancelled() {
            return cancelled_output();
        }
        // 批准后启动前核对脚本内容，避免等待审批期间被换掉
        for script in &scripts {
            match script_digest(&script.path) {
                Ok(Some(digest)) if digest == script.digest => {}
                _ => {
                    return ToolOutput::error(format!(
                        "脚本 {} 在等待审批期间已变化或不存在，未执行命令",
                        script.display_path
                    ));
                }
            }
        }

        let events = ctx.events.clone();
        let call_id = ctx.call_id.clone();
        let on_delta = events.map(|events| {
            Arc::new(move |delta: String| {
                events.tool_output_delta(call_id.clone(), delta);
            }) as Arc<dyn Fn(String) + Send + Sync>
        });
        let result = match shell::run_command(shell::ShellRequest {
            command,
            cwd: ctx.workspace_root.clone(),
            timeout: Duration::from_secs(u64::from(timeout_seconds)),
            cancel: ctx.cancel.clone(),
            on_delta,
        })
        .await
        {
            Ok(result) => result,
            Err(message) => return ToolOutput::error(message),
        };
        let meta = ToolResultMetaDto::Shell {
            exit_code: result.exit_code,
            timed_out: result.timed_out,
            cancelled: result.cancelled,
        };
        let body = format_shell_result(&result, timeout_seconds);
        let mut output = if result.is_error() {
            ToolOutput::error(body)
        } else {
            ToolOutput::ok(body)
        };
        output.meta = Some(meta);
        output
    }
}

fn timeout_arg(args: &Value) -> Result<u32, ToolOutput> {
    match args.get("timeout_seconds") {
        None | Some(Value::Null) => shell::validate_timeout(None).map_err(ToolOutput::error),
        Some(Value::Number(number)) => {
            let Some(value) = number.as_i64() else {
                return Err(ToolOutput::error("timeout_seconds 必须是 1 到 600 的整数"));
            };
            shell::validate_timeout(Some(value)).map_err(ToolOutput::error)
        }
        Some(_) => Err(ToolOutput::error("timeout_seconds 必须是 1 到 600 的整数")),
    }
}

fn format_shell_result(result: &shell::ShellResult, timeout_seconds: u32) -> String {
    let body = result.output.as_str();
    if result.timed_out {
        let mut text =
            format!("命令已超时：本次时限 {timeout_seconds} 秒，进程树已结束，已有改动会保留。");
        if timeout_seconds < 600 {
            text.push_str(
                "\n请先检查输出是否在等待输入或启动了常驻进程；确需更久时可调大 timeout_seconds 重试。",
            );
        }
        if !body.is_empty() {
            text.push_str("\n超时前的输出：\n");
            text.push_str(body);
        }
        return text;
    }
    if result.cancelled {
        let mut text = "命令已取消：进程树已结束，已有改动会保留。".to_string();
        if !body.is_empty() {
            text.push_str("\n取消前的输出：\n");
            text.push_str(body);
        }
        return text;
    }
    match result.exit_code {
        Some(0) => {
            if body.is_empty() {
                "无输出".to_string()
            } else {
                body.to_string()
            }
        }
        Some(code) => {
            let mut text = format!("命令退出码：{code}");
            if !body.is_empty() {
                text.push('\n');
                text.push_str(body);
            }
            text
        }
        None => {
            let mut text = "命令未正常结束".to_string();
            if !body.is_empty() {
                text.push('\n');
                text.push_str(body);
            }
            text
        }
    }
}

fn extract_scripts(ctx: &ToolContext, command: &str) -> Vec<ScriptAttachment> {
    let mut candidates = Vec::new();
    for segment in split_segments(command) {
        let words = split_words(&segment);
        let Some(first) = words.first() else {
            continue;
        };
        candidates.push(first.clone());
        if let Some(script) = interpreter_script(first, &words[1..]) {
            candidates.push(script);
        }
    }
    let mut result = Vec::new();
    let mut seen = Vec::new();
    for candidate in candidates {
        let candidate = strip_quotes(&candidate);
        if candidate.is_empty() {
            continue;
        }
        let Ok(path) = resolve_in_workspace(ctx, candidate) else {
            continue;
        };
        if seen.iter().any(|seen: &PathBuf| seen == &path) {
            continue;
        }
        seen.push(path.clone());
        if sensitive::check_path(&path, &path, Intent::Read, &ctx.paths).is_err() {
            continue;
        }
        let Ok(metadata) = std::fs::metadata(&path) else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let display_path = path
            .strip_prefix(&ctx.workspace_root)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let digest = digest_text(&text);
        let truncated = text.chars().count() > SCRIPT_PREVIEW_CHARS;
        let truncated_text: String = if truncated {
            text.chars().take(SCRIPT_PREVIEW_CHARS).collect()
        } else {
            text.clone()
        };
        result.push(ScriptAttachment {
            display_path,
            full_text: text,
            truncated_text,
            truncated,
            digest,
            path,
        });
    }
    result
}

fn script_digest(path: &Path) -> Result<Option<u64>, ()> {
    match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(|text| Some(digest_text(&text)))
            .map_err(|_| ()),
        Err(_) => Ok(None),
    }
}

fn digest_text(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// 按常见 shell 连接符切段，尽量不切开引号里的内容。
fn split_segments(command: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = command.chars().peekable();
    while let Some(ch) = chars.next() {
        if let Some(active) = quote {
            current.push(ch);
            if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                current.push(ch);
            }
            ';' | '\n' | '\r' => {
                if !current.trim().is_empty() {
                    segments.push(std::mem::take(&mut current));
                }
            }
            '&' | '|' => {
                if chars.peek() == Some(&ch) {
                    chars.next();
                }
                if !current.trim().is_empty() {
                    segments.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.trim().is_empty() {
        segments.push(current);
    }
    segments
}

fn split_words(segment: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    // 保留 `\`：Windows 路径把它当分隔符，按转义丢掉会让 `.\script.ps1` 对不上工作区文件。
    for ch in segment.chars() {
        if let Some(active) = quote {
            current.push(ch);
            if ch == active {
                quote = None;
            }
            continue;
        }
        match ch {
            '\'' | '"' => {
                quote = Some(ch);
                current.push(ch);
            }
            c if c.is_whitespace() => {
                if !current.is_empty() {
                    words.push(std::mem::take(&mut current));
                }
            }
            _ => current.push(ch),
        }
    }
    if !current.is_empty() {
        words.push(current);
    }
    words
}

fn strip_quotes(word: &str) -> &str {
    let trimmed = word.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    }
}

fn interpreter_script(program: &str, args: &[String]) -> Option<String> {
    let name = Path::new(strip_quotes(program))
        .file_name()
        .and_then(|value| value.to_str())?
        .to_ascii_lowercase();
    let is_powershell = matches!(
        name.as_str(),
        "powershell" | "powershell.exe" | "pwsh" | "pwsh.exe"
    );
    let is_cmd = matches!(name.as_str(), "cmd" | "cmd.exe");
    let is_script_interpreter = matches!(
        name.as_str(),
        "sh" | "bash" | "zsh" | "python" | "python3" | "py" | "node" | "node.exe"
    ) || is_powershell
        || is_cmd;
    if !is_script_interpreter {
        return None;
    }
    let value_options = [
        "-executionpolicy",
        "-ep",
        "-workingdirectory",
        "-windowstyle",
        "-outputformat",
        "-inputformat",
        "-configurationname",
        "-version",
    ];
    let mut index = 0;
    while index < args.len() {
        let arg = strip_quotes(&args[index]);
        let lower = arg.to_ascii_lowercase();
        if is_powershell && (lower == "-file" || lower == "-f") {
            return args.get(index + 1).cloned();
        }
        if is_cmd && (lower == "/c" || lower == "/k") {
            return args.get(index + 1).cloned();
        }
        if lower == "-m" || lower == "-e" || lower == "-c" {
            return None;
        }
        if value_options.contains(&lower.as_str()) {
            index += 2;
            continue;
        }
        if lower.starts_with('-') || (is_cmd && lower.starts_with('/')) {
            index += 1;
            continue;
        }
        return Some(arg.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex as StdMutex};

    use crate::dto::agent::{AgentEventDto, ApprovalDecision};
    use crate::services::agent::events::EventSink;
    use crate::services::agent::interaction::InteractionBroker;
    use crate::services::agent::outside::OutsideAccess;
    use crate::services::agent::paths::AgentPaths;
    use tokio_util::sync::CancellationToken;

    fn context(
        root: &std::path::Path,
        broker: Arc<InteractionBroker>,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) -> ToolContext {
        ToolContext {
            workspace_root: root.to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: crate::dto::agent::RunMode::Execute,
            current_plan: None,
            read_state: Arc::new(crate::services::agent::tools::ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: Some(EventSink::main("s", emit)),
            call_id: "call-shell".into(),
            paths: Arc::new(AgentPaths::isolated()),
            outside: Arc::new(OutsideAccess::new()),
            interaction: broker,
            steer: None,
            workspace_id: "w".into(),
        }
    }

    #[tokio::test]
    async fn approval_precedes_execution_and_reports_result() {
        let dir = tempfile::tempdir().unwrap();
        let broker = Arc::new(InteractionBroker::new());
        let broker_emit = broker.clone();
        let seen = Arc::new(StdMutex::new(Vec::new()));
        let seen_clone = seen.clone();
        let emit = Arc::new(move |event: AgentEventDto| {
            seen_clone.lock().unwrap().push(event.clone());
            if let AgentEventDto::ApprovalRequired {
                call_id, approval, ..
            } = event
            {
                assert!(matches!(approval, ApprovalDto::Shell { .. }));
                broker_emit
                    .respond_approval(&call_id, ApprovalDecision::Allow)
                    .unwrap();
            }
        });
        let command = if cfg!(windows) {
            "Write-Output approved"
        } else {
            "printf approved"
        };
        let output = RunShell
            .run(
                &context(dir.path(), broker, emit),
                json!({ "command": command, "timeout_seconds": 30 }),
            )
            .await;
        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("approved"));
        assert!(matches!(
            output.meta,
            Some(ToolResultMetaDto::Shell {
                exit_code: Some(0),
                timed_out: false,
                cancelled: false
            })
        ));
        let events = seen.lock().unwrap();
        let approval = events
            .iter()
            .find_map(|event| match event {
                AgentEventDto::ApprovalRequired { approval, .. } => Some(approval),
                _ => None,
            })
            .unwrap();
        match approval {
            ApprovalDto::Shell {
                timeout_seconds, ..
            } => {
                assert_eq!(*timeout_seconds, 30);
            }
            _ => panic!("审批类型错误"),
        }
    }

    #[tokio::test]
    async fn invalid_timeout_does_not_ask_for_approval() {
        let dir = tempfile::tempdir().unwrap();
        let broker = Arc::new(InteractionBroker::new());
        let asked = Arc::new(StdMutex::new(false));
        let asked_clone = asked.clone();
        let emit = Arc::new(move |event: AgentEventDto| {
            if matches!(event, AgentEventDto::ApprovalRequired { .. }) {
                *asked_clone.lock().unwrap() = true;
            }
        });
        let output = RunShell
            .run(
                &context(dir.path(), broker, emit),
                json!({ "command": "echo hi", "timeout_seconds": 601 }),
            )
            .await;
        assert!(output.is_error);
        assert!(output.output.contains("1 到 600"));
        assert!(!*asked.lock().unwrap());
    }

    #[tokio::test]
    async fn denied_command_is_not_executed() {
        let dir = tempfile::tempdir().unwrap();
        let broker = Arc::new(InteractionBroker::new());
        let broker_emit = broker.clone();
        let emit = Arc::new(move |event: AgentEventDto| {
            if let AgentEventDto::ApprovalRequired { call_id, .. } = event {
                broker_emit
                    .respond_approval(&call_id, ApprovalDecision::Deny)
                    .unwrap();
            }
        });
        let command = if cfg!(windows) {
            "Write-Output never"
        } else {
            "printf never"
        };
        let output = RunShell
            .run(
                &context(dir.path(), broker, emit),
                json!({ "command": command }),
            )
            .await;
        assert!(output.is_error);
        assert!(output.output.contains("拒绝"));
        assert!(!output.output.contains("never"));
    }

    #[test]
    fn splits_chained_commands_and_interpreter_scripts() {
        let segments = split_segments("cd a && bash -u run.sh; echo done | node app.js");
        assert_eq!(segments.len(), 4);
        assert!(segments[1].contains("bash -u run.sh"));
        let words = split_words(&segments[1]);
        assert_eq!(
            interpreter_script(&words[0], &words[1..]).as_deref(),
            Some("run.sh")
        );
        let words = split_words("powershell -ExecutionPolicy Bypass -File tools/check.ps1");
        assert_eq!(
            interpreter_script(&words[0], &words[1..]).as_deref(),
            Some("tools/check.ps1")
        );
        let words = split_words(r"powershell -NoProfile -File .\m4-hello.ps1");
        assert_eq!(
            interpreter_script(&words[0], &words[1..]).as_deref(),
            Some(r".\m4-hello.ps1")
        );
        let words = split_words(r"powershell -File scripts\m4-hello.ps1");
        assert_eq!(
            interpreter_script(&words[0], &words[1..]).as_deref(),
            Some(r"scripts\m4-hello.ps1")
        );
    }

    #[test]
    fn attaches_workspace_script() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("scripts")).unwrap();
        std::fs::write(
            dir.path().join("m4-hello.ps1"),
            "Write-Output from-script\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("scripts").join("m4-hello.ps1"),
            "Write-Output nested\n",
        )
        .unwrap();
        let broker = Arc::new(InteractionBroker::new());
        let emit = Arc::new(|_: AgentEventDto| {});
        let ctx = context(dir.path(), broker, emit);

        let scripts = extract_scripts(&ctx, "powershell -NoProfile -File ./m4-hello.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].full_text.contains("from-script"));

        let scripts = extract_scripts(&ctx, "./m4-hello.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].full_text.contains("from-script"));

        let scripts = extract_scripts(&ctx, "powershell -File scripts/m4-hello.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].full_text.contains("nested"));
    }

    #[cfg(windows)]
    #[test]
    fn attaches_workspace_script_written_with_backslash_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("scripts")).unwrap();
        std::fs::write(
            dir.path().join("m4-hello.ps1"),
            "Write-Output from-script\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join("scripts").join("m4-hello.ps1"),
            "Write-Output nested\n",
        )
        .unwrap();
        let broker = Arc::new(InteractionBroker::new());
        let emit = Arc::new(|_: AgentEventDto| {});
        let ctx = context(dir.path(), broker, emit);

        let scripts = extract_scripts(&ctx, r"powershell -NoProfile -File .\m4-hello.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].full_text.contains("from-script"));

        let scripts = extract_scripts(&ctx, r".\m4-hello.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].full_text.contains("from-script"));

        let scripts = extract_scripts(&ctx, r"powershell -File scripts\m4-hello.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].full_text.contains("nested"));
    }

    #[test]
    fn long_script_preview_keeps_only_the_beginning() {
        let dir = tempfile::tempdir().unwrap();
        let body = "a".repeat(SCRIPT_PREVIEW_CHARS + 1);
        std::fs::write(dir.path().join("long.ps1"), &body).unwrap();
        let broker = Arc::new(InteractionBroker::new());
        let emit = Arc::new(|_: AgentEventDto| {});
        let ctx = context(dir.path(), broker, emit);

        let scripts = extract_scripts(&ctx, "./long.ps1");
        assert_eq!(scripts.len(), 1);
        assert!(scripts[0].truncated);
        assert_eq!(
            scripts[0].truncated_text.chars().count(),
            SCRIPT_PREVIEW_CHARS
        );
        assert_eq!(scripts[0].full_text, body);
    }

    #[test]
    fn quoted_delimiters_do_not_split_command() {
        let segments = split_segments("echo 'a;b' && echo \"c|d\"");
        assert_eq!(segments.len(), 2);
        assert!(segments[0].contains("a;b"));
    }
}
