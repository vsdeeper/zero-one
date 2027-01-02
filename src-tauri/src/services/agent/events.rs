//! 把 runner 内部事件补上会话、轮次与 agent 标识后交给会话事件流。

use std::sync::Arc;

use crate::dto::agent::{
    AgentEventDto, AgentUsageDto, ApprovalDto, ApprovalStatusDto, PlanDto, QuestionDto,
    ToolResultMetaDto,
};
use crate::services::agent::config::MAIN_AGENT_ID;

/// 事件出口：内部始终带 agent_id，主 agent 的 parent 为空。
/// 轮次事件带 turn_id；工具单测可不设轮次，此时为 0。
#[derive(Clone)]
pub struct EventSink {
    session_id: String,
    agent_id: String,
    parent_agent_id: Option<String>,
    turn_id: u32,
    emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
}

impl std::fmt::Debug for EventSink {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("EventSink")
            .field("session_id", &self.session_id)
            .field("agent_id", &self.agent_id)
            .field("turn_id", &self.turn_id)
            .finish()
    }
}

impl EventSink {
    pub fn main(
        session_id: impl Into<String>,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) -> Self {
        Self {
            session_id: session_id.into(),
            agent_id: MAIN_AGENT_ID.to_string(),
            parent_agent_id: None,
            turn_id: 0,
            emit,
        }
    }

    pub fn with_turn(mut self, turn_id: u32) -> Self {
        self.turn_id = turn_id;
        self
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn agent_id(&self) -> &str {
        &self.agent_id
    }

    pub fn text_delta(&self, text: String) {
        (self.emit)(AgentEventDto::TextDelta {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            text,
        });
    }

    pub fn reasoning_delta(&self, text: String) {
        (self.emit)(AgentEventDto::ReasoningDelta {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            text,
        });
    }

    pub fn usage(&self, usage: AgentUsageDto) {
        tracing::info!(
            session_id = %self.session_id,
            agent_id = %self.agent_id,
            input_tokens = usage.input_tokens,
            output_tokens = usage.totals.output_tokens,
            cache_hit_tokens = ?usage.totals.cache_hit_tokens,
            cache_miss_tokens = ?usage.totals.cache_miss_tokens,
            "模型用量"
        );
        (self.emit)(AgentEventDto::Usage {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            usage,
        });
    }

    pub fn turn_finished(&self, cancelled: bool) {
        (self.emit)(AgentEventDto::TurnFinished {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            cancelled,
        });
    }

    pub fn turn_started(&self, turn_id: u32, steer_id: Option<String>) {
        (self.emit)(AgentEventDto::TurnStarted {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id,
            steer_id,
        });
    }

    pub fn tool_started(
        &self,
        call_id: String,
        name: String,
        arguments: String,
        workspace_root: String,
    ) {
        (self.emit)(AgentEventDto::ToolStarted {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            call_id,
            name,
            arguments,
            workspace_root,
        });
    }

    pub fn tool_finished(
        &self,
        call_id: String,
        output: String,
        is_error: bool,
        meta: Option<ToolResultMetaDto>,
    ) {
        (self.emit)(AgentEventDto::ToolFinished {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            call_id,
            output,
            is_error,
            meta,
        });
    }

    pub fn tool_output_delta(&self, call_id: String, delta: String) {
        (self.emit)(AgentEventDto::ToolOutputDelta {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            call_id,
            delta,
        });
    }

    pub fn approval_required(&self, call_id: String, approval: ApprovalDto) {
        (self.emit)(AgentEventDto::ApprovalRequired {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            call_id,
            approval,
        });
    }

    pub fn approval_resolved(&self, call_id: String, status: ApprovalStatusDto) {
        (self.emit)(AgentEventDto::ApprovalResolved {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            call_id,
            status,
        });
    }

    pub fn question_required(&self, call_id: String, questions: Vec<QuestionDto>) {
        (self.emit)(AgentEventDto::QuestionRequired {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            call_id,
            questions,
        });
    }

    pub fn steer_queued(
        &self,
        steer_id: String,
        text: String,
        waiting_approval: bool,
        ends_question: bool,
    ) {
        (self.emit)(AgentEventDto::SteerQueued {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            steer_id,
            text,
            waiting_approval,
            ends_question,
        });
    }

    pub fn steer_injected(&self, steer_ids: Vec<String>) {
        (self.emit)(AgentEventDto::SteerInjected {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            steer_ids,
        });
    }

    pub fn steer_discarded(&self, steer_ids: Vec<String>) {
        if steer_ids.is_empty() {
            return;
        }
        (self.emit)(AgentEventDto::SteerDiscarded {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            steer_ids,
        });
    }

    pub fn limit_reached(&self) {
        (self.emit)(AgentEventDto::LimitReached {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
        });
    }

    pub fn error(&self, message: String) {
        (self.emit)(AgentEventDto::Error {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            turn_id: self.turn_id,
            message,
        });
    }

    pub fn plan_updated(&self, plan: PlanDto) {
        (self.emit)(AgentEventDto::PlanUpdated {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            seq: 0,
            plan,
        });
    }
}
