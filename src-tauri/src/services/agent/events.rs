//! 把 runner 内部事件补上会话与 agent 标识后交给 Channel。

use std::sync::Arc;

use crate::dto::agent::AgentEventDto;
use crate::services::agent::config::MAIN_AGENT_ID;

/// 事件出口：内部始终带 agent_id，主 agent 的 parent 为空
#[derive(Clone)]
pub struct EventSink {
    session_id: String,
    agent_id: String,
    parent_agent_id: Option<String>,
    emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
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
            emit,
        }
    }

    pub fn text_delta(&self, text: String) {
        (self.emit)(AgentEventDto::TextDelta {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            text,
        });
    }

    pub fn reasoning_delta(&self, text: String) {
        (self.emit)(AgentEventDto::ReasoningDelta {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            text,
        });
    }

    pub fn usage(&self, input_tokens: u64, output_tokens: u64) {
        (self.emit)(AgentEventDto::Usage {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            input_tokens,
            output_tokens,
        });
    }

    pub fn turn_finished(&self, cancelled: bool) {
        (self.emit)(AgentEventDto::TurnFinished {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            cancelled,
        });
    }

    pub fn error(&self, message: String) {
        (self.emit)(AgentEventDto::Error {
            session_id: self.session_id.clone(),
            agent_id: self.agent_id.clone(),
            parent_agent_id: self.parent_agent_id.clone(),
            message,
        });
    }
}
