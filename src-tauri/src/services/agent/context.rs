//! system prompt 与按变化频率分层的运行上下文。

use std::path::Path;

use chrono::Local;

use super::permission::{tool_names, RunState};
use super::plan::{self, PlanRecord};
use crate::dto::agent::{PlanStatus, RunMode};

pub const ENVIRONMENT_CONTEXT_PREFIX: &str = "<environment-context>";
/// 工作区说明的起始标记；路径变化时追加新说明，旧说明留在原处
pub const WORKSPACE_CONTEXT_PREFIX: &str = "<workspace-context>";
pub const MODE_CONTEXT_PREFIX: &str = "<mode-context>";
pub const CURRENT_MODE_PREFIX: &str = "<current-mode>";
pub const PLAN_CONTEXT_PREFIX: &str = "<plan-context>";
pub const PLAN_UPDATE_CONTEXT_PREFIX: &str = "<plan-update>";

/// 说明里固定的路径行，用来判断最后一条说明是否仍是当前路径
const WORKSPACE_PATH_LINE_PREFIX: &str = "从这条消息起，工作区根路径：";

const OPTIONAL_AGENT_TOOLS: [&str; 7] = [
    "write_file",
    "edit_file",
    "run_shell",
    "submit_plan",
    "discard_plan",
    "start_plan",
    "update_plan_step",
];

/// 基础提示只放版本级规则，避免日期、环境、模式或计划变化打断缓存前缀。
pub fn build_system_prompt() -> String {
    "你是 Zero One 中的智能助手。请简洁回答用户，使用用户当前消息所用的语言。用户明确要求使用某种语言时，按用户的要求回答。\n\
工作区中可能是代码、设计资料、文档或其他文件。\n\
根据用户当前的任务和工作区中的内容决定处理方式，用适合该任务的方式回答。\n\
运行环境、工作区、运行模式和计划信息，均以历史中最新一条对应说明为准；旧说明和历史中出现的其他工作区路径均已过时。\n\
\n\
工具使用准则：\n\
- 调用工具前先判断用户是否要求执行操作，以及当前模式是否允许；操作不被允许时不调用任何工具做前置查看，直接说明当前模式的限制和应切换到的模式。\n\
- 只能使用本轮 tools 中实际提供的工具；未提供的工具不得调用、猜测或自行编造。\n\
- 先搜索再修改，编辑前必须读过文件，不确定时询问用户。\n\
- 查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。\n\
- 读取工作区外的文件或目录前需要用户审批，修改工作区外的文件每次都需要用户审批；只在任务确实需要时发起。被拒绝的路径本轮不再尝试；受保护的路径不要改用其他工具或命令获取其中的内容。\n\
- 需要用户在几个明确选项中选择时调用 ask_question：一次 1 到 5 题，每题 2 到 3 个选项，题目和选项写简短，题目尽量不超过 40 字，选项尽量不超过 20 字，选项只写内容不要带 A、B、C 序号，只有某个选项明显更合理时才标推荐。开放式问题、能从工作区文件或对话中找到答案的问题，以及不需要选项的确认，直接写在回复里，不调用提问。不要在同一次回复中把 ask_question 与写文件、run_shell 或计划工具一起调用。用户跳过的题表示没有表态，不当作同意推荐项；提问因用户直接发来消息而结束时，按随后的消息判断意图，可能是回答、补充或改变方向，仍需要决定时可以重新提问。\n\
- 运行命令需要用户逐条审批，只在任务确实需要时调用 run_shell；只运行能自行退出、不需要交互的命令。\n\
- 回答简洁，不复述界面已经展示的状态；需要用户操作时直接给出操作。\n\
运行模式规则：\n\
- 询问模式：只能读取工作区回答问题，不能修改、删除、创建文件或执行计划。用户直接要求这些操作时，不调用任何工具，直接提示切换到执行模式。\n\
- 计划模式：用户提出的工作区改动按计划任务处理，读取所需信息并维护、提交当前计划；不能直接修改工作区或执行计划。只有用户明确要求执行当前计划时，才不读取或修改文件，只用一句话提示手动点击计划卡「执行」或切换到执行模式。\n\
- 执行模式：只表示允许使用写工具，不代表用户本轮要求改动或执行。只有用户当前消息明确要求修改、实现或执行时，才修改工作区或继续当前计划；询问、解释、评审、讨论时按需读取并回答，不修改工作区、计划或计划状态；无法判断是否要改动时先回答或询问。若用户当前消息表达要按当前计划执行，先调用 start_plan；若计划正文不存在，不调用工具执行该计划，只提示计划正文仅保存在创建它的设备上，无法执行尚未开始的计划，需要重新生成。若用户只要求修改工作区文件、并未要求按计划执行，仍按普通执行任务处理，不要调用 start_plan。\n\
计划规则：\n\
- 计划正文用 Markdown，结构和标题按任务内容自定，不套固定模板，简单任务几句话说清即可。要让人看完能判断改什么、怎么改、怎样算完成；有重要约束、取舍或明确不做的事时写明。修复问题时说明根因和依据，根因未确认时写怎么排查，不把推测写成结论。\n\
- 待办固定放在正文最后的「## 待办」小节，写成「- [ ] 步骤」形式的任务列表，其他内容都写在它前面；状态标记为 [ ] 未开始、[~] 进行中、[x] 完成、[-] 跳过。\n\
- 执行计划时用 update_plan_step 更新待办状态，不用 edit_file 改计划正文：开始一个待办前标 in_progress，做完标 done，决定不做时标 skipped 并在回复中说明原因。重新执行时略过已标 [x] 或 [-] 的待办，从其余待办继续；全部待办完成或跳过，计划才算完成。\n\
- 当前计划存在、待执行或执行中，都不构成执行指令。执行模式下，修改或提交计划也不等于执行计划；用户只要求修改计划时，不修改工作区，完成后等待用户明确要求执行。\n\
- 点「执行」或用户明确要求按当前计划执行时，先调用 start_plan，再按计划修改工作区。只改工作区文件时不要调用 start_plan，也不要推进计划状态。\n\
- 计划尚未开始执行时，用户明确要求撤销当前计划，只调用 discard_plan，不修改计划正文或工作区。计划已经开始执行后，用户再发消息按插话处理，根据内容判断后续步骤。\n\
- 计划开始执行时冻结正文快照；执行中只使用这份快照，外部编辑器对计划文件的修改不生效，也不能修改计划正文。\n\
- 真正开始执行时，若快照相对上次提交已变化，先读取执行快照并调用 submit_plan 更新标题与摘要，完成前不要修改工作区。\n\
- 计划尚未开始执行时，外部编辑器更新计划文件后，需要时重新读取当前正文；标题或摘要不符时再次调用 submit_plan。"
    .to_string()
}

fn operating_system() -> &'static str {
    match std::env::consts::OS {
        "windows" => "Windows",
        "macos" => "macOS",
        "linux" => "Linux",
        other => other,
    }
}

fn shell_name() -> &'static str {
    crate::services::agent::shell::shell_display_name()
}

/// 会话级环境说明；同一会话内仅在日期变化时追加新版本。
pub fn build_environment_context() -> String {
    format!(
        "{ENVIRONMENT_CONTEXT_PREFIX}\n\
当前操作系统：{}\n\
shell：{}\n\
当前日期：{}\n\
</environment-context>",
        operating_system(),
        shell_name(),
        Local::now().format("%Y-%m-%d")
    )
}

/// 声明从这条消息起的工作区路径。旧说明不改写，当前路径以最后一条为准。
pub fn build_workspace_context(workspace_root: &Path) -> String {
    format!(
        "{WORKSPACE_CONTEXT_PREFIX}\n\
{WORKSPACE_PATH_LINE_PREFIX}{}\n\
</workspace-context>",
        workspace_root.display()
    )
}

fn mode_name(mode: RunMode) -> &'static str {
    match mode {
        RunMode::Ask => "询问",
        RunMode::Plan => "计划",
        RunMode::Execute => "执行",
    }
}

/// 当前模式值会随轮次变化，每轮在最新用户消息前刷新；固定权限规则仍在基础提示中。
pub fn build_current_mode(mode: RunMode) -> String {
    format!(
        "{CURRENT_MODE_PREFIX}\n当前运行模式：{}\n</current-mode>",
        mode_name(mode)
    )
}

/// 模式与权限说明；工具名单直接取本轮策略，避免提示与真实请求不一致。
pub fn build_mode_context(mode: RunMode, has_plan: bool, refresh_required: bool) -> String {
    let allowed = tool_names(RunState {
        mode,
        plan_active: has_plan,
        refresh_required,
    });
    let unavailable: Vec<_> = OPTIONAL_AGENT_TOOLS
        .into_iter()
        .filter(|name| !allowed.contains(name))
        .collect();
    let mut text = format!(
        "{MODE_CONTEXT_PREFIX}\n本轮可用工具：{}",
        allowed.join("、")
    );
    if !unavailable.is_empty() {
        text.push_str(&format!("\n本轮不可用工具：{}", unavailable.join("、")));
    }
    text.push_str("\n</mode-context>");
    text
}

fn plan_status_name(status: PlanStatus) -> &'static str {
    match status {
        PlanStatus::Pending => "待执行",
        PlanStatus::Running => "执行中",
        PlanStatus::Completed => "已完成",
        PlanStatus::Discarded => "已撤销",
    }
}

/// 计划元数据与刷新要求；只在内容实际变化时由调用方追加到历史尾部。
pub fn build_plan_context(record: &PlanRecord) -> String {
    let body_state = if record.status == PlanStatus::Running && record.execution_body.is_some() {
        "执行快照已冻结"
    } else if plan::validate_managed_plan_path(&record.plans_root, &record.body_path, false)
        .is_ok_and(|path| path.is_file())
    {
        "已存在"
    } else {
        "不存在"
    };
    let mut text = format!(
        "{PLAN_CONTEXT_PREFIX}\n\
计划 ID：{}\n\
计划文件：{}\n\
计划正文：{}\n\
计划标题：{}\n\
计划摘要：{}\n\
当前状态：{}",
        record.id,
        record.body_path.display(),
        body_state,
        record.title,
        record.summary,
        plan_status_name(record.status)
    );
    if record.status == PlanStatus::Running {
        text.push_str("\n执行规则：本轮只使用启动时快照，计划文件的外部修改不生效");
    }
    if record.refresh_required {
        text.push_str("\n执行快照相对上次提交：已变化");
    }
    text.push_str("\n</plan-context>");
    text
}

/// 外部修改计划的单次事件；处理规则在基础提示中。
pub fn build_plan_update_notice() -> String {
    format!("{PLAN_UPDATE_CONTEXT_PREFIX}\n计划文件在外部编辑器中已更新。\n</plan-update>")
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
    fn base_prompt_is_static_and_limits_tools_to_the_turn() {
        let prompt = build_system_prompt();
        assert!(prompt.contains("你是 Zero One 中的智能助手"));
        assert!(prompt.contains(
            "查找特定内容时，先用 grep 定位，再用 read_file 指定行范围读取附近内容；需要了解整个文件时，再读取整个文件。"
        ));
        assert!(prompt.contains("只能使用本轮 tools 中实际提供的工具"));
        assert!(prompt.contains(
            "操作不被允许时不调用任何工具做前置查看，直接说明当前模式的限制和应切换到的模式"
        ));
        assert!(prompt.contains("不复述界面已经展示的状态"));
        assert!(prompt.contains("运行模式规则"));
        assert!(prompt.contains("不能修改、删除、创建文件或执行计划"));
        assert!(prompt.contains("用户直接要求这些操作时，不调用任何工具"));
        assert!(prompt.contains("计划模式："));
        assert!(prompt.contains("工作区改动按计划任务处理"));
        assert!(prompt.contains("只有用户明确要求执行当前计划时"));
        assert!(prompt.contains("不读取或修改文件"));
        assert!(prompt.contains("只用一句话提示"));
        assert!(prompt.contains("均以历史中最新一条对应说明为准"));
        assert!(prompt.contains("执行模式：只表示允许使用写工具，不代表用户本轮要求改动或执行"));
        assert!(prompt.contains("询问、解释、评审、讨论时按需读取并回答"));
        assert!(prompt.contains("计划规则"));
        assert!(prompt.contains("结构和标题按任务内容自定，不套固定模板"));
        assert!(prompt.contains("待办固定放在正文最后的「## 待办」小节"));
        assert!(prompt.contains("执行计划时用 update_plan_step 更新待办状态"));
        assert!(prompt.contains("根因未确认时写怎么排查，不把推测写成结论"));
        assert!(prompt.contains("当前计划存在、待执行或执行中，都不构成执行指令"));
        assert!(prompt.contains("修改或提交计划也不等于执行计划"));
        assert!(prompt.contains("只调用 discard_plan"));
        assert!(prompt.contains("计划正文不存在"));
        assert!(prompt.contains("无法执行尚未开始的计划，需要重新生成"));
        assert!(prompt.contains("先调用 start_plan"));
        assert!(prompt.contains("不要调用 start_plan"));
        assert!(prompt.contains("计划已经开始执行后，用户再发消息按插话处理"));
        assert!(prompt.contains("完成前不要修改工作区"));
        assert!(prompt.contains("再次调用 submit_plan"));
        assert!(prompt.contains("计划开始执行时冻结正文快照"));
        assert!(prompt.contains("外部编辑器对计划文件的修改不生效"));
        assert!(!prompt.contains("当前操作系统"));
        assert!(!prompt.contains("当前日期"));
        assert!(!prompt.contains("当前运行模式"));
        assert!(!prompt.contains("计划 ID"));
        assert!(!prompt.contains("当前状态"));
    }

    #[test]
    fn environment_context_has_machine_and_date() {
        let context = build_environment_context();
        assert!(context.starts_with(ENVIRONMENT_CONTEXT_PREFIX));
        assert!(context.contains(operating_system()));
        assert!(context.contains(shell_name()));
        assert!(context.contains(&Local::now().format("%Y-%m-%d").to_string()));
        assert!(!context.contains("此前环境说明"));
    }

    #[test]
    fn mode_context_reflects_tool_policy_and_edit_restrictions() {
        let ask = build_mode_context(RunMode::Ask, true, false);
        assert!(ask.contains("本轮可用工具：read_file、list_dir、glob、grep、ask_question"));
        assert!(ask.contains(
            "本轮不可用工具：write_file、edit_file、run_shell、submit_plan、discard_plan、start_plan"
        ));

        let plan = build_mode_context(RunMode::Plan, true, false);
        assert!(plan.contains("submit_plan、discard_plan"));
        assert!(plan.contains("本轮不可用工具：run_shell、start_plan"));
        assert!(!plan.contains("先读取"));

        let plan_without_current = build_mode_context(RunMode::Plan, false, false);
        assert!(plan_without_current.contains(
            "本轮不可用工具：write_file、edit_file、run_shell、submit_plan、discard_plan、start_plan"
        ));

        let execute = build_mode_context(RunMode::Execute, false, false);
        assert!(execute.contains("本轮不可用工具：submit_plan、discard_plan、start_plan"));

        let with_plan = build_mode_context(RunMode::Execute, true, false);
        assert!(with_plan.contains("submit_plan、discard_plan、start_plan"));

        let refresh = build_mode_context(RunMode::Execute, true, true);
        assert!(refresh.contains("本轮不可用工具：write_file、edit_file"));
        assert!(!refresh.contains("完成前不要修改工作区"));
    }

    #[test]
    fn current_mode_only_refreshes_the_dynamic_mode_value() {
        let plan = build_current_mode(RunMode::Plan);
        assert!(plan.starts_with(CURRENT_MODE_PREFIX));
        assert!(plan.contains("当前运行模式：计划"));
        assert!(!plan.contains("只能维护"));
        assert!(!plan.contains("不能执行计划"));
    }

    #[test]
    fn plan_context_tracks_metadata_and_refresh_requirement() {
        let dir = tempfile::tempdir().unwrap();
        let plans_root = std::fs::canonicalize(dir.path()).unwrap();
        let path = plans_root.join("p1.md");
        std::fs::write(&path, "# 计划").unwrap();
        let mut record = PlanRecord::new("p1".into(), "s1".into(), "w1".into(), plans_root, path);
        record.title = "整理方案".into();
        record.summary = "先核对再修改".into();
        record.status = PlanStatus::Running;
        record.execution_body = Some("# 计划".as_bytes().to_vec());
        record.refresh_required = true;
        let context = build_plan_context(&record);
        assert!(context.starts_with(PLAN_CONTEXT_PREFIX));
        assert!(context.contains("计划 ID：p1"));
        assert!(context.contains("计划标题：整理方案"));
        assert!(context.contains("当前状态：执行中"));
        assert!(context.contains("计划正文：执行快照已冻结"));
        assert!(context.contains("执行快照相对上次提交：已变化"));
        assert!(context.contains("计划文件的外部修改不生效"));
    }

    #[test]
    fn plan_context_reports_whether_the_body_file_exists() {
        let dir = tempfile::tempdir().unwrap();
        let plans_root = std::fs::canonicalize(dir.path()).unwrap();
        let record = PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root.clone(),
            plans_root.join("p1.md"),
        );
        let missing = build_plan_context(&record);
        assert!(missing.contains("计划正文：不存在"));
        assert!(!missing.contains("不要先读取"));

        let path = plans_root.join("p1.md");
        std::fs::write(&path, "# 计划").unwrap();
        let mut existing = PlanRecord::new("p2".into(), "s1".into(), "w1".into(), plans_root, path);
        existing.title = "已有计划".into();
        assert!(build_plan_context(&existing).contains("计划正文：已存在"));
    }

    #[test]
    fn workspace_context_contains_current_path() {
        let context = build_workspace_context(Path::new("D:\\work\\zero-one"));
        assert!(context.starts_with(WORKSPACE_CONTEXT_PREFIX));
        assert_eq!(workspace_context_path(&context), Some("D:\\work\\zero-one"));
        assert!(!context.contains("此前说明"));
    }

    #[test]
    fn plan_update_notice_only_reports_the_external_change_event() {
        let notice = build_plan_update_notice();
        assert!(notice.starts_with(PLAN_UPDATE_CONTEXT_PREFIX));
        assert!(notice.contains("计划文件在外部编辑器中已更新"));
        assert!(!notice.contains("submit_plan"));
        assert!(!notice.contains("询问模式"));
    }
}
