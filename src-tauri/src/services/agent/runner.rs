//! 可重入 agent 循环：主 agent 与后续子 agent 走同一入口，差异全部由参数传入。

use std::collections::VecDeque;
use std::sync::Arc;

use futures_util::StreamExt;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::config::AgentConfig;
use super::events::EventSink;
use crate::error::AppError;
use crate::services::llm::{Item, ModelAdapter, ModelRequest, StopReason, StreamEvent};

/// 纠偏队列：M1 没有生产者，结构先挂上，避免以后改 runner 签名
pub type SteerQueue = Arc<Mutex<VecDeque<String>>>;

/// 一轮 run 的结果，含更新后的内部条目
#[derive(Debug, Clone)]
pub struct RunOutcome {
    pub items: Vec<Item>,
    pub cancelled: bool,
    pub hit_max_turns: bool,
}

/// 循环失败时仍带回已写入的条目，便于会话保留半截回复
#[derive(Debug)]
pub struct RunFailure {
    pub error: AppError,
    pub items: Vec<Item>,
}

/// 可重入循环。input 若非空则先追加为 User 条目。
pub async fn run(
    config: AgentConfig,
    mut items: Vec<Item>,
    adapter: Arc<dyn ModelAdapter>,
    cancel: CancellationToken,
    events: EventSink,
    steer: SteerQueue,
) -> Result<RunOutcome, RunFailure> {
    if !items.iter().any(|item| matches!(item, Item::System { .. })) {
        items.insert(
            0,
            Item::System {
                text: config.system_prompt.clone(),
            },
        );
    }

    let mut cancelled = false;
    let mut hit_max_turns = false;

    for turn in 0..config.max_turns {
        if cancel.is_cancelled() {
            cancelled = true;
            break;
        }

        let request = ModelRequest {
            items: items.clone(),
            tools: config.tools.clone(),
            model: config.model.clone(),
            reasoning_enabled: config.reasoning_enabled,
            reasoning_effort: config.reasoning_effort.clone(),
            max_output_tokens: config.max_output_tokens,
        };

        let mut stream = match adapter.stream(request, cancel.clone()).await {
            Ok(stream) => stream,
            Err(error) => return Err(RunFailure { error, items }),
        };
        let mut assistant_text = String::new();
        let mut reasoning_text = String::new();
        let mut tool_calls = Vec::new();
        let mut stop_reason = StopReason::Stop;

        while let Some(event) = stream.next().await {
            match event {
                Ok(StreamEvent::TextDelta(text)) => {
                    assistant_text.push_str(&text);
                    events.text_delta(text);
                }
                Ok(StreamEvent::ReasoningDelta(text)) => {
                    reasoning_text.push_str(&text);
                    events.reasoning_delta(text);
                }
                Ok(StreamEvent::ToolCall {
                    id,
                    name,
                    arguments,
                }) => {
                    tool_calls.push(Item::ToolCall {
                        id,
                        name,
                        arguments,
                    });
                }
                Ok(StreamEvent::Usage {
                    input_tokens,
                    output_tokens,
                }) => events.usage(input_tokens, output_tokens),
                Ok(StreamEvent::Done {
                    stop_reason: reason,
                }) => {
                    stop_reason = reason;
                    break;
                }
                Err(error) => {
                    append_assistant_turn(
                        &mut items,
                        reasoning_text,
                        assistant_text,
                        tool_calls.clone(),
                    );
                    pair_tool_results(&mut items, &tool_calls, "本轮已中断，未执行该工具");
                    return Err(RunFailure { error, items });
                }
            }
        }

        append_assistant_turn(
            &mut items,
            reasoning_text,
            assistant_text,
            tool_calls.clone(),
        );

        if stop_reason == StopReason::Cancelled || cancel.is_cancelled() {
            pair_tool_results(&mut items, &tool_calls, "本轮已中断，未执行该工具");
            cancelled = true;
            break;
        }

        if let Some(error) = incomplete_stop_error(stop_reason) {
            pair_tool_results(&mut items, &tool_calls, "本轮已中断，未执行该工具");
            return Err(RunFailure { error, items });
        }

        if tool_calls.is_empty() {
            // 最终答复时若还有纠偏，不结束本轮，注入后再继续
            if steer.lock().await.is_empty() {
                events.turn_finished(false);
                return Ok(RunOutcome {
                    items,
                    cancelled: false,
                    hit_max_turns: false,
                });
            }
            inject_steer(&mut items, &steer).await;
            continue;
        }

        // M1 无工具实现：写入错误结果后结束，避免空转，并保证下一轮请求协议合法
        if config.tools.is_empty() {
            pair_tool_results(&mut items, &tool_calls, "当前没有可用工具");
            events.turn_finished(false);
            return Ok(RunOutcome {
                items,
                cancelled: false,
                hit_max_turns: false,
            });
        }

        // 当前这批工具（M2 起）跑完后再注入纠偏
        inject_steer(&mut items, &steer).await;

        if turn + 1 == config.max_turns {
            hit_max_turns = true;
        }
    }

    if !cancelled && !hit_max_turns && cancel.is_cancelled() {
        cancelled = true;
    }
    events.turn_finished(cancelled);
    Ok(RunOutcome {
        items,
        cancelled,
        hit_max_turns,
    })
}

fn append_assistant_turn(
    items: &mut Vec<Item>,
    reasoning_text: String,
    assistant_text: String,
    tool_calls: Vec<Item>,
) {
    if !reasoning_text.is_empty() {
        items.push(Item::Reasoning {
            text: Some(reasoning_text),
            opaque: None,
        });
    }
    if !assistant_text.is_empty() {
        items.push(Item::AssistantText {
            text: assistant_text,
        });
    }
    items.extend(tool_calls);
}

/// 为本轮每个 tool_call 补一条错误结果，避免下一轮请求因缺少 tool 消息被上游拒绝
fn pair_tool_results(items: &mut Vec<Item>, tool_calls: &[Item], output: &str) {
    for call in tool_calls {
        if let Item::ToolCall { id, .. } = call {
            items.push(Item::ToolResult {
                call_id: id.clone(),
                output: output.into(),
                is_error: true,
            });
        }
    }
}

fn incomplete_stop_error(stop_reason: StopReason) -> Option<AppError> {
    match stop_reason {
        StopReason::Length => Some(AppError::Config("回复达到长度上限，内容可能被截断".into())),
        StopReason::Other => Some(AppError::Config("模型未正常结束本次生成".into())),
        StopReason::Stop | StopReason::ToolCalls | StopReason::Cancelled => None,
    }
}

async fn inject_steer(items: &mut Vec<Item>, steer: &SteerQueue) {
    let mut queue = steer.lock().await;
    while let Some(text) = queue.pop_front() {
        items.push(Item::User { text });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{AppError, AppResult};
    use crate::services::llm::{ModelAdapter, ModelRequest, StreamEvent};
    use async_trait::async_trait;
    use futures_util::stream::{self, BoxStream};
    use std::sync::Mutex as StdMutex;

    struct ScriptedAdapter {
        rounds: StdMutex<Vec<Vec<StreamEvent>>>,
        seen_users: StdMutex<Vec<String>>,
    }

    #[async_trait]
    impl ModelAdapter for ScriptedAdapter {
        async fn stream(
            &self,
            req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            let users = req
                .items
                .iter()
                .filter_map(|item| match item {
                    Item::User { text } => Some(text.clone()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            self.seen_users.lock().unwrap().push(users.join("|"));
            let events = self.rounds.lock().unwrap().remove(0);
            Ok(stream::iter(events.into_iter().map(Ok)).boxed())
        }
    }

    fn sink() -> (EventSink, Arc<StdMutex<Vec<String>>>) {
        let log = Arc::new(StdMutex::new(Vec::new()));
        let log_clone = log.clone();
        let events = EventSink::main(
            "s1",
            Arc::new(move |event| {
                let line = match event {
                    crate::dto::agent::AgentEventDto::TextDelta { text, agent_id, .. } => {
                        format!("text:{agent_id}:{text}")
                    }
                    crate::dto::agent::AgentEventDto::ReasoningDelta { text, .. } => {
                        format!("reason:{text}")
                    }
                    crate::dto::agent::AgentEventDto::TurnFinished { cancelled, .. } => {
                        format!("done:{cancelled}")
                    }
                    other => format!("{other:?}"),
                };
                log_clone.lock().unwrap().push(line);
            }),
        );
        (events, log)
    }

    #[tokio::test]
    async fn streams_text_and_finishes_without_tools() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::ReasoningDelta("想".into()),
                StreamEvent::TextDelta("答".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Stop,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, log) = sink();
        let outcome = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", true, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap();

        assert!(!outcome.cancelled);
        assert!(outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::AssistantText { text } if text == "答")));
        let log = log.lock().unwrap().clone();
        assert!(log.iter().any(|line| line == "reason:想"));
        assert!(log.iter().any(|line| line == "text:main:答"));
        assert!(log.iter().any(|line| line == "done:false"));
    }

    #[tokio::test]
    async fn injects_steer_after_final_answer_when_queue_has_message() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![
                vec![
                    StreamEvent::TextDelta("先答".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
                vec![
                    StreamEvent::TextDelta("再答".into()),
                    StreamEvent::Done {
                        stop_reason: StopReason::Stop,
                    },
                ],
            ]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let steer = Arc::new(Mutex::new(VecDeque::from(["改方向".into()])));
        let mut config = AgentConfig::main_chat("deepseek", "deepseek-flash", false, None);
        config.max_turns = 4;
        let (events, _) = sink();
        let outcome = run(
            config,
            vec![Item::User { text: "问".into() }],
            adapter.clone(),
            CancellationToken::new(),
            events,
            steer,
        )
        .await
        .unwrap();

        let seen = adapter.seen_users.lock().unwrap().clone();
        assert_eq!(seen, vec!["问".to_string(), "问|改方向".to_string()]);
        assert!(outcome
            .items
            .iter()
            .any(|item| matches!(item, Item::AssistantText { text } if text == "再答")));
    }

    #[tokio::test]
    async fn cancel_marks_turn_finished() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![StreamEvent::Done {
                stop_reason: StopReason::Cancelled,
            }]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let cancel = CancellationToken::new();
        cancel.cancel();
        let (events, log) = sink();
        let outcome = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            cancel,
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap();
        assert!(outcome.cancelled);
        assert!(log.lock().unwrap().iter().any(|line| line == "done:true"));
    }

    #[tokio::test]
    async fn empty_tools_pair_tool_calls_with_error_results() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::ToolCall {
                    id: "c1".into(),
                    name: "read_file".into(),
                    arguments: "{\"path\":\"a.rs\"}".into(),
                },
                StreamEvent::Done {
                    stop_reason: StopReason::ToolCalls,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, log) = sink();
        let outcome = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap();

        let call_ids: Vec<_> = outcome
            .items
            .iter()
            .filter_map(|item| match item {
                Item::ToolCall { id, .. } => Some(id.as_str()),
                _ => None,
            })
            .collect();
        let result_ids: Vec<_> = outcome
            .items
            .iter()
            .filter_map(|item| match item {
                Item::ToolResult {
                    call_id,
                    output,
                    is_error,
                } if output == "当前没有可用工具" && *is_error => Some(call_id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(call_ids, vec!["c1"]);
        assert_eq!(result_ids, vec!["c1"]);

        let messages = crate::services::llm::openai_chat::items_to_messages(&outcome.items);
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant")
            .unwrap();
        assert_eq!(assistant["tool_calls"][0]["id"], "c1");
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        assert_eq!(tool["tool_call_id"], "c1");
        assert!(tool["content"]
            .as_str()
            .unwrap()
            .contains("当前没有可用工具"));
        assert!(log.lock().unwrap().iter().any(|line| line == "done:false"));
    }

    fn has_assistant_text(items: &[Item], expected: &str) -> bool {
        items
            .iter()
            .any(|item| matches!(item, Item::AssistantText { text } if text == expected))
    }

    #[tokio::test]
    async fn length_stop_keeps_text_then_fails() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::TextDelta("半截".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Length,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let failure = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap_err();

        assert!(matches!(failure.error, AppError::Config(ref msg) if msg.contains("长度上限")));
        assert!(has_assistant_text(&failure.items, "半截"));
    }

    #[tokio::test]
    async fn other_stop_keeps_text_then_fails() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                StreamEvent::TextDelta("半截".into()),
                StreamEvent::Done {
                    stop_reason: StopReason::Other,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let failure = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap_err();

        assert!(matches!(failure.error, AppError::Config(ref msg) if msg.contains("未正常结束")));
        assert!(has_assistant_text(&failure.items, "半截"));
    }

    struct MidFailAdapter;

    #[async_trait]
    impl ModelAdapter for MidFailAdapter {
        async fn stream(
            &self,
            _req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            Ok(stream::iter(vec![
                Ok(StreamEvent::TextDelta("半截".into())),
                Err(AppError::Config("解析模型流失败".into())),
            ])
            .boxed())
        }
    }

    #[tokio::test]
    async fn stream_error_keeps_partial_assistant_text() {
        let (events, _) = sink();
        let failure = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            Arc::new(MidFailAdapter),
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap_err();

        assert!(has_assistant_text(&failure.items, "半截"));
    }

    fn tool_call_event() -> StreamEvent {
        StreamEvent::ToolCall {
            id: "c1".into(),
            name: "read_file".into(),
            arguments: "{\"path\":\"a.rs\"}".into(),
        }
    }

    fn interrupted_result_ids(items: &[Item]) -> Vec<&str> {
        items
            .iter()
            .filter_map(|item| match item {
                Item::ToolResult {
                    call_id,
                    output,
                    is_error,
                } if output == "本轮已中断，未执行该工具" && *is_error => {
                    Some(call_id.as_str())
                }
                _ => None,
            })
            .collect()
    }

    fn assert_messages_pair_tool_call(items: &[Item]) {
        let messages = crate::services::llm::openai_chat::items_to_messages(items);
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant")
            .unwrap();
        assert_eq!(assistant["tool_calls"][0]["id"], "c1");
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        assert_eq!(tool["tool_call_id"], "c1");
        assert!(tool["content"]
            .as_str()
            .unwrap()
            .contains("本轮已中断，未执行该工具"));
    }

    #[tokio::test]
    async fn length_stop_pairs_tool_calls() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                tool_call_event(),
                StreamEvent::Done {
                    stop_reason: StopReason::Length,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, _) = sink();
        let failure = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap_err();

        assert_eq!(interrupted_result_ids(&failure.items), vec!["c1"]);
        assert_messages_pair_tool_call(&failure.items);
    }

    #[tokio::test]
    async fn cancel_pairs_tool_calls() {
        let adapter = Arc::new(ScriptedAdapter {
            rounds: StdMutex::new(vec![vec![
                tool_call_event(),
                StreamEvent::Done {
                    stop_reason: StopReason::Cancelled,
                },
            ]]),
            seen_users: StdMutex::new(Vec::new()),
        });
        let (events, log) = sink();
        let outcome = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            adapter,
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap();

        assert!(outcome.cancelled);
        assert_eq!(interrupted_result_ids(&outcome.items), vec!["c1"]);
        assert_messages_pair_tool_call(&outcome.items);
        assert!(log.lock().unwrap().iter().any(|line| line == "done:true"));
    }

    struct ToolThenFailAdapter;

    #[async_trait]
    impl ModelAdapter for ToolThenFailAdapter {
        async fn stream(
            &self,
            _req: ModelRequest,
            _cancel: CancellationToken,
        ) -> AppResult<BoxStream<'static, AppResult<StreamEvent>>> {
            Ok(stream::iter(vec![
                Ok(tool_call_event()),
                Err(AppError::Config("解析模型流失败".into())),
            ])
            .boxed())
        }
    }

    #[tokio::test]
    async fn stream_error_pairs_tool_calls() {
        let (events, _) = sink();
        let failure = run(
            AgentConfig::main_chat("deepseek", "deepseek-flash", false, None),
            vec![Item::User { text: "问".into() }],
            Arc::new(ToolThenFailAdapter),
            CancellationToken::new(),
            events,
            Arc::new(Mutex::new(VecDeque::new())),
        )
        .await
        .unwrap_err();

        assert_eq!(interrupted_result_ids(&failure.items), vec!["c1"]);
        assert_messages_pair_tool_call(&failure.items);
    }
}
