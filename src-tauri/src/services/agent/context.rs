//! system prompt 组装。

use std::path::Path;

use chrono::Local;

use super::tools::READ_GUIDANCE;

/// 工作区说明的起始标记；路径变化时追加新说明，旧说明留在原处
pub const WORKSPACE_CONTEXT_PREFIX: &str = "<workspace-context>";

/// 说明里固定的路径行，用来判断最后一条说明是否仍是当前路径
const WORKSPACE_PATH_LINE_PREFIX: &str = "从这条消息起，工作区根路径：";

/// 组装主 agent 的 system prompt：操作系统与 shell、当前日期和工具使用准则。
/// 具体路径不写进这里，避免重新指定路径后改写请求开头。
pub fn build_system_prompt() -> String {
    let os = match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    };
    let shell = if cfg!(windows) {
        "PowerShell"
    } else if cfg!(target_os = "macos") {
        "zsh"
    } else {
        "bash"
    };
    let date = Local::now().format("%Y-%m-%d");
    format!(
        "你是 Zero One 中的智能助手。请简洁回答用户，使用用户当前消息所用的语言。用户明确要求使用某种语言时，按用户的要求回答。\n\
工作区中可能是代码、设计资料、文档或其他文件。\n\
根据用户当前的任务和工作区中的内容决定处理方式，用适合该任务的方式回答。\n\
处理文件时遵守下面的工具使用准则。\n\
当前操作系统是 {os}，shell 是 {shell}。\n\
当前工作区根路径以历史中最后一条工作区说明为准。对话历史中如果出现过其他工作区路径，那是切换工作区或重新指定路径之前的路径，不能作为当前路径。\n\
当前日期：{date}\n\
\n\
工具使用准则：\n\
- 先搜索再修改，编辑前必须读过文件，不确定时询问用户。\n\
- {READ_GUIDANCE}\n\
- 工具只能访问当前工作区内的路径，工作区外的路径会被拒绝。"
    )
}

/// 声明从这条消息起的工作区路径。旧说明不改写，当前路径以最后一条为准。
pub fn build_workspace_context(workspace_root: &Path) -> String {
    format!(
        "{WORKSPACE_CONTEXT_PREFIX}\n\
{WORKSPACE_PATH_LINE_PREFIX}{}\n\
此前说明和历史回答里的其他工作区路径已经过时。用户询问当前工作区或所在目录时，以最后一条工作区说明为准。\n\
</workspace-context>",
        workspace_root.display()
    )
}

/// 读出工作区说明里声明的路径；格式对不上时返回空，调用方按需要追加新说明
pub fn workspace_context_path(text: &str) -> Option<&str> {
    if !text.starts_with(WORKSPACE_CONTEXT_PREFIX) {
        return None;
    }
    text.lines()
        .find_map(|line| line.strip_prefix(WORKSPACE_PATH_LINE_PREFIX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_contains_environment_and_guidance_without_workspace_path() {
        let prompt = build_system_prompt();
        assert!(prompt.contains(
            "你是 Zero One 中的智能助手。请简洁回答用户，使用用户当前消息所用的语言。用户明确要求使用某种语言时，按用户的要求回答。"
        ));
        assert!(!prompt.contains("请用简洁中文回答用户"));
        assert!(prompt.contains("工作区中可能是代码、设计资料、文档或其他文件。"));
        assert!(prompt.contains("根据用户当前的任务和工作区中的内容决定处理方式"));
        assert!(!prompt.contains("编码助手"));
        assert!(!prompt.contains("使用者也不一定是程序员"));
        assert!(!prompt.contains("D:\\work\\project"));
        assert!(prompt.contains("最后一条工作区说明"));
        assert!(prompt.contains(READ_GUIDANCE));
        assert!(prompt.contains("先搜索再修改"));
        assert!(prompt.contains("当前日期"));
        if cfg!(windows) {
            assert!(prompt.contains("PowerShell"));
        }
    }

    #[test]
    fn workspace_context_contains_current_path() {
        let context = build_workspace_context(Path::new("D:\\work\\zero-one"));
        assert!(context.starts_with(WORKSPACE_CONTEXT_PREFIX));
        assert_eq!(workspace_context_path(&context), Some("D:\\work\\zero-one"));
    }
}
