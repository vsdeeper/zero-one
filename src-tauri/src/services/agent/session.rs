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

    /// 取消指定会话正在进行的循环；没有运行中任务时视为成功
    pub async fn cancel(&self, session_id: &str) -> AppResult<()> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        let sessions = self.sessions.lock().await;
        if let Some(session) = sessions.get(session_id) {
            if let Some(cancel) = &session.cancel {
                cancel.cancel();
            }
        }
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
        let input = request.input.trim().to_string();
        let provider_id = request.provider_id.trim().to_string();
        let model = request.model.trim().to_string();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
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
                .or_insert_with(|| Session {
                    items: Vec::new(),
                    cancel: None,
                    steer: Arc::new(Mutex::new(VecDeque::new())),
                });
            if session.cancel.is_some() {
                return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
            }
            session.cancel = Some(cancel.clone());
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
            let mut sessions = self.sessions.lock().await;
            let Some(session) = sessions.get_mut(&session_id) else {
                return Err(AppError::InvalidArgument("会话不存在".into()));
            };
            session.items.push(Item::User { text: input });
            steer = session.steer.clone();
            history = session.items.clone();
        }

        let adapter = Arc::new(OpenAiChatAdapter::new(http.clone(), base_url, secret));
        let config = AgentConfig::main_chat(
            provider_id,
            model,
            request.reasoning_enabled,
            request.reasoning_effort.clone(),
        );
        let events = EventSink::main(session_id.clone(), emit.clone());
        let result = runner::run(config, history, adapter, cancel, events, steer).await;

        let mut sessions = self.sessions.lock().await;
        if let Some(session) = sessions.get_mut(&session_id) {
            session.cancel = None;
            match &result {
                Ok(outcome) => session.items = outcome.items.clone(),
                Err(_) => {
                    // 失败时至少保留已经写入的用户消息，便于下一轮继续
                }
            }
        }

        match result {
            Ok(_) => Ok(()),
            Err(err) => {
                emit(AgentEventDto::Error {
                    session_id,
                    agent_id: super::config::MAIN_AGENT_ID.to_string(),
                    parent_agent_id: None,
                    message: err.to_string(),
                });
                Err(err)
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
                    input: "hi".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: None,
                    reasoning_enabled: false,
                    reasoning_effort: None,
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
                input: "在吗".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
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
                },
            );
        }

        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: s1_id(),
                    input: "hi".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some("http://127.0.0.1:1".into()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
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
        hub.cancel("missing").await.unwrap();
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
                    input: "hi".into(),
                    provider_id: "unknown".into(),
                    model: "deepseek-flash".into(),
                    base_url: None,
                    reasoning_enabled: false,
                    reasoning_effort: None,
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
                input: "再试".into(),
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(server.uri()),
                reasoning_enabled: false,
                reasoning_effort: None,
            },
            Some("sk-test"),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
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
                        input: "在吗".into(),
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                    },
                    Some("sk-test"),
                    Arc::new(move |event| {
                        events_clone.lock().unwrap().push(event);
                    }),
                )
                .await
        });

        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        hub.cancel("s1").await.unwrap();
        start.await.unwrap().unwrap();

        let got = events.lock().unwrap();
        assert!(got.iter().any(
            |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if *cancelled)
        ));
    }
}
