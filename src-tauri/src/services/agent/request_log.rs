//! 模型请求的应用日志：一次请求从开始到失败或中断的关键节点，用于排查「没有继续输出」。
//! 只记标识、耗时与错误，不记对话内容；正常完成由用量日志体现。

use std::time::Instant;

use super::events::EventSink;

/// 上游错误可能带整段响应体，日志只留开头
const MAX_ERROR_CHARS: usize = 500;

pub(super) struct ModelRequestLog {
    session_id: String,
    agent_id: String,
    /// 本次循环内的第几次模型请求
    turn: u32,
    started_at: Instant,
    has_output: bool,
}

impl ModelRequestLog {
    /// 记录请求开始，并从此刻计时
    pub(super) fn start(events: &EventSink, turn: u32, model: &str) -> Self {
        let log = Self {
            session_id: events.session_id().to_string(),
            agent_id: events.agent_id().to_string(),
            turn,
            started_at: Instant::now(),
            has_output: false,
        };
        tracing::info!(
            session_id = %log.session_id,
            agent_id = %log.agent_id,
            turn,
            model,
            "模型请求开始"
        );
        log
    }

    /// 收到思考、正文或工具调用时调用；只有第一次会写日志
    pub(super) fn output(&mut self) {
        if self.has_output {
            return;
        }
        self.has_output = true;
        tracing::info!(
            session_id = %self.session_id,
            agent_id = %self.agent_id,
            turn = self.turn,
            elapsed_ms = self.elapsed_ms(),
            "模型首段内容到达"
        );
    }

    pub(super) fn failed(&self, error: &impl std::fmt::Display) {
        let error: String = error.to_string().chars().take(MAX_ERROR_CHARS).collect();
        tracing::warn!(
            session_id = %self.session_id,
            agent_id = %self.agent_id,
            turn = self.turn,
            elapsed_ms = self.elapsed_ms(),
            has_output = self.has_output,
            error,
            "模型请求失败"
        );
    }

    /// 用户取消或插话打断
    pub(super) fn stopped(&self, reason: &str) {
        tracing::info!(
            session_id = %self.session_id,
            agent_id = %self.agent_id,
            turn = self.turn,
            elapsed_ms = self.elapsed_ms(),
            has_output = self.has_output,
            reason,
            "模型请求中断"
        );
    }

    fn elapsed_ms(&self) -> u64 {
        u64::try_from(self.started_at.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}
