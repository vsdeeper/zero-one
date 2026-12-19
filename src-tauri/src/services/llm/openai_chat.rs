//! Chat Completions 适配器：DeepSeek 等兼容接口走这一套。

use std::collections::BTreeMap;

use async_trait::async_trait;
use futures_util::stream::{self, BoxStream, StreamExt};
use reqwest::Client;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use super::sse::SseDecoder;
use super::types::{Item, ModelAdapter, ModelRequest, StopReason, StreamEvent};
use crate::error::{AppError, AppResult};

/// OpenAI 兼容 Chat Completions 流式适配器
pub struct OpenAiChatAdapter {
    http: Client,
    base_url: String,
    api_key: String,
}

impl OpenAiChatAdapter {
    pub fn new(http: Client, base_url: impl Into<String>, api_key: impl Into<String>) -> Self {
        Self {
            http,
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
        }
    }
}

#[async_trait]
impl ModelAdapter for OpenAiChatAdapter {
    async fn stream(
        &self,
        req: ModelRequest,
        cancel: CancellationToken,
    ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
        let url = format!("{}/chat/completions", self.base_url);
        let body = build_request_body(&req);
        let send = self
            .http
            .post(&url)
            .bearer_auth(&self.api_key)
            .json(&body)
            .send();

        let response = tokio::select! {
            _ = cancel.cancelled() => {
                return Ok(cancelled_stream());
            }
            result = send => result.map_err(AppError::from)?,
        };

        let status = response.status();
        if !status.is_success() {
            let text = response.text().await.unwrap_or_default();
            return Err(AppError::Config(format!("模型请求失败 ({status}): {text}")));
        }

        let byte_stream = response.bytes_stream();
        Ok(decode_chat_stream(byte_stream, cancel).boxed())
    }
}

fn cancelled_stream() -> BoxStream<'static, AppResult<StreamEvent>> {
    stream::once(async {
        Ok(StreamEvent::Done {
            stop_reason: StopReason::Cancelled,
        })
    })
    .boxed()
}

fn decode_chat_stream<S, B>(
    byte_stream: S,
    cancel: CancellationToken,
) -> impl futures_util::Stream<Item = AppResult<StreamEvent>>
where
    S: futures_util::Stream<Item = Result<B, reqwest::Error>> + Send + 'static,
    B: AsRef<[u8]> + Send,
{
    stream::unfold(
        StreamState {
            bytes: Box::pin(byte_stream),
            decoder: SseDecoder::new(),
            pending: EventQueue::default(),
            tools: BTreeMap::new(),
            emitted_tools: false,
            finished: false,
            cancel,
        },
        |mut state| async move {
            loop {
                if let Some(event) = state.pending.pop_front_event() {
                    return Some((Ok(event), state));
                }
                if state.finished {
                    return None;
                }
                if state.cancel.is_cancelled() {
                    state.finished = true;
                    return Some((
                        Ok(StreamEvent::Done {
                            stop_reason: StopReason::Cancelled,
                        }),
                        state,
                    ));
                }

                let next = tokio::select! {
                    _ = state.cancel.cancelled() => {
                        state.finished = true;
                        return Some((
                            Ok(StreamEvent::Done {
                                stop_reason: StopReason::Cancelled,
                            }),
                            state,
                        ));
                    }
                    chunk = state.bytes.next() => chunk,
                };

                match next {
                    Some(Ok(bytes)) => {
                        for payload in state.decoder.push(bytes.as_ref()) {
                            if let Err(err) = ingest_payload(&mut state, &payload) {
                                state.finished = true;
                                return Some((Err(err), state));
                            }
                        }
                    }
                    Some(Err(err)) => {
                        state.finished = true;
                        return Some((Err(AppError::from(err)), state));
                    }
                    None => {
                        for payload in state.decoder.finish() {
                            if let Err(err) = ingest_payload(&mut state, &payload) {
                                state.finished = true;
                                return Some((Err(err), state));
                            }
                        }
                        if !state.emitted_tools {
                            flush_tool_calls(&mut state);
                        }
                        if !state.finished {
                            state.pending.push(StreamEvent::Done {
                                stop_reason: StopReason::Stop,
                            });
                            state.finished = true;
                        }
                    }
                }
            }
        },
    )
}

struct StreamState<S> {
    bytes: std::pin::Pin<Box<S>>,
    decoder: SseDecoder,
    pending: EventQueue,
    tools: BTreeMap<u32, ToolAcc>,
    emitted_tools: bool,
    finished: bool,
    cancel: CancellationToken,
}

#[derive(Default)]
struct EventQueue {
    items: Vec<StreamEvent>,
}

impl EventQueue {
    fn push(&mut self, event: StreamEvent) {
        self.items.push(event);
    }

    fn pop_front_event(&mut self) -> Option<StreamEvent> {
        if self.items.is_empty() {
            None
        } else {
            Some(self.items.remove(0))
        }
    }
}

#[derive(Default)]
struct ToolAcc {
    id: String,
    name: String,
    arguments: String,
}

fn ingest_payload<S>(state: &mut StreamState<S>, payload: &str) -> AppResult<()> {
    if payload.trim() == "[DONE]" {
        if !state.emitted_tools {
            flush_tool_calls(state);
        }
        if !state.finished {
            state.pending.push(StreamEvent::Done {
                stop_reason: StopReason::Stop,
            });
            state.finished = true;
        }
        return Ok(());
    }

    let chunk: ChatChunk = serde_json::from_str(payload)
        .map_err(|err| AppError::Config(format!("解析模型流失败: {err}")))?;

    if let Some(usage) = chunk.usage {
        state.pending.push(StreamEvent::Usage {
            input_tokens: usage.prompt_tokens.unwrap_or(0),
            output_tokens: usage.completion_tokens.unwrap_or(0),
        });
    }

    let Some(choice) = chunk.choices.into_iter().next() else {
        return Ok(());
    };

    if let Some(text) = choice.delta.reasoning_content.filter(|s| !s.is_empty()) {
        state.pending.push(StreamEvent::ReasoningDelta(text));
    }
    if let Some(text) = choice.delta.content.filter(|s| !s.is_empty()) {
        state.pending.push(StreamEvent::TextDelta(text));
    }
    if let Some(tool_calls) = choice.delta.tool_calls {
        for call in tool_calls {
            let entry = state.tools.entry(call.index.unwrap_or(0)).or_default();
            if let Some(id) = call.id.filter(|s| !s.is_empty()) {
                entry.id = id;
            }
            if let Some(function) = call.function {
                if let Some(name) = function.name.filter(|s| !s.is_empty()) {
                    entry.name = name;
                }
                if let Some(arguments) = function.arguments {
                    entry.arguments.push_str(&arguments);
                }
            }
        }
    }

    if choice.finish_reason.filter(|s| !s.is_empty()).is_some() && !state.emitted_tools {
        flush_tool_calls(state);
    }

    Ok(())
}

fn flush_tool_calls<S>(state: &mut StreamState<S>) {
    if state.tools.is_empty() {
        return;
    }
    let tools = std::mem::take(&mut state.tools);
    for (_, call) in tools {
        if call.id.is_empty() && call.name.is_empty() && call.arguments.is_empty() {
            continue;
        }
        state.pending.push(StreamEvent::ToolCall {
            id: call.id,
            name: call.name,
            arguments: call.arguments,
        });
    }
    state.emitted_tools = true;
}

/// 把内部条目编成 Chat Completions messages；连续的 assistant 条目合并成一条
pub fn items_to_messages(items: &[Item]) -> Vec<Value> {
    let mut messages = Vec::new();
    let mut index = 0;
    while index < items.len() {
        match &items[index] {
            Item::System { text } => {
                messages.push(json!({ "role": "system", "content": text }));
                index += 1;
            }
            Item::User { text } => {
                messages.push(json!({ "role": "user", "content": text }));
                index += 1;
            }
            Item::ToolResult {
                call_id,
                output,
                is_error,
            } => {
                let content = if *is_error {
                    format!("错误: {output}")
                } else {
                    output.clone()
                };
                messages.push(json!({
                    "role": "tool",
                    "tool_call_id": call_id,
                    "content": content,
                }));
                index += 1;
            }
            Item::AssistantText { .. } | Item::Reasoning { .. } | Item::ToolCall { .. } => {
                let (message, next) = take_assistant_message(items, index);
                messages.push(message);
                index = next;
            }
        }
    }
    messages
}

fn take_assistant_message(items: &[Item], start: usize) -> (Value, usize) {
    let mut content = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    let mut index = start;
    while index < items.len() {
        match &items[index] {
            Item::AssistantText { text } => {
                content.push_str(text);
                index += 1;
            }
            Item::Reasoning { text, .. } => {
                if let Some(text) = text {
                    reasoning.push_str(text);
                }
                index += 1;
            }
            Item::ToolCall {
                id,
                name,
                arguments,
            } => {
                tool_calls.push(json!({
                    "id": id,
                    "type": "function",
                    "function": { "name": name, "arguments": arguments },
                }));
                index += 1;
            }
            _ => break,
        }
    }

    let mut message = json!({
        "role": "assistant",
        "content": if content.is_empty() { Value::Null } else { Value::String(content) },
    });
    if !reasoning.is_empty() {
        message["reasoning_content"] = Value::String(reasoning);
    }
    if !tool_calls.is_empty() {
        message["tool_calls"] = Value::Array(tool_calls);
    }
    (message, index)
}

fn build_request_body(req: &ModelRequest) -> Value {
    let mut body = json!({
        "model": req.model,
        "messages": items_to_messages(&req.items),
        "stream": true,
        "stream_options": { "include_usage": true },
    });

    if req.reasoning_enabled {
        body["thinking"] = json!({ "type": "enabled" });
        if let Some(effort) = req
            .reasoning_effort
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "off" && *s != "none")
        {
            body["reasoning_effort"] = Value::String(effort.to_string());
        }
    } else {
        body["thinking"] = json!({ "type": "disabled" });
        body["reasoning_effort"] = Value::String("none".into());
    }

    if !req.tools.is_empty() {
        body["tools"] = Value::Array(
            req.tools
                .iter()
                .map(|tool| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                        }
                    })
                })
                .collect(),
        );
    }

    body
}

#[derive(Debug, Deserialize)]
struct ChatChunk {
    #[serde(default)]
    choices: Vec<ChatChoice>,
    #[serde(default)]
    usage: Option<ChatUsage>,
}

#[derive(Debug, Deserialize)]
struct ChatChoice {
    #[serde(default)]
    delta: ChatDelta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct ChatDelta {
    #[serde(default)]
    content: Option<String>,
    #[serde(default)]
    reasoning_content: Option<String>,
    #[serde(default)]
    tool_calls: Option<Vec<ChatToolCallDelta>>,
}

#[derive(Debug, Deserialize)]
struct ChatToolCallDelta {
    #[serde(default)]
    index: Option<u32>,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    function: Option<ChatFunctionDelta>,
}

#[derive(Debug, Deserialize)]
struct ChatFunctionDelta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    arguments: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ChatUsage {
    #[serde(default)]
    prompt_tokens: Option<u64>,
    #[serde(default)]
    completion_tokens: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::llm::types::ModelAdapter;
    use futures_util::StreamExt;
    use tokio_util::sync::CancellationToken;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sse(chunks: &[&str]) -> String {
        let mut body = String::new();
        for chunk in chunks {
            body.push_str("data: ");
            body.push_str(chunk);
            body.push_str("\n\n");
        }
        body.push_str("data: [DONE]\n\n");
        body
    }

    async fn collect_events(
        adapter: &OpenAiChatAdapter,
        req: ModelRequest,
    ) -> AppResult<Vec<StreamEvent>> {
        let mut stream = adapter.stream(req, CancellationToken::new()).await?;
        let mut events = Vec::new();
        while let Some(event) = stream.next().await {
            events.push(event?);
        }
        Ok(events)
    }

    fn sample_request() -> ModelRequest {
        ModelRequest {
            items: vec![
                Item::System { text: "sys".into() },
                Item::User {
                    text: "你好".into(),
                },
            ],
            tools: vec![],
            model: "deepseek-flash".into(),
            reasoning_enabled: true,
            reasoning_effort: Some("high".into()),
        }
    }

    #[test]
    fn merges_assistant_items_and_keeps_reasoning() {
        let messages = items_to_messages(&[
            Item::User { text: "问".into() },
            Item::Reasoning {
                text: Some("想".into()),
                opaque: None,
            },
            Item::AssistantText { text: "答".into() },
            Item::ToolCall {
                id: "c1".into(),
                name: "read_file".into(),
                arguments: "{\"path\":\"a.rs\"}".into(),
            },
            Item::ToolResult {
                call_id: "c1".into(),
                output: "ok".into(),
                is_error: false,
            },
        ]);

        assert_eq!(messages[1]["role"], "assistant");
        assert_eq!(messages[1]["content"], "答");
        assert_eq!(messages[1]["reasoning_content"], "想");
        assert_eq!(messages[1]["tool_calls"][0]["id"], "c1");
        assert_eq!(messages[2]["role"], "tool");
        assert_eq!(messages[2]["tool_call_id"], "c1");
    }

    #[tokio::test]
    async fn streams_text_reasoning_and_usage() {
        let server = MockServer::start().await;
        let body = sse(&[
            r#"{"choices":[{"delta":{"reasoning_content":"先想"}}]}"#,
            r#"{"choices":[{"delta":{"content":"你好"}}]}"#,
            r#"{"choices":[{"delta":{},"finish_reason":"stop"}],"usage":{"prompt_tokens":3,"completion_tokens":2}}"#,
        ]);
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(header("authorization", "Bearer sk-test"))
            .and(body_partial_json(json!({
                "model": "deepseek-flash",
                "stream": true
            })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body),
            )
            .mount(&server)
            .await;

        let adapter = OpenAiChatAdapter::new(Client::new(), server.uri(), "sk-test");
        let events = collect_events(&adapter, sample_request()).await.unwrap();
        assert!(events.contains(&StreamEvent::ReasoningDelta("先想".into())));
        assert!(events.contains(&StreamEvent::TextDelta("你好".into())));
        assert!(events.contains(&StreamEvent::Usage {
            input_tokens: 3,
            output_tokens: 2
        }));
        assert!(matches!(
            events.last(),
            Some(StreamEvent::Done {
                stop_reason: StopReason::Stop
            })
        ));
    }

    #[tokio::test]
    async fn assembles_fragmented_tool_calls() {
        let server = MockServer::start().await;
        let body = sse(&[
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","function":{"name":"read_file","arguments":"{\"pa"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"th\":\"a.rs\"}"}}]}}]}"#,
            r#"{"choices":[{"delta":{"tool_calls":[{"index":1,"id":"call_2","function":{"name":"list_dir","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}"#,
        ]);
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body),
            )
            .mount(&server)
            .await;

        let adapter = OpenAiChatAdapter::new(Client::new(), server.uri(), "sk-test");
        let events = collect_events(&adapter, sample_request()).await.unwrap();
        let tools: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                StreamEvent::ToolCall {
                    id,
                    name,
                    arguments,
                } => Some((id.as_str(), name.as_str(), arguments.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(
            tools,
            vec![
                ("call_1", "read_file", "{\"path\":\"a.rs\"}"),
                ("call_2", "list_dir", "{}"),
            ]
        );
    }

    #[tokio::test]
    async fn surfaces_upstream_error_status() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(401).set_body_string("invalid api key"))
            .mount(&server)
            .await;

        let adapter = OpenAiChatAdapter::new(Client::new(), server.uri(), "sk-bad");
        let err = match adapter
            .stream(sample_request(), CancellationToken::new())
            .await
        {
            Ok(_) => panic!("上游 401 应失败"),
            Err(err) => err,
        };
        assert!(
            matches!(err, AppError::Config(ref msg) if msg.contains("401") && msg.contains("invalid api key"))
        );
    }

    #[tokio::test]
    async fn cancel_before_request_yields_cancelled() {
        let adapter = OpenAiChatAdapter::new(Client::new(), "http://127.0.0.1:1", "sk-test");
        let cancel = CancellationToken::new();
        cancel.cancel();
        let mut stream = adapter.stream(sample_request(), cancel).await.unwrap();
        let event = stream.next().await.unwrap().unwrap();
        assert_eq!(
            event,
            StreamEvent::Done {
                stop_reason: StopReason::Cancelled
            }
        );
    }
}
