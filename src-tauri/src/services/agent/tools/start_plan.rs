//! start_plan：冻结当前计划正文并进入执行中，随后才能按计划改工作区。

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{Access, Tool, ToolContext, ToolOutput};
use crate::dto::agent::RunMode;
use crate::services::agent::plan;

pub struct StartPlan;

#[async_trait]
impl Tool for StartPlan {
    fn name(&self) -> &'static str {
        "start_plan"
    }

    fn description(&self) -> &'static str {
        "开始执行当前计划。仅在用户点了计划卡「执行」，或当前消息明确要求按当前计划执行时调用。调用后冻结计划正文快照；若快照相对上次提交已变化，须先读取快照并调用 submit_plan。只修改工作区文件、并未要求按计划执行时不要调用。"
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
        if ctx.mode != RunMode::Execute {
            return ToolOutput::error("当前运行模式不能开始执行计划");
        }
        let Some(plan_ctx) = &ctx.current_plan else {
            return ToolOutput::error("当前任务没有计划，不能调用 start_plan");
        };
        let mut record = plan_ctx.record.lock().await;
        if let Err(message) = plan::begin_execution(&mut record) {
            return ToolOutput::error(message);
        }
        ctx.plan_turn.mark_attempted();
        let refresh_required = record.refresh_required;
        let dto = record.dto();
        drop(record);
        if let Some(events) = &ctx.events {
            events.plan_updated(dto);
        }

        let mut output = String::from("计划已开始执行，执行快照已冻结。");
        if refresh_required {
            output.push_str(
                "计划正文相对上次提交已变化；请先读取执行快照并调用 submit_plan 更新标题与摘要，完成前不要修改工作区。",
            );
        }
        if let Some(notice) = changed_files_notice(ctx) {
            output.push('\n');
            output.push_str(&notice);
        }
        ToolOutput::ok(output)
    }
}

/// 开始执行时把计划期间已变化的工作区文件交回模型，同一轮只通知一次。
fn changed_files_notice(ctx: &ToolContext) -> Option<String> {
    if ctx.plan_turn.changes_notified() {
        return None;
    }
    let changed = ctx.read_state.changed_files(&ctx.workspace_root);
    ctx.plan_turn.mark_changes_notified();
    if changed.is_empty() {
        None
    } else {
        Some(format!(
            "{}\n请先重新读取这些文件后再继续",
            super::changed_files_notice(&changed, &ctx.workspace_root)
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::agent::{AgentEventDto, PlanStatus};
    use crate::services::agent::plan::PlanRecord;
    use crate::services::agent::tools::{PlanContext, PlanTurnState, ReadState};
    use std::sync::{Arc, Mutex};
    use tokio_util::sync::CancellationToken;

    fn pending_plan(dir: &std::path::Path, body: &[u8]) -> (PlanContext, Arc<PlanTurnState>) {
        let plans_root = std::fs::canonicalize(dir).unwrap();
        let path = plans_root.join("plan.md");
        std::fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root,
            path.clone(),
        );
        record.submitted_body = Some(body.to_vec());
        record.observed_body = Some(body.to_vec());
        (
            PlanContext {
                path,
                record: Arc::new(tokio::sync::Mutex::new(record)),
            },
            Arc::new(PlanTurnState::default()),
        )
    }

    fn execute_ctx(
        dir: &std::path::Path,
        plan: PlanContext,
        turn: Arc<PlanTurnState>,
        events: Option<crate::services::agent::events::EventSink>,
    ) -> ToolContext {
        ToolContext {
            workspace_root: dir.to_path_buf(),
            extra_read_roots: Vec::new(),
            cancel: CancellationToken::new(),
            mode: RunMode::Execute,
            current_plan: Some(plan),
            read_state: Arc::new(ReadState::new()),
            plan_turn: turn,
            events,
        }
    }

    #[tokio::test]
    async fn freezes_the_snapshot_and_marks_the_plan_running() {
        let dir = tempfile::tempdir().unwrap();
        let (plan, turn) = pending_plan(dir.path(), b"1. edit\n");
        let events = Arc::new(Mutex::new(Vec::new()));
        let emitted = events.clone();
        let ctx = execute_ctx(
            dir.path(),
            plan.clone(),
            turn.clone(),
            Some(crate::services::agent::events::EventSink::main(
                "s1",
                Arc::new(move |event| emitted.lock().unwrap().push(event)),
            )),
        );

        let output = StartPlan.run(&ctx, json!({})).await;

        assert!(!output.is_error, "{}", output.output);
        assert!(output.output.contains("执行快照已冻结"));
        assert_eq!(plan.record.lock().await.status, PlanStatus::Running);
        assert!(turn.attempted());
        assert!(!turn.executed());
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. }
                if plan.id == "p1" && plan.status == PlanStatus::Running
        )));
    }

    #[tokio::test]
    async fn missing_body_cannot_start_execution() {
        let dir = tempfile::tempdir().unwrap();
        let (plan, turn) = pending_plan(dir.path(), b"1. edit\n");
        std::fs::remove_file(&plan.path).unwrap();
        let ctx = execute_ctx(dir.path(), plan.clone(), turn, None);

        let output = StartPlan.run(&ctx, json!({})).await;

        assert!(output.is_error, "{}", output.output);
        assert!(output.output.contains("计划正文"), "{}", output.output);
        assert_eq!(plan.record.lock().await.status, PlanStatus::Pending);
    }
}
