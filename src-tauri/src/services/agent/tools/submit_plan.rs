//! submit_plan：更新计划卡元数据，并在执行前刷新阶段解除工作区写入门。

use async_trait::async_trait;
use serde_json::{json, Value};

use super::{required_string, Access, Tool, ToolContext, ToolOutput};
use crate::dto::agent::{PlanStatus, RunMode};
use crate::services::agent::permission::{self, Capability};
use crate::services::agent::plan;

pub struct SubmitPlan;

#[async_trait]
impl Tool for SubmitPlan {
    fn name(&self) -> &'static str {
        "submit_plan"
    }

    fn description(&self) -> &'static str {
        "提交当前计划的标题与摘要，供用户界面展示；提交计划不代表开始执行。HARNESS 不从 Markdown 自动抽取标题或摘要。计划开始执行时若正文相对上次提交已变化，必须先读取执行快照并调用此工具刷新标题与摘要，之后才能修改工作区。"
    }

    fn parameters(&self) -> Value {
        json!({
            "type": "object",
            "properties": {
                "title": { "type": "string", "description": "计划标题" },
                "summary": { "type": "string", "description": "简明摘要" }
            },
            "required": ["title", "summary"]
        })
    }

    fn access(&self) -> Access {
        Access::Plan
    }

    async fn run(&self, ctx: &ToolContext, args: Value) -> ToolOutput {
        let title = match required_string(&args, "title") {
            Ok(value) => value.trim().to_string(),
            Err(output) => return output,
        };
        let summary = match required_string(&args, "summary") {
            Ok(value) => value.trim().to_string(),
            Err(output) => return output,
        };
        let Some(plan_ctx) = &ctx.current_plan else {
            return ToolOutput::error("当前任务没有计划，不能调用 submit_plan");
        };
        let mut record = plan_ctx.record.lock().await;
        if let Err(message) = permission::check_capability(ctx.mode, Capability::SubmitPlan) {
            return ToolOutput::error(message);
        }
        if ctx.mode == RunMode::Execute && record.status == PlanStatus::Completed {
            return ToolOutput::error("计划已完成，不能再次提交");
        }
        if record.status == PlanStatus::Discarded {
            return ToolOutput::error("当前计划已撤销，不能再次提交");
        }
        if ctx.mode == RunMode::Execute
            && record.status == PlanStatus::Running
            && !record.refresh_required
        {
            return ToolOutput::error("计划已开始执行，标题、摘要和正文均已锁定");
        }
        if plan::validate_managed_plan_path(&record.plans_root, &record.body_path, false).is_err()
            && record.execution_body.is_none()
        {
            return ToolOutput::error("当前计划正文尚未创建；请使用 write_file 创建计划正文");
        }
        let current = match plan::read_plan_body(&record) {
            Ok(body) => body,
            Err(message) => return ToolOutput::error(message),
        };
        if current.iter().all(u8::is_ascii_whitespace) {
            return ToolOutput::error("计划正文为空；请先用 write_file 写入计划正文");
        }
        if let Err(message) = plan::validate_steps(&current) {
            return ToolOutput::error(message);
        }
        if record.refresh_required
            && record.refresh_read_body.as_deref() != Some(current.as_slice())
        {
            return ToolOutput::error(
                "计划正文相对上次提交已变化；请先读取当前正文，再调用 submit_plan",
            );
        }
        record.title = title;
        record.summary = summary;
        record.submitted_body = Some(current.clone());
        record.observed_body = Some(current);
        record.refresh_required = false;
        record.refresh_read_body = None;
        let output = if ctx.mode == RunMode::Execute && record.status == PlanStatus::Pending {
            "计划标题、摘要和正文提交状态已更新；当前计划仍为待执行，仅修改计划时不要修改工作区"
        } else {
            "计划标题、摘要和正文提交状态已更新"
        };
        let dto = record.dto();
        drop(record);
        if let Some(events) = &ctx.events {
            events.plan_updated(dto);
        }
        ToolOutput::ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::agent::plan::{self, PlanRecord};
    use crate::services::agent::tools::{PlanContext, ReadState};
    use std::sync::Arc;
    use tokio_util::sync::CancellationToken;

    #[tokio::test]
    async fn rejects_submitting_a_blank_plan_body() {
        let dir = tempfile::tempdir().unwrap();
        let plans_root = std::fs::canonicalize(dir.path()).unwrap();
        let path = plans_root.join("plan.md");
        std::fs::write(&path, b"  \n").unwrap();
        let record = PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root,
            path.clone(),
        );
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
            mode: RunMode::Plan,
            current_plan: Some(PlanContext {
                path,
                record: Arc::new(tokio::sync::Mutex::new(record)),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        };

        let output = SubmitPlan
            .run(&ctx, json!({ "title": "空计划", "summary": "没有正文" }))
            .await;
        assert!(output.is_error);
        assert!(output.output.contains("计划正文为空"));
    }

    #[tokio::test]
    async fn rejects_a_body_without_trailing_steps_section() {
        let dir = tempfile::tempdir().unwrap();
        let plans_root = std::fs::canonicalize(dir.path()).unwrap();
        let path = plans_root.join("plan.md");
        std::fs::write(&path, "## 待办\n- [ ] 步骤\n\n## 暂缓\n\n无\n").unwrap();
        let record = PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root,
            path.clone(),
        );
        let shared = Arc::new(tokio::sync::Mutex::new(record));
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
            mode: RunMode::Plan,
            current_plan: Some(PlanContext {
                path,
                record: shared.clone(),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        };

        let output = SubmitPlan
            .run(&ctx, json!({ "title": "计划", "summary": "摘要" }))
            .await;
        assert!(output.is_error);
        assert!(output.output.contains("最后一个小节"), "{}", output.output);
        assert!(shared.lock().await.submitted_body.is_none());
    }

    #[tokio::test]
    async fn execution_refresh_updates_observed_body_before_reverting_to_pending() {
        let body = "## 待办\n- [ ] new plan\n".as_bytes();
        let dir = tempfile::tempdir().unwrap();
        let plans_root = std::fs::canonicalize(dir.path()).unwrap();
        let path = plans_root.join("plan.md");
        std::fs::write(&path, body).unwrap();
        let mut record = PlanRecord::new(
            "p1".into(),
            "s1".into(),
            "w1".into(),
            plans_root,
            path.clone(),
        );
        record.title = "旧标题".into();
        record.summary = "旧摘要".into();
        record.status = PlanStatus::Running;
        record.submitted_body = Some(b"old plan\n".to_vec());
        record.observed_body = record.submitted_body.clone();
        record.execution_body = Some(body.to_vec());
        record.refresh_required = true;
        record.refresh_read_body = Some(body.to_vec());
        let shared = Arc::new(tokio::sync::Mutex::new(record));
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
            mode: RunMode::Execute,
            current_plan: Some(PlanContext {
                path: path.clone(),
                record: shared.clone(),
            }),
            read_state: Arc::new(ReadState::new()),
            plan_turn: Arc::new(crate::services::agent::tools::PlanTurnState::default()),
            events: None,
        };

        let output = SubmitPlan
            .run(&ctx, json!({ "title": "新标题", "summary": "新摘要" }))
            .await;
        assert!(!output.is_error, "{}", output.output);
        {
            let mut record = shared.lock().await;
            assert_eq!(record.observed_body.as_deref(), Some(body));
            record.status = PlanStatus::Pending;
            record.clear_execution_state();
        }

        assert!(!plan::take_external_update(&shared).await);
        std::fs::write(&path, b"old plan\n").unwrap();
        assert!(plan::take_external_update(&shared).await);
    }
}
