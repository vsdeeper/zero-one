//! 内部条目与流式事件：协议适配器都转换到这一层，runner 不直接碰厂商字段。

use async_trait::async_trait;
use futures_util::stream::BoxStream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::error::AppResult;

/// 一轮对话中的一条内部记录；比「消息里挂 tool_calls」更利于无损回放
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Item {
    System {
        text: String,
    },
    User {
        text: String,
    },
    AssistantText {
        text: String,
    },
    /// 推理内容；opaque 留给以后需要原样回传加密推理的协议
    Reasoning {
        text: Option<String>,
        opaque: Option<String>,
    },
    ToolCall {
        id: String,
        name: String,
        arguments: String,
    },
    ToolResult {
        call_id: String,
        output: String,
        is_error: bool,
    },
}

/// 适配器对外抛出的流式事件；tool call 要等参数拼完才发出
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    TextDelta(String),
    ReasoningDelta(String),
    ToolCall {
        id: String,
        name: String,
        arguments: String,
    },
    Usage {
        input_tokens: u64,
        output_tokens: u64,
        cache_hit_tokens: Option<u64>,
        cache_miss_tokens: Option<u64>,
    },
    Done {
        stop_reason: StopReason,
    },
}

/// 一轮模型调用的结束原因
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    Stop,
    Length,
    ToolCalls,
    Cancelled,
    Other,
}

/// 发给模型的工具定义；M1 请求不带工具，结构先留给后续里程碑
#[derive(Debug, Clone)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// 一次流式调用的入参
#[derive(Debug, Clone)]
pub struct ModelRequest {
    pub items: Vec<Item>,
    pub tools: Vec<ToolDefinition>,
    pub model: String,
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<String>,
    pub max_output_tokens: Option<u64>,
}

/// 协议适配器：把内部条目编成上游请求，再把 SSE 译回 StreamEvent
#[async_trait]
pub trait ModelAdapter: Send + Sync {
    async fn stream(
        &self,
        req: ModelRequest,
        cancel: CancellationToken,
    ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>>;
}
