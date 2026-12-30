//! 统一命令执行入口：shell 选择、进程树、超时、环境与输出整理。

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::{Child, Command};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const HEAD_CHARS: usize = 5000;
const TAIL_CHARS: usize = 15000;
const OUTPUT_LIMIT_CHARS: usize = HEAD_CHARS + TAIL_CHARS;
const LINE_LIMIT_CHARS: usize = 20000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    PowerShell,
    Zsh,
    Bash,
    Sh,
}

impl ShellKind {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::PowerShell => "PowerShell",
            Self::Zsh => "zsh",
            Self::Bash => "bash",
            Self::Sh => "sh",
        }
    }

    fn command(self, command: &str) -> (String, Vec<String>) {
        match self {
            Self::PowerShell => (
                "powershell.exe".to_string(),
                vec![
                    "-NonInteractive".to_string(),
                    "-NoProfile".to_string(),
                    "-Command".to_string(),
                    command.to_string(),
                ],
            ),
            Self::Zsh => (
                "zsh".to_string(),
                vec!["-c".to_string(), command.to_string()],
            ),
            Self::Bash => (
                "bash".to_string(),
                vec!["-c".to_string(), command.to_string()],
            ),
            Self::Sh => (
                "sh".to_string(),
                vec!["-c".to_string(), command.to_string()],
            ),
        }
    }
}

/// 环境说明与 run_shell 共用同一套选择结果。
pub fn resolve_shell() -> ShellKind {
    if cfg!(windows) {
        ShellKind::PowerShell
    } else if cfg!(target_os = "macos") {
        if command_exists("zsh") {
            ShellKind::Zsh
        } else {
            ShellKind::Sh
        }
    } else if command_exists("bash") {
        ShellKind::Bash
    } else {
        ShellKind::Sh
    }
}

pub fn shell_display_name() -> &'static str {
    resolve_shell().display_name()
}

fn command_exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| {
                let candidate = dir.join(name);
                candidate.is_file()
            })
        })
        .unwrap_or(false)
}

pub struct ShellRequest {
    pub command: String,
    pub cwd: PathBuf,
    pub timeout: Duration,
    pub cancel: CancellationToken,
    pub on_delta: Option<Arc<dyn Fn(String) + Send + Sync>>,
}

#[derive(Debug)]
pub struct ShellResult {
    pub output: String,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub cancelled: bool,
}

impl ShellResult {
    pub fn is_error(&self) -> bool {
        self.timed_out || self.cancelled || self.exit_code != Some(0)
    }
}

pub async fn run_command(request: ShellRequest) -> Result<ShellResult, String> {
    let shell = resolve_shell();
    let (program, args) = shell.command(&request.command);
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(&request.cwd)
        .env("PAGER", "cat")
        .env("GIT_PAGER", "cat")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);

    let mut child = command
        .spawn()
        .map_err(|err| format!("无法启动命令: {err}"))?;
    let tree = ProcessTree::attach(&child);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, mut rx) = mpsc::channel::<(u8, Vec<u8>)>(64);
    let mut readers = 0;
    if let Some(stdout) = stdout {
        readers += 1;
        let tx = tx.clone();
        tokio::spawn(pump_reader(stdout, 0, tx));
    }
    if let Some(stderr) = stderr {
        readers += 1;
        let tx = tx.clone();
        tokio::spawn(pump_reader(stderr, 1, tx));
    }
    drop(tx);

    let timeout = tokio::time::sleep(request.timeout);
    tokio::pin!(timeout);
    let mut status = None;
    let mut process_finished = false;
    let mut timed_out = false;
    let mut cancelled = false;
    let mut tree_cleaned = false;
    let mut decoders = [StreamDecoder::new(), StreamDecoder::new()];
    let mut processor = OutputProcessor::new(request.on_delta.clone());

    loop {
        if process_finished && readers == 0 && (timed_out || cancelled || tree_cleaned) {
            break;
        }
        tokio::select! {
            biased;
            _ = request.cancel.cancelled(), if !cancelled && !process_finished => {
                cancelled = true;
                tree.terminate();
            }
            _ = &mut timeout, if !timed_out && !cancelled && !process_finished => {
                timed_out = true;
                tree.terminate();
            }
            result = child.wait(), if !process_finished => {
                match result {
                    Ok(exit) => status = Some(exit),
                    Err(_) => {
                        timed_out = true;
                        tree.terminate();
                    }
                }
                process_finished = true;
                if !tree_cleaned {
                    // 外层 shell 退出后结束残留子进程，再等管道自然结束
                    tree.terminate();
                    tree_cleaned = true;
                }
            }
            item = rx.recv(), if readers > 0 => {
                match item {
                    Some((index, bytes)) => {
                        let text = decoders[index as usize].decode(&bytes);
                        processor.feed(&text);
                    }
                    None => readers = 0,
                }
            }
        }
    }
    let (tail0, tail1) = (decoders[0].finish(), decoders[1].finish());
    processor.feed(&tail0);
    processor.feed(&tail1);
    processor.finish();

    // 超时或取消不填退出码，由状态字段说明
    let exit_code = if timed_out || cancelled {
        None
    } else {
        status.and_then(|exit| exit.code())
    };
    Ok(ShellResult {
        output: processor.output(),
        exit_code,
        timed_out,
        cancelled,
    })
}

async fn pump_reader<R: AsyncRead + Unpin>(
    mut reader: R,
    index: u8,
    tx: mpsc::Sender<(u8, Vec<u8>)>,
) {
    let mut buffer = [0u8; 8192];
    loop {
        match reader.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(count) => {
                if tx.send((index, buffer[..count].to_vec())).await.is_err() {
                    break;
                }
            }
        }
    }
}

#[cfg(windows)]
struct ProcessTree {
    /// 以整数保存句柄，避免裸指针让整个 future 变成 !Send
    job: Option<usize>,
}

#[cfg(windows)]
impl ProcessTree {
    fn attach(child: &Child) -> Self {
        use windows::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let handle = unsafe { CreateJobObjectW(None, None) }.ok();
        let Some(job) = handle else {
            return Self { job: None };
        };
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            let _ = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
        }
        if let Some(raw) = child.raw_handle() {
            unsafe {
                let _ = AssignProcessToJobObject(
                    job,
                    windows::Win32::Foundation::HANDLE(raw as *mut _),
                );
            }
        }
        Self {
            job: Some(job.0 as usize),
        }
    }

    fn terminate(&self) {
        if let Some(job) = self.job {
            unsafe {
                let _ = windows::Win32::System::JobObjects::TerminateJobObject(
                    windows::Win32::Foundation::HANDLE(job as *mut _),
                    1,
                );
            }
        }
    }
}

#[cfg(windows)]
impl Drop for ProcessTree {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(
                    windows::Win32::Foundation::HANDLE(job as *mut _),
                );
            }
        }
    }
}

#[cfg(unix)]
struct ProcessTree {
    pid: Option<u32>,
}

#[cfg(unix)]
impl ProcessTree {
    fn attach(child: &Child) -> Self {
        Self { pid: child.id() }
    }

    fn terminate(&self) {
        if let Some(pid) = self.pid {
            unsafe {
                libc::kill(-(pid as i32), libc::SIGKILL);
            }
        }
    }
}

#[cfg(not(any(windows, unix)))]
struct ProcessTree;

#[cfg(not(any(windows, unix)))]
impl ProcessTree {
    fn attach(_child: &Child) -> Self {
        Self
    }

    fn terminate(&self) {}
}

struct AnsiFilter {
    state: AnsiState,
}

#[derive(Clone, Copy)]
enum AnsiState {
    Normal,
    Esc,
    Csi,
    Osc,
    OscEsc,
}

impl AnsiFilter {
    fn new() -> Self {
        Self {
            state: AnsiState::Normal,
        }
    }

    /// 返回去掉控制序列后应保留的字符；None 表示当前字符被消费。
    fn feed(&mut self, ch: char) -> Option<char> {
        match self.state {
            AnsiState::Normal => {
                if ch == '\u{1b}' {
                    self.state = AnsiState::Esc;
                    None
                } else {
                    Some(ch)
                }
            }
            AnsiState::Esc => {
                match ch {
                    '[' => self.state = AnsiState::Csi,
                    ']' => self.state = AnsiState::Osc,
                    _ => self.state = AnsiState::Normal,
                }
                None
            }
            AnsiState::Csi => {
                if ('\u{40}'..='\u{7e}').contains(&ch) {
                    self.state = AnsiState::Normal;
                }
                None
            }
            AnsiState::Osc => {
                if ch == '\u{07}' {
                    self.state = AnsiState::Normal;
                } else if ch == '\u{1b}' {
                    self.state = AnsiState::OscEsc;
                }
                None
            }
            AnsiState::OscEsc => {
                self.state = if ch == '\\' {
                    AnsiState::Normal
                } else if ch == '\u{1b}' {
                    AnsiState::OscEsc
                } else {
                    AnsiState::Osc
                };
                None
            }
        }
    }
}

struct OutputProcessor {
    ansi: AnsiFilter,
    line: VecDeque<char>,
    pending_cr: bool,
    buffer: TruncatingBuffer,
    pending_delta: String,
    last_emit: Instant,
    on_delta: Option<Arc<dyn Fn(String) + Send + Sync>>,
    started: bool,
}

impl OutputProcessor {
    fn new(on_delta: Option<Arc<dyn Fn(String) + Send + Sync>>) -> Self {
        Self {
            ansi: AnsiFilter::new(),
            line: VecDeque::new(),
            pending_cr: false,
            buffer: TruncatingBuffer::default(),
            pending_delta: String::new(),
            last_emit: Instant::now(),
            on_delta,
            started: false,
        }
    }

    fn feed(&mut self, text: &str) {
        for ch in text.chars() {
            let Some(ch) = self.ansi.feed(ch) else {
                continue;
            };
            match ch {
                '\n' => {
                    self.pending_cr = false;
                    self.commit_line(true);
                }
                '\r' => {
                    if self.pending_cr {
                        self.line.clear();
                    }
                    self.pending_cr = true;
                }
                '\t' => {
                    if self.pending_cr {
                        self.line.clear();
                        self.pending_cr = false;
                    }
                    self.push_line('\t');
                }
                ch if ch.is_control() => {}
                ch => {
                    if self.pending_cr {
                        self.line.clear();
                        self.pending_cr = false;
                    }
                    self.push_line(ch);
                }
            }
        }
        self.maybe_flush_delta();
    }

    fn push_line(&mut self, ch: char) {
        self.line.push_back(ch);
        while self.line.len() > LINE_LIMIT_CHARS {
            self.line.pop_front();
        }
    }

    fn commit_line(&mut self, newline: bool) {
        let mut text: String = self.line.drain(..).collect();
        let blank = text.trim().is_empty();
        if newline {
            text.push('\n');
        }
        if text.is_empty() {
            return;
        }
        // PowerShell 表格输出常带开头空行，实时输出里也先丢掉
        if !self.started && blank {
            return;
        }
        self.started = true;
        self.buffer.push(&text);
        self.pending_delta.push_str(&text);
    }

    fn maybe_flush_delta(&mut self) {
        if self.pending_delta.is_empty() {
            return;
        }
        if self.last_emit.elapsed() >= Duration::from_millis(200) {
            self.flush_delta();
        }
    }

    fn flush_delta(&mut self) {
        if let Some(on_delta) = &self.on_delta {
            if !self.pending_delta.is_empty() {
                on_delta(std::mem::take(&mut self.pending_delta));
            }
        } else {
            self.pending_delta.clear();
        }
        self.last_emit = Instant::now();
    }

    fn finish(&mut self) {
        if self.pending_cr {
            self.line.clear();
            self.pending_cr = false;
        }
        self.commit_line(false);
        self.flush_delta();
    }

    fn output(&self) -> String {
        self.buffer.finish()
    }
}

#[derive(Default)]
struct TruncatingBuffer {
    all: String,
    head: String,
    tail: VecDeque<char>,
    total: usize,
    truncated: bool,
}

impl TruncatingBuffer {
    fn push(&mut self, text: &str) {
        for ch in text.chars() {
            self.total += 1;
            if !self.truncated {
                self.all.push(ch);
                if self.total > OUTPUT_LIMIT_CHARS {
                    self.truncated = true;
                    let chars: Vec<char> = self.all.chars().collect();
                    self.head = chars[..HEAD_CHARS].iter().collect();
                    self.tail = chars[chars.len() - TAIL_CHARS..].iter().copied().collect();
                    self.all.clear();
                }
            } else {
                self.tail.push_back(ch);
                if self.tail.len() > TAIL_CHARS {
                    self.tail.pop_front();
                }
            }
        }
    }

    fn finish(&self) -> String {
        if !self.truncated {
            return trim_output_edges(&self.all);
        }
        let omitted = self.total - OUTPUT_LIMIT_CHARS;
        let tail: String = self.tail.iter().collect();
        format!(
            "{}\n……已省略 {omitted} 个字符……\n{}\n截断时提示：需要中间内容时可缩小范围或先过滤输出再执行。",
            trim_leading_blank_lines(&self.head),
            trim_trailing_blank_lines(&tail)
        )
    }
}

/// 去掉首尾空行。PowerShell 格式化输出常带这些空行，卡片会显得空一块。
fn trim_output_edges(text: &str) -> String {
    trim_trailing_blank_lines(trim_leading_blank_lines(text)).to_string()
}

fn trim_leading_blank_lines(text: &str) -> &str {
    let mut rest = text;
    while let Some(index) = rest.find('\n') {
        if rest[..index].trim().is_empty() {
            rest = &rest[index + 1..];
        } else {
            break;
        }
    }
    if !rest.contains('\n') && rest.trim().is_empty() {
        ""
    } else {
        rest
    }
}

fn trim_trailing_blank_lines(text: &str) -> &str {
    let mut end = text.len();
    loop {
        if end == 0 {
            return "";
        }
        let region = &text[..end];
        let body = region.strip_suffix('\n').unwrap_or(region);
        let line_start = body.rfind('\n').map(|index| index + 1).unwrap_or(0);
        if !body[line_start..].trim().is_empty() {
            return region;
        }
        end = line_start;
    }
}

struct StreamDecoder {
    pending: Vec<u8>,
    #[cfg(windows)]
    fallback: Option<encoding_rs::Decoder>,
}

impl StreamDecoder {
    fn new() -> Self {
        Self {
            pending: Vec::new(),
            #[cfg(windows)]
            fallback: None,
        }
    }

    fn decode(&mut self, chunk: &[u8]) -> String {
        #[cfg(windows)]
        if self.fallback.is_some() {
            return self.decode_fallback(chunk);
        }
        self.pending.extend_from_slice(chunk);
        let mut output = String::new();
        match std::str::from_utf8(&self.pending) {
            Ok(text) => {
                output.push_str(text);
                self.pending.clear();
            }
            Err(err) => {
                let valid = err.valid_up_to();
                if valid > 0 {
                    output
                        .push_str(std::str::from_utf8(&self.pending[..valid]).unwrap_or_default());
                }
                if err.error_len().is_none() {
                    self.pending.drain(..valid);
                } else {
                    let rest = self.pending.split_off(valid);
                    self.pending.clear();
                    #[cfg(windows)]
                    {
                        let encoding = system_encoding();
                        self.fallback = Some(encoding.new_decoder_without_bom_handling());
                        let decoded = self.decode_fallback(&rest);
                        output.push_str(&decoded);
                    }
                    #[cfg(not(windows))]
                    {
                        output.push_str(&String::from_utf8_lossy(&rest));
                    }
                }
            }
        }
        output
    }

    #[cfg(windows)]
    fn decode_fallback(&mut self, chunk: &[u8]) -> String {
        let mut input = std::mem::take(&mut self.pending);
        input.extend_from_slice(chunk);
        let Some(decoder) = self.fallback.as_mut() else {
            return String::from_utf8_lossy(&input).into_owned();
        };
        let mut output = String::new();
        let (_, read, _) = decoder.decode_to_string(&input, &mut output, false);
        self.pending = input[read..].to_vec();
        output
    }

    fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        #[cfg(windows)]
        if let Some(decoder) = self.fallback.as_mut() {
            let input = std::mem::take(&mut self.pending);
            let mut output = String::new();
            let _ = decoder.decode_to_string(&input, &mut output, true);
            return output;
        }
        String::from_utf8_lossy(&std::mem::take(&mut self.pending)).into_owned()
    }
}

#[cfg(windows)]
fn system_encoding() -> &'static encoding_rs::Encoding {
    let codepage = unsafe { windows::Win32::Globalization::GetOEMCP() };
    match codepage {
        936 => encoding_rs::GBK,
        950 => encoding_rs::BIG5,
        932 => encoding_rs::SHIFT_JIS,
        949 => encoding_rs::EUC_KR,
        65001 => encoding_rs::UTF_8,
        _ => encoding_rs::WINDOWS_1252,
    }
}

pub fn validate_timeout(value: Option<i64>) -> Result<u32, String> {
    match value {
        None => Ok(120),
        Some(value) if (1..=600).contains(&value) => Ok(value as u32),
        Some(value) => Err(format!(
            "timeout_seconds 必须是 1 到 600 的整数，收到 {value}"
        )),
    }
}

pub fn cwd_workspace(root: &Path) -> PathBuf {
    root.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_must_be_in_range() {
        assert_eq!(validate_timeout(None).unwrap(), 120);
        assert_eq!(validate_timeout(Some(1)).unwrap(), 1);
        assert_eq!(validate_timeout(Some(600)).unwrap(), 600);
        assert!(validate_timeout(Some(0)).is_err());
        assert!(validate_timeout(Some(601)).is_err());
    }

    #[test]
    fn output_truncation_keeps_head_tail_and_counts() {
        let mut buffer = TruncatingBuffer::default();
        for _ in 0..20001 {
            buffer.push("字");
        }
        let text = buffer.finish();
        assert!(text.contains("已省略 1 个字符"));
        assert!(text.starts_with("字字"));
    }

    #[test]
    fn control_sequences_and_carriage_return_are_cleaned() {
        let mut output = OutputProcessor::new(None);
        output.feed("\u{1b}[31m1%\r2%\r100%\n\u{1b}[0mok");
        output.finish();
        let text = output.output();
        assert!(text.contains("100%\n"));
        assert!(!text.contains("1%"));
        assert!(!text.contains("\u{1b}"));
        assert!(text.ends_with("ok"));
    }

    #[test]
    fn leading_and_trailing_blank_lines_are_removed() {
        let mut output = OutputProcessor::new(None);
        output.feed("\nPath\n----\nC:\\work\n\n\n");
        output.finish();
        assert_eq!(output.output(), "Path\n----\nC:\\work\n");
    }

    #[test]
    fn interior_blank_lines_are_kept() {
        let mut output = OutputProcessor::new(None);
        output.feed("hello\n\nworld\n");
        output.finish();
        assert_eq!(output.output(), "hello\n\nworld\n");
    }

    #[test]
    fn blank_only_output_becomes_empty() {
        let mut output = OutputProcessor::new(None);
        output.feed("\n  \n");
        output.finish();
        assert_eq!(output.output(), "");
    }

    #[tokio::test]
    async fn runs_command_in_workspace_and_captures_output() {
        let dir = tempfile::tempdir().unwrap();
        let command = if cfg!(windows) {
            "Write-Output hello"
        } else {
            "printf hello"
        };
        let result = run_command(ShellRequest {
            command: command.to_string(),
            cwd: dir.path().to_path_buf(),
            timeout: Duration::from_secs(15),
            cancel: CancellationToken::new(),
            on_delta: None,
        })
        .await
        .unwrap();
        assert!(!result.is_error(), "{:?}", result);
        assert!(result.output.contains("hello"), "{}", result.output);
    }

    #[tokio::test]
    async fn command_timeout_terminates_and_reports_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let command = if cfg!(windows) {
            "Start-Sleep -Seconds 5"
        } else {
            "sleep 5"
        };
        let result = run_command(ShellRequest {
            command: command.to_string(),
            cwd: dir.path().to_path_buf(),
            timeout: Duration::from_millis(300),
            cancel: CancellationToken::new(),
            on_delta: None,
        })
        .await
        .unwrap();
        assert!(result.timed_out);
        assert!(result.is_error());
    }
}
