//! 放行决策：运行模式与计划状态下哪些工具可用、单次调用能否开始、写目标是否允许。
//!
//! 「什么模式能做什么」只在 [`allows`] 里定义，请求里的工具名单、调用前置检查和工具内复核都从它推导。
//! 计划流程自身的状态闸门（撤销、锁定、先 start_plan、刷新）在 `plan.rs`，路径边界在 `tools/sandbox.rs`。

use serde_json::Value;

use super::tools::{resolve_for_write, FileTarget, ToolContext, ToolSet};
use crate::dto::agent::RunMode;

/// 单次工具调用的放行结论；M4 起加入需要用户审批的分支。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny(String),
}

/// 受运行模式与计划状态约束的能力。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    Read,
    WriteWorkspace,
    WritePlanFile,
    SubmitPlan,
    DiscardPlan,
    StartPlan,
    UpdatePlanStep,
}

/// 决定本轮放行范围的运行状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunState {
    pub mode: RunMode,
    /// 当前计划待执行或执行中；已完成、已撤销按没有计划处理
    pub plan_active: bool,
    /// 计划刷新阶段：须先读取执行快照并调用 submit_plan，期间不能写文件
    pub refresh_required: bool,
}

/// 能力矩阵。
pub fn allows(state: RunState, capability: Capability) -> bool {
    use Capability::*;
    let can_write = !state.refresh_required;
    match (state.mode, capability) {
        (_, Read) => true,
        (RunMode::Ask, _) => false,
        (RunMode::Plan, WriteWorkspace | StartPlan | UpdatePlanStep) => false,
        (RunMode::Plan, WritePlanFile) => state.plan_active && can_write,
        (RunMode::Plan, SubmitPlan | DiscardPlan) => state.plan_active,
        (RunMode::Execute, WriteWorkspace) => can_write,
        (RunMode::Execute, WritePlanFile) => state.plan_active && can_write,
        (RunMode::Execute, SubmitPlan | DiscardPlan | StartPlan) => state.plan_active,
        (RunMode::Execute, UpdatePlanStep) => state.plan_active && can_write,
    }
}

/// 只看运行模式本身的上限；计划是否存在、是否在刷新阶段由计划闸门给出更具体的提示。
pub fn mode_allows(mode: RunMode, capability: Capability) -> bool {
    allows(
        RunState {
            mode,
            plan_active: true,
            refresh_required: false,
        },
        capability,
    )
}

/// 受矩阵约束的工具及其能力；顺序也是请求中的固定顺序。写工具具备任一能力即可出现。
const TOOL_CAPABILITIES: [(&str, &[Capability]); 10] = [
    ("read_file", &[Capability::Read]),
    ("list_dir", &[Capability::Read]),
    ("glob", &[Capability::Read]),
    ("grep", &[Capability::Read]),
    (
        "edit_file",
        &[Capability::WriteWorkspace, Capability::WritePlanFile],
    ),
    (
        "write_file",
        &[Capability::WriteWorkspace, Capability::WritePlanFile],
    ),
    ("submit_plan", &[Capability::SubmitPlan]),
    ("discard_plan", &[Capability::DiscardPlan]),
    ("start_plan", &[Capability::StartPlan]),
    ("update_plan_step", &[Capability::UpdatePlanStep]),
];

pub fn tool_capabilities(name: &str) -> Option<&'static [Capability]> {
    TOOL_CAPABILITIES
        .iter()
        .find(|(tool, _)| *tool == name)
        .map(|(_, capabilities)| *capabilities)
}

/// 工具在当前状态下是否放行。未登记能力的工具不受模式约束，由调用方配置的工具集决定。
pub fn tool_allowed(state: RunState, name: &str) -> bool {
    match tool_capabilities(name) {
        Some(capabilities) => capabilities
            .iter()
            .any(|capability| allows(state, *capability)),
        None => true,
    }
}

/// 本轮请求中提供的工具名单。
pub fn tool_names(state: RunState) -> Vec<&'static str> {
    TOOL_CAPABILITIES
        .iter()
        .filter(|(_, capabilities)| {
            capabilities
                .iter()
                .any(|capability| allows(state, *capability))
        })
        .map(|(name, _)| *name)
        .collect()
}

/// 工具内复核运行模式；文案按能力区分，供模型判断应切换到哪个模式。
pub fn check_capability(mode: RunMode, capability: Capability) -> Result<(), String> {
    if mode_allows(mode, capability) {
        return Ok(());
    }
    let message = match capability {
        Capability::Read => "当前运行模式不能读取文件",
        Capability::WriteWorkspace | Capability::WritePlanFile => match mode {
            RunMode::Plan => "计划模式只能修改当前计划文件",
            RunMode::Ask => "询问模式不能修改文件",
            RunMode::Execute => "当前运行模式不能修改该文件",
        },
        Capability::SubmitPlan => "当前运行模式不能提交计划",
        Capability::DiscardPlan => "当前运行模式不能撤销计划",
        Capability::StartPlan => "当前运行模式不能开始执行计划",
        Capability::UpdatePlanStep => "当前运行模式不能更新执行节点",
    };
    Err(message.to_string())
}

/// 写工具识别出目标类型后，按运行模式判断这类目标能否写入。
pub fn check_write_kind(mode: RunMode, target: FileTarget) -> Result<(), String> {
    let capability = match target {
        FileTarget::Workspace => Capability::WriteWorkspace,
        FileTarget::Plan => Capability::WritePlanFile,
    };
    check_capability(mode, capability)
}

/// 调用开始前的放行判断。本轮未提供的工具、不能写工作区的模式里指向其他目标的写入，
/// 都在广播工具事件前拒绝，结果只交回模型；其余检查留在工具内部，失败时界面照常显示工具卡。
pub async fn check_call(
    ctx: &ToolContext,
    tool_set: &ToolSet,
    name: &str,
    arguments: &str,
) -> Decision {
    if tool_set.get(name).is_none() {
        return Decision::Deny(format!("本轮不提供工具 {name}，请只使用当前可用工具"));
    }
    match write_target_precheck(ctx, name, arguments).await {
        Some(message) => Decision::Deny(message),
        None => Decision::Allow,
    }
}

/// 计划模式仍用通用写工具维护计划文件，其他目标不应作为已尝试的调用展示。
async fn write_target_precheck(ctx: &ToolContext, name: &str, arguments: &str) -> Option<String> {
    if mode_allows(ctx.mode, Capability::WriteWorkspace)
        || !matches!(name, "write_file" | "edit_file")
    {
        return None;
    }
    let Ok(Value::Object(args)) = serde_json::from_str::<Value>(arguments) else {
        return None;
    };
    let path = args.get("path")?.as_str()?;
    match resolve_for_write(ctx, path).await {
        Ok((_, FileTarget::Plan)) => None,
        Ok((_, FileTarget::Workspace)) => check_write_kind(ctx.mode, FileTarget::Workspace).err(),
        Err(message) => Some(message),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(mode: RunMode, plan_active: bool, refresh_required: bool) -> RunState {
        RunState {
            mode,
            plan_active,
            refresh_required,
        }
    }

    #[test]
    fn tool_names_follow_mode_plan_and_refresh_restrictions() {
        assert_eq!(
            tool_names(state(RunMode::Ask, true, false)),
            vec!["read_file", "list_dir", "glob", "grep"]
        );
        assert_eq!(
            tool_names(state(RunMode::Plan, true, false)),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "edit_file",
                "write_file",
                "submit_plan",
                "discard_plan"
            ]
        );
        assert_eq!(
            tool_names(state(RunMode::Plan, false, false)),
            vec!["read_file", "list_dir", "glob", "grep"]
        );
        assert_eq!(
            tool_names(state(RunMode::Execute, false, false)),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "edit_file",
                "write_file"
            ]
        );
        assert_eq!(
            tool_names(state(RunMode::Execute, true, false)),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "edit_file",
                "write_file",
                "submit_plan",
                "discard_plan",
                "start_plan",
                "update_plan_step"
            ]
        );
        assert_eq!(
            tool_names(state(RunMode::Execute, true, true)),
            vec![
                "read_file",
                "list_dir",
                "glob",
                "grep",
                "submit_plan",
                "discard_plan",
                "start_plan"
            ]
        );
    }

    #[test]
    fn write_kind_follows_mode_only() {
        assert!(check_write_kind(RunMode::Execute, FileTarget::Workspace).is_ok());
        assert!(check_write_kind(RunMode::Execute, FileTarget::Plan).is_ok());
        assert!(check_write_kind(RunMode::Plan, FileTarget::Plan).is_ok());
        assert_eq!(
            check_write_kind(RunMode::Plan, FileTarget::Workspace),
            Err("计划模式只能修改当前计划文件".to_string())
        );
        assert_eq!(
            check_write_kind(RunMode::Ask, FileTarget::Workspace),
            Err("询问模式不能修改文件".to_string())
        );
        assert!(check_write_kind(RunMode::Ask, FileTarget::Plan).is_err());
    }

    #[test]
    fn unregistered_tools_are_left_to_the_configured_tool_set() {
        assert!(tool_allowed(
            state(RunMode::Ask, false, false),
            "custom_tool"
        ));
        assert!(!tool_allowed(
            state(RunMode::Ask, true, false),
            "discard_plan"
        ));
    }

    /// 刷新阶段只出现在执行中的计划上，没有计划时不存在这种组合。
    fn reachable_states() -> Vec<RunState> {
        let mut states = Vec::new();
        for mode in [RunMode::Ask, RunMode::Plan, RunMode::Execute] {
            states.push(state(mode, false, false));
            states.push(state(mode, true, false));
            states.push(state(mode, true, true));
        }
        states
    }

    struct Fixture {
        _workspace: tempfile::TempDir,
        _plans: tempfile::TempDir,
        ctx: ToolContext,
        plan_path: std::path::PathBuf,
    }

    /// 按放行状态搭出真实的工具上下文：有计划时待执行，刷新阶段时执行中且快照已变化。
    fn fixture(state: RunState) -> Fixture {
        use crate::dto::agent::PlanStatus;
        use crate::services::agent::plan::PlanRecord;
        use crate::services::agent::tools::{PlanContext, PlanTurnState, ReadState};
        use std::sync::Arc;

        let workspace = tempfile::tempdir().unwrap();
        let workspace_root = std::fs::canonicalize(workspace.path()).unwrap();
        let seen = workspace_root.join("seen.txt");
        std::fs::write(&seen, "seen\n").unwrap();
        let read_state = Arc::new(ReadState::new());
        read_state.record(&seen, b"seen\n");

        let plans = tempfile::tempdir().unwrap();
        let plans_root = std::fs::canonicalize(plans.path()).unwrap();
        let plan_path = plans_root.join("plan.md");
        let body = "## 执行节点\n- [ ] step\n".as_bytes().to_vec();
        std::fs::write(&plan_path, &body).unwrap();
        let current_plan = state.plan_active.then(|| {
            let mut record = PlanRecord::new(
                "p1".into(),
                "s1".into(),
                "w1".into(),
                plans_root.clone(),
                plan_path.clone(),
            );
            if state.refresh_required {
                record.status = PlanStatus::Running;
                record.submitted_body = Some(b"old\n".to_vec());
                record.execution_body = Some(body.clone());
                record.refresh_required = true;
            } else {
                record.submitted_body = Some(body.clone());
            }
            record.observed_body = record.submitted_body.clone();
            PlanContext {
                path: plan_path.clone(),
                record: Arc::new(tokio::sync::Mutex::new(record)),
            }
        });
        Fixture {
            _workspace: workspace,
            _plans: plans,
            ctx: ToolContext {
                workspace_root,
                extra_read_roots: Vec::new(),
                cancel: tokio_util::sync::CancellationToken::new(),
                mode: state.mode,
                current_plan,
                read_state,
                plan_turn: Arc::new(PlanTurnState::default()),
                events: None,
            },
            plan_path,
        }
    }

    /// 直接调用隐藏工具时尝试的参数；写工具对工作区和计划文件两类目标都要试。
    fn direct_calls(name: &str, plan_path: &std::path::Path) -> Vec<String> {
        let plan = plan_path.to_string_lossy();
        let calls = match name {
            "write_file" => vec![
                serde_json::json!({ "path": "new.txt", "content": "x" }),
                serde_json::json!({ "path": plan, "content": "x" }),
            ],
            "edit_file" => vec![
                serde_json::json!({ "path": "seen.txt", "old_text": "seen", "new_text": "x" }),
                serde_json::json!({ "path": plan, "old_text": "step", "new_text": "x" }),
            ],
            "submit_plan" => vec![serde_json::json!({ "title": "t", "summary": "s" })],
            "update_plan_step" => vec![serde_json::json!({ "step": 1, "status": "done" })],
            _ => vec![serde_json::json!({})],
        };
        calls.into_iter().map(|call| call.to_string()).collect()
    }

    #[test]
    fn every_registered_tool_is_in_the_capability_matrix() {
        let registered: Vec<_> = crate::services::agent::tools::ToolRegistry::agent()
            .all()
            .definitions()
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        let managed: Vec<_> = TOOL_CAPABILITIES
            .iter()
            .map(|(name, _)| name.to_string())
            .collect();
        assert_eq!(registered, managed);
    }

    #[tokio::test]
    async fn tool_list_in_tool_checks_and_mode_context_agree() {
        let registry = crate::services::agent::tools::ToolRegistry::agent().all();
        for state in reachable_states() {
            let names = tool_names(state);

            for name in &names {
                let capabilities = tool_capabilities(name).unwrap();
                assert!(
                    capabilities
                        .iter()
                        .any(|capability| check_capability(state.mode, *capability).is_ok()),
                    "{state:?} 名单内的 {name} 被模式复核拒绝"
                );
            }

            for (name, _) in TOOL_CAPABILITIES
                .iter()
                .filter(|(name, _)| !names.contains(name))
            {
                let fixture = fixture(state);
                for arguments in direct_calls(name, &fixture.plan_path) {
                    let output = registry.execute(&fixture.ctx, name, &arguments).await;
                    assert!(
                        output.is_error,
                        "{state:?} 名单外的 {name} 被直接调用时放行：{arguments}"
                    );
                }
            }

            let context = crate::services::agent::context::build_mode_context(
                state.mode,
                state.plan_active,
                state.refresh_required,
            );
            assert!(
                context.contains(&format!("本轮可用工具：{}\n", names.join("、"))),
                "{state:?} 模式说明与工具名单不一致：{context}"
            );
        }
    }
}
