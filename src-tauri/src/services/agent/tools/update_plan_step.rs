//! update_plan_step：执行中更新计划正文「待办」小节里单个待办的状态。

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{required_string, Access, Tool, ToolContext, ToolOutput};
use crate::services::agent::permission::{self, Capability};
use crate::services::agent::plan;
use crate::services::agent::plan_steps::StepStatus;

pub struct UpdatePlanStep;

#[async_trait]
impl Tool for UpdatePlanStep {
    fn name(&self) -> &'static str {
        "update_plan_step"
    }

    fn description(&self) -> &'static str {
        "更新当前计划「待办」小节中第 step 个待办（从 1 开始，按出现顺序编号）的状态。仅在计划执行中可用：开始一个待办前标 in_progress，做完标 done，决定不做时标 skipped 并在回复中说明原因。不要用 edit_file 修改计划正文。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "step": { "type": "integer", "minimum": 1, "description": "待办序号，从 1 开始" },
                "status": {
                    "type": "string",
                    "enum": ["pending", "in_progress", "done", "skipped"],
                    "description": "待办的新状态"
                }
            },
            "required": ["step", "status"]
        })
    }

    fn access(&self) -> Access {
        Access::Plan
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        if let Err(message) = permission::check_capability(ctx.mode, Capability::UpdatePlanStep) {
            return ToolOutput::error(message);
        }
        let Some(plan_ctx) = &ctx.current_plan else {
            return ToolOutput::error("当前任务没有计划，不能更新待办");
        };
        let step = match args.get("step").and_then(Value::as_u64) {
            Some(value) if value >= 1 => value as usize,
            _ => return ToolOutput::error("step 必须是从 1 开始的整数"),
        };
        let status_name = match required_string(&args, "status") {
            Ok(value) => value,
            Err(output) => return output,
        };
        let Some(status) = StepStatus::from_name(status_name.trim()) else {
            return ToolOutput::error("status 只能是 pending、in_progress、done 或 skipped");
        };

        let mut record = plan_ctx.record.lock().await;
        if record.refresh_required {
            return ToolOutput::error(
                "计划正文相对上次提交已变化；请先读取执行快照并调用 submit_plan",
            );
        }
        let update = match plan::update_step(&mut record, step, status) {
            Ok(update) => update,
            Err(message) => return ToolOutput::error(message),
        };
        ctx.plan_turn.mark_attempted();
        let dto = record.dto();
        drop(record);
        if let Some(events) = &ctx.events {
            events.plan_updated(dto);
        }

        let mut output = format!(
            "待办 {step}「{}」已标为 {}，进度 {} / {}",
            update.text,
            status_name.trim(),
            update.done,
            update.total
        );
        if let Some(note) = update.disk_note {
            output.push('\n');
            output.push_str(&note);
        }
        ToolOutput::ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::agent::{AgentEventDto, PlanStatus, RunMode};
    use crate::services::agent::plan::PlanRecord;
    use crate::services::agent::tools::{PlanContext, PlanTurnState, ReadState};
    use std::sync::{Arc, Mutex};
    use tokio_util::sync::CancellationToken;

    const BODY: &str = "# 目标\n\n## 待办\n\n- [ ] 改代码\n- [ ] 补测试\n";

    fn ctx_with_plan(
        dir: &std::path::Path,
        running: bool,
        events: Option<crate::services::agent::events::EventSink>,
    ) -> (ToolContext, PlanContext) {
        let plans_root = std::fs::canonicalize(dir).unwrap();
        let path = plans_root.join("plan.md");
        std::fs::write(&path, BODY).unwrap();
        let mut record = PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root,
            path.clone(),
        );
        record.submitted_body = Some(BODY.as_bytes().to_vec());
        record.observed_body = record.submitted_body.clone();
        if running {
            plan::begin_execution(&mut record).unwrap();
        }
        let plan = PlanContext {
            path,
            record: Arc::new(tokio::sync::Mutex::new(record)),
        };
        let ctx = ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
            workspace_root: dir.to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: RunMode::Execute,
            current_plan: Some(PlanContext {
                path: plan.path.clone(),
                record: plan.record.clone(),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(PlanTurnState::default()),
            events,
        };
        (ctx, plan)
    }

    #[tokio::test]
    async fn updates_the_step_and_emits_progress() {
        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let emitted = events.clone();
        let sink = crate::services::agent::events::EventSink::main(
            "s1",
            Arc::new(move |event| emitted.lock().unwrap().push(event)),
        );
        let (ctx, plan) = ctx_with_plan(dir.path(), true, Some(sink));

        let output = UpdatePlanStep
            .run(&ctx, json!({ "step": 2, "status": "done" }))
            .await;

        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("进度 1 / 2"), "{}", output.output);
        assert!(ctx.plan_turn.attempted());
        assert!(std::fs::read_to_string(&plan.path)
            .unwrap()
            .contains("- [x] 补测试"));
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. }
                if plan.status == PlanStatus::Running
                    && plan.progress.as_ref().is_some_and(|p| p.done == 1 && p.total == 2)
        )));
    }

    #[tokio::test]
    async fn rejects_invalid_arguments_and_pending_plans() {
        let dir = tempfile::tempdir().unwrap();
        let (ctx, plan) = ctx_with_plan(dir.path(), false, None);

        let pending = UpdatePlanStep
            .run(&ctx, json!({ "step": 1, "status": "done" }))
            .await;
        assert!(pending.is_error);
        assert!(pending.output.contains("start_plan"), "{}", pending.output);

        plan::begin_execution(&mut *plan.record.lock().await).unwrap();
        for args in [
            json!({ "step": 0, "status": "done" }),
            json!({ "step": 1, "status": "finished" }),
            json!({ "step": 3, "status": "done" }),
        ] {
            let output = UpdatePlanStep.run(&ctx, args.clone()).await;
            assert!(output.is_error, "{args}");
        }
        assert_eq!(std::fs::read_to_string(&plan.path).unwrap(), BODY);
    }

    #[tokio::test]
    async fn plan_mode_cannot_update_steps() {
        let dir = tempfile::tempdir().unwrap();
        let (mut ctx, _plan) = ctx_with_plan(dir.path(), true, None);
        ctx.mode = RunMode::Plan;

        let output = UpdatePlanStep
            .run(&ctx, json!({ "step": 1, "status": "done" }))
            .await;
        assert!(output.is_error);
    }
}
