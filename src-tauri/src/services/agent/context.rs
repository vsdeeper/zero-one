//! system prompt 组装。

use std::path::Path;

use chrono::Local;

use super::tools::READ_GUIDANCE;

/// 放在最近一条用户消息之前的工作区说明，标记用于下一轮替换
pub const WORKSPACE_CONTEXT_PREFIX: &str = "<workspace-context>";

/// 组装主 agent 的 system prompt：操作系统与 shell、工作区根路径、当前日期和工具使用准则
pub fn build_system_prompt(workspace_root: &Path) -> String {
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
当前工作区根路径：{}\n\
当前工作区根路径以本提示和最近一条用户消息前的工作区说明为准。对话历史中如果出现过其他工作区路径，那是切换工作区或重新指定路径之前的路径，不能作为当前路径。\n\
当前日期：{date}\n\
\n\
工具使用准则：\n\
- 先搜索再修改，编辑前必须读过文件，不确定时询问用户。\n\
- {READ_GUIDANCE}\n\
- 工具只能访问当前工作区内的路径，工作区外的路径会被拒绝。",
        workspace_root.display()
    )
}

/// 靠近当前问题重申工作区路径，避免模型沿用历史回答里的旧路径
pub fn build_workspace_context(workspace_root: &Path) -> String {
    format!(
        "{WORKSPACE_CONTEXT_PREFIX}\n\
本轮当前工作区根路径：{}\n\
用户询问当前工作区或所在目录时，以这个路径为准。对话历史中此前回答里出现的其他工作区路径已经过时，不要沿用。\n\
</workspace-context>",
        workspace_root.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_contains_environment_workspace_and_guidance() {
        let prompt = build_system_prompt(Path::new("D:\\work\\project"));
        assert!(prompt.contains(
            "你是 Zero One 中的智能助手。请简洁回答用户，使用用户当前消息所用的语言。用户明确要求使用某种语言时，按用户的要求回答。"
        ));
        assert!(!prompt.contains("请用简洁中文回答用户"));
        assert!(prompt.contains("工作区中可能是代码、设计资料、文档或其他文件。"));
        assert!(prompt.contains("根据用户当前的任务和工作区中的内容决定处理方式"));
        assert!(!prompt.contains("编码助手"));
        assert!(!prompt.contains("使用者也不一定是程序员"));
        assert!(prompt.contains("D:\\work\\project"));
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
        assert!(context.contains("D:\\work\\zero-one"));
    }
}
