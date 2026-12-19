//! 进程内会话：M1 不落库，重启即丢。同一 session 同时只允许一个顶层循环。

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use reqwest::Client;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::config::AgentConfig;
use super::events::EventSink;
use super::runner::{self, SteerQueue};
use crate::dto::agent::{AgentEventDto, AgentStartRequestDto};
use crate::error::{AppError, AppResult};
use crate::services::llm::{Item, OpenAiChatAdapter};
use crate::services::secrets;

const DEEPSEEK_DEFAULT_BASE_URL: &str = "https://api.deepseek.com";

struct Session {
    items: Vec<Item>,
    cancel: Option<CancellationToken>,
    steer: SteerQueue,
    /// 当前正在跑的轮次；空闲为 None
    active_turn: Option<u32>,
    /// 已登记过的最大轮次；用于丢掉本轮结束后的迟到取消
    last_turn: u32,
    /// start 尚未登记时到达的取消
    pending_cancel_turn: Option<u32>,
}

fn empty_session() -> Session {
    Session {
        items: Vec::new(),
        cancel: None,
        steer: Arc::new(Mutex::new(VecDeque::new())),
        active_turn: None,
        last_turn: 0,
        pending_cancel_turn: None,
    }
}

/// 内存会话表，挂在 AppState 上
pub struct AgentHub {
    sessions: Mutex<HashMap<String, Session>>,
}

impl AgentHub {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
        }
    }

    /// 取消指定轮次；启动尚未登记时记下，本轮已结束后的迟到取消忽略
    pub async fn cancel(&self, session_id: &str, turn_id: u32) -> AppResult<()> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        let mut sessions = self.sessions.lock().await;
        let session = sessions
            .entry(session_id.to_string())
            .or_insert_with(empty_session);
        if session.active_turn == Some(turn_id) {
            if let Some(cancel) = &session.cancel {
                cancel.cancel();
            }
            return Ok(());
        }
        // 正在跑别的轮次，或本轮已经结束：迟到取消不能记到下一轮
        if session.active_turn.is_some() || turn_id <= session.last_turn {
            return Ok(());
        }
        session.pending_cancel_turn = Some(turn_id);
        Ok(())
    }

    /// 退出应用时打断所有进行中的循环
    pub async fn cancel_all(&self) {
        let sessions = self.sessions.lock().await;
        for session in sessions.values() {
            if let Some(cancel) = &session.cancel {
                cancel.cancel();
            }
        }
    }

    async fn clear_cancel(&self, session_id: &str) {
        let mut sessions = self.sessions.lock().await;
        if let Some(session) = sessions.get_mut(session_id) {
            session.cancel = None;
            session.active_turn = None;
        }
    }

    /// 启动一轮对话。`api_key` 仅测试传入；生产路径读凭据库。
    pub async fn start(
        &self,
        http: &Client,
        request: AgentStartRequestDto,
        api_key: Option<&str>,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) -> AppResult<()> {
        let session_id = request.session_id.trim().to_string();
        let turn_id = request.turn_id;
        let input = request.input.trim().to_string();
        let provider_id = request.provider_id.trim().to_string();
        let model = request.model.trim().to_string();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        if turn_id == 0 {
            return Err(AppError::InvalidArgument("轮次不能为空".into()));
        }
        if input.is_empty() {
            return Err(AppError::InvalidArgument("消息不能为空".into()));
        }
        if provider_id.is_empty() {
            return Err(AppError::InvalidArgument("供应商 id 不能为空".into()));
        }
        if model.is_empty() {
            return Err(AppError::InvalidArgument("模型不能为空".into()));
        }

        let cancel = CancellationToken::new();
        {
            let mut sessions = self.sessions.lock().await;
            let session = sessions
                .entry(session_id.clone())
                .or_insert_with(empty_session);
            if session.cancel.is_some() {
                return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
            }
            session.cancel = Some(cancel.clone());
            session.active_turn = Some(turn_id);
            session.last_turn = turn_id;
            if session.pending_cancel_turn == Some(turn_id) {
                cancel.cancel();
            }
            session.pending_cancel_turn = None;
            // 先写入用户消息：后续读密钥或解析地址失败时，界面上的提问仍能进入下一轮上下文
            session.items.push(Item::User { text: input });
        }

        let secret = match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(key) => key.to_string(),
            None => match secrets::get_provider_secret(&provider_id) {
                Ok(key) => key,
                Err(err) => {
                    self.clear_cancel(&session_id).await;
                    return Err(err);
                }
            },
        };
        let base_url = match resolve_base_url(&provider_id, request.base_url.as_deref()) {
            Ok(url) => url,
            Err(err) => {
                self.clear_cancel(&session_id).await;
                return Err(err);
            }
        };

        let steer;
        let history;
        {
            let sessions = self.sessions.lock().await;
            let Some(session) = sessions.get(&session_id) else {
                self.clear_cancel(&session_id).await;
                return Err(AppError::InvalidArgument("会话不存在".into()));
            };
            steer = session.steer.clone();
            history = session.items.clone();
        }

        let adapter = Arc::new(OpenAiChatAdapter::new(http.clone(), base_url, secret));
        let mut config = AgentConfig::main_chat(
            provider_id,
            model,
            request.reasoning_enabled,
            request.reasoning_effort.clone(),
        );
        config.max_output_tokens = request.max_output_tokens.filter(|value| *value > 0);
        let events = EventSink::main(session_id.clone(), emit.clone());
        let result = runner::run(config, history, adapter, cancel, events, steer).await;

        let mut sessions = self.sessions.lock().await;
        if let Some(session) = sessions.get_mut(&session_id) {
            session.cancel = None;
            session.active_turn = None;
            match &result {
                Ok(outcome) => session.items = outcome.items.clone(),
                Err(failure) => session.items = failure.items.clone(),
            }
        }

        match result {
            Ok(_) => Ok(()),
            Err(failure) => {
                emit(AgentEventDto::Error {
                    session_id,
                    agent_id: super::config::MAIN_AGENT_ID.to_string(),
                    parent_agent_id: None,
                    message: failure.error.to_string(),
                });
                Err(failure.error)
            }
        }
    }
}

impl Default for AgentHub {
    fn default() -> Self {
        Self::new()
    }
}

fn resolve_base_url(provider_id: &str, override_url: Option<&str>) -> AppResult<String> {
    if let Some(url) = override_url.map(str::trim).filter(|s| !s.is_empty()) {
        return Ok(url.trim_end_matches('/').to_string());
    }
    match provider_id {
        "deepseek" => Ok(DEEPSEEK_DEFAULT_BASE_URL.to_string()),
        _ => Err(AppError::InvalidArgument(format!(
            "暂不支持供应商「{provider_id}」"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn sse_hello() -> String {
        "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into()
    }

    #[tokio::test]
    async fn rejects_blank_fields_before_secret_lookup() {
        let hub = AgentHub::new();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: " ".into(),
                    turn_id: 1,
                    input: "hi".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: None,
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                Some("sk-test"),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::InvalidArgument(_)));
    }

    #[tokio::test]
    async fn streams_and_keeps_history_in_memory() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "在吗".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(move |event| {
                events_clone.lock().unwrap().push(event);
            }),
        )
        .await
        .unwrap();

        let got = events.lock().unwrap();
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::TextDelta { text, agent_id, .. }
                if text == "你好" && agent_id == "main"
        )));
        assert!(got.iter().any(
            |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if !cancelled)
        ));
    }

    #[tokio::test]
    async fn rejects_second_start_while_running() {
        let hub = AgentHub::new();
        {
            let mut sessions = hub.sessions.lock().await;
            sessions.insert(
                "s1".into(),
                Session {
                    items: Vec::new(),
                    cancel: Some(CancellationToken::new()),
                    steer: Arc::new(Mutex::new(VecDeque::new())),
                    active_turn: Some(1),
                    last_turn: 1,
                    pending_cancel_turn: None,
                },
            );
        }

        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: s1_id(),
                    turn_id: 1,
                    input: "hi".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some("http://127.0.0.1:1".into()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                Some("sk-test"),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, AppError::InvalidArgument(ref msg) if msg.contains("已有任务在运行"))
        );
    }

    fn s1_id() -> String {
        "s1".into()
    }

    #[tokio::test]
    async fn cancel_unknown_session_is_ok() {
        let hub = AgentHub::new();
        hub.cancel("missing", 1).await.unwrap();
        hub.cancel_all().await;
    }

    #[tokio::test]
    async fn failed_start_releases_running_slot() {
        let hub = AgentHub::new();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "hi".into(),
                    provider_id: "unknown".into(),
                    model: "deepseek-flash".into(),
                    base_url: None,
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                Some("sk-test"),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::InvalidArgument(_)));

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "再试".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
    }

    fn request_body(request: &wiremock::Request) -> String {
        String::from_utf8_lossy(&request.body).into_owned()
    }

    #[tokio::test]
    async fn failed_start_keeps_user_message_for_next_turn() {
        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "先问一句".into(),
                provider_id: "unknown".into(),
                model: "deepseek-flash".into(),
                base_url: None,
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap_err();

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "再试".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        let body = request_body(requests.last().unwrap());
        assert!(body.contains("先问一句"));
        assert!(body.contains("再试"));
    }

    #[tokio::test]
    async fn stream_failure_keeps_partial_assistant_for_next_turn() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"半截\"}}]}\n\ndata: not-json\n\n",
                    ),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "在吗".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap_err();

        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "继续".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let body = request_body(&requests[1]);
        assert!(body.contains("半截"));
        assert!(body.contains("继续"));
    }

    #[tokio::test]
    async fn length_finish_fails_and_keeps_truncated_reply() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"截断了\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"length\"}]}\n\ndata: [DONE]\n\n",
                    ),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "写长文".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                Some("sk-test"),
                Arc::new(move |event| {
                    events_clone.lock().unwrap().push(event);
                }),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Config(ref msg) if msg.contains("长度上限")));
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::Error { message, .. } if message.contains("长度上限")
        )));

        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "接着写".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        let body = request_body(&requests[1]);
        assert!(body.contains("截断了"));
        assert!(body.contains("接着写"));
    }

    #[tokio::test]
    async fn stream_error_chunk_keeps_partial_assistant_for_next_turn() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(concat!(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"半截\"}}]}\n\n",
                        "data: {\"choices\":[],\"error\":{\"message\":\"The model failed to generate a complete response. Please retry.\"}}\n\n",
                    )),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "在吗".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: Some(4096),
                },
                Some("sk-test"),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Config(ref msg) if msg.contains("failed to generate")));

        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "继续".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: Some(4096),
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let first = request_body(&requests[0]);
        assert!(first.contains("\"max_tokens\":4096"));
        let second = request_body(&requests[1]);
        assert!(second.contains("半截"));
        assert!(second.contains("继续"));
    }

    #[tokio::test]
    async fn cancel_after_start_registered_stops_the_turn() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_delay(std::time::Duration::from_millis(400))
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let start_hub = hub.clone();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    AgentStartRequestDto {
                        session_id: "s1".into(),
                        turn_id: 1,
                        input: "在吗".into(),
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    Some("sk-test"),
                    Arc::new(move |event| {
                        events_clone.lock().unwrap().push(event);
                    }),
                )
                .await
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        hub.cancel("s1", 1).await.unwrap();
        start.await.unwrap().unwrap();

        let got = events.lock().unwrap();
        assert!(got.iter().any(
            |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if *cancelled)
        ));
    }

    #[tokio::test]
    async fn cancel_before_start_stops_the_same_turn() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        hub.cancel("s1", 1).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "在吗".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(move |event| {
                events_clone.lock().unwrap().push(event);
            }),
        )
        .await
        .unwrap();

        {
            let got = events.lock().unwrap();
            assert!(got.iter().any(
                |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if *cancelled)
            ));
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn late_cancel_of_finished_turn_does_not_stop_next_turn() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 1,
                input: "先问".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        hub.cancel("s1", 1).await.unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "s1".into(),
                turn_id: 2,
                input: "再问".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
            Some("sk-test"),
            Arc::new(move |event| {
                events_clone.lock().unwrap().push(event);
            }),
        )
        .await
        .unwrap();

        let got = events.lock().unwrap();
        assert!(got.iter().any(
            |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if !cancelled)
        ));
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::TextDelta { text, .. } if text == "你好"
        )));
    }
}
