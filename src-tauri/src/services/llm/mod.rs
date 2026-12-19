//! 模型层：内部条目、流式事件与协议适配器。

pub mod openai_chat;
pub mod sse;
pub mod types;

pub use openai_chat::OpenAiChatAdapter;
pub use types::{Item, ModelAdapter, ModelRequest, StopReason, StreamEvent, ToolDefinition};
