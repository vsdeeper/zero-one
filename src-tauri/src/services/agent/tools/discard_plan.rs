//! discard_plan：按用户意图撤销当前计划，并通知界面移除计划卡与计划标签。
use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Access, Tool, ToolContext, ToolOutput};
use crate::dto::agent::PlanStatus;
use crate::services::agent::permission::{self, Capability};

pub struct DiscardPlan;

#[async_trait]
impl Tool for DiscardPlan {
    fn name(&self) -> &'static str {
        "discard_plan"
    }

    fn description(&self) -> &'static str {
        "撤销当前计划。仅在用户明确要求撤销或放弃当前计划时调用；撤销后计划不再执行，不修改工作区或计划正文。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {}
        })
    }

    fn access(&self) -> Access {
        Access::Plan
    }

    async fn run(&self, ctx: &ToolContext, _args: Value) -> ToolOutput {
        let Some(plan_ctx) = &ctx.current_plan else {
            return ToolOutput::error("当前任务没有计划，不能撤销计划");
        };
        if let Err(message) = permission::check_capability(ctx.mode, Capability::DiscardPlan) {
            return ToolOutput::error(message);
        }
        let mut record = plan_ctx.record.lock().await;
        if record.status == PlanStatus::Discarded {
            return ToolOutput::error("当前计划已经撤销");
        }
        if record.status == PlanStatus::Completed {
            return ToolOutput::error("当前计划已经完成，不能撤销");
        }
        record.status = PlanStatus::Discarded;
        record.clear_execution_state();
        let dto = record.dto();
        drop(record);
        if let Some(events) = &ctx.events {
            events.plan_updated(dto);
        }
        ToolOutput::ok("当前计划已撤销")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::agent::AgentEventDto;
    use crate::services::agent::plan::PlanRecord;
    use crate::services::agent::tools::{PlanContext, ReadState};
    use std::sync::{Arc, Mutex};
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn marks_the_current_plan_as_discarded_and_emits_the_update() {
        let dir = tempfile::tempdir().unwrap();
        let plans_root = dir.path().to_path_buf();
        let path = plans_root.join("plan.md");
        std::fs::write(&path, "# 计划\n").unwrap();
        let plan = Arc::new(tokio::sync::Mutex::new(PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root,
            path.clone(),
        )));
        let events = Arc::new(Mutex::new(Vec::new()));
        let emitted = events.clone();
        let ctx = ToolContext {
            call_id: String::new(),
            workspace_id: String::new(),
            paths: std::sync::Arc::new(crate::services::agent::paths::AgentPaths::isolated()),
            outside: std::sync::Arc::new(crate::services::agent::outside::OutsideAccess::new()),
            interaction: std::sync::Arc::new(
                crate::services::agent::interaction::InteractionBroker::new(),
            ),
            steer: None,
            workspace_root: dir.path().to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: crate::dto::agent::RunMode::Plan,
            current_plan: Some(PlanContext {
                path,
                record: plan.clone(),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: Some(crate::services::agent::events::EventSink::main(
                "s1",
                Arc::new(move |event| emitted.lock().unwrap().push(event)),
            )),
        };

        let output = DiscardPlan.run(&ctx, json!({})).await;

        assert!(!output.is_error);
        assert_eq!(plan.lock().await.status, PlanStatus::Discarded);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. }
                if plan.id == "p1" && plan.status == PlanStatus::Discarded
        )));
    }
}
