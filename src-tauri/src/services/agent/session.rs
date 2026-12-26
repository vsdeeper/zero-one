//! 进程内会话：M5 之前不落库，重启即丢。同一 session 同时只允许一个顶层循环。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use reqwest::Client;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::config::AgentConfig;
use super::events::EventSink;
use super::runner::{self, RunContext, SteerEntry, SteerQueue, SteerSource};
use super::steer::new_queue;
use crate::dto::agent::{
    AgentEventDto, AgentStartRequestDto, AgentSteerOutcome, AgentSteerRequestDto,
};
use crate::error::{AppError, AppResult};
use crate::services::llm::{Item, OpenAiChatAdapter};
use crate::services::secrets;
use crate::services::workspace::WorkspaceService;

const DEEPSEEK_DEFAULT_BASE_URL: &str = "https://api.deepseek.com";

struct Session {
    items: Vec<Item>,
    cancel: Option<CancellationToken>,
    steer: SteerQueue,
    /// 当前正在跑的轮次；空闲为 None
    active_turn: Option<u32>,
    /// 已开始启动、尚未登记 active_turn；拉取据此视为忙碌
    starting: bool,
    /// 已登记过的最大轮次；用于丢掉本轮结束后的迟到取消
    last_turn: u32,
    /// 最近一次被取消的轮次；该轮晚到的运行中插话不再开新一轮
    last_cancelled_turn: u32,
    /// start 尚未登记时到达的取消
    pending_cancel_turn: Option<u32>,
    /// start 尚未登记时到达的插话，按目标轮次暂存
    pending_steers: Vec<(u32, SteerEntry)>,
    /// 启动失败或本轮循环失败的轮次；之后迟到的运行中插话不能再进 pending_steers，也不能按空闲路径开新一轮
    failed_start_turn: u32,
    /// 会话绑定的工作区
    workspace_id: Option<String>,
    runtime: Option<RunContext>,
}

fn empty_session() -> Session {
    Session {
        items: Vec::new(),
        cancel: None,
        steer: new_queue(),
        active_turn: None,
        starting: false,
        last_turn: 0,
        last_cancelled_turn: 0,
        pending_cancel_turn: None,
        pending_steers: Vec::new(),
        failed_start_turn: 0,
        workspace_id: None,
        runtime: None,
    }
}

/// 一次模型循环所需的模型与工作区参数
struct TurnParams {
    session_id: String,
    turn_id: u32,
    input: String,
    provider_id: String,
    model: String,
    base_url: Option<String>,
    reasoning_enabled: bool,
    reasoning_effort: Option<String>,
    max_output_tokens: Option<u64>,
    workspace_id: String,
}

impl From<AgentStartRequestDto> for TurnParams {
    fn from(request: AgentStartRequestDto) -> Self {
        Self {
            session_id: request.session_id,
            turn_id: request.turn_id,
            input: request.input,
            provider_id: request.provider_id,
            model: request.model,
            base_url: request.base_url,
            reasoning_enabled: request.reasoning_enabled,
            reasoning_effort: request.reasoning_effort,
            max_output_tokens: request.max_output_tokens,
            workspace_id: request.workspace_id,
        }
    }
}

impl From<&AgentSteerRequestDto> for TurnParams {
    fn from(request: &AgentSteerRequestDto) -> Self {
        Self {
            session_id: request.session_id.clone(),
            turn_id: request.turn_id,
            input: request.input.clone(),
            provider_id: request.provider_id.clone(),
            model: request.model.clone(),
            base_url: request.base_url.clone(),
            reasoning_enabled: request.reasoning_enabled,
            reasoning_effort: request.reasoning_effort.clone(),
            max_output_tokens: request.max_output_tokens,
            workspace_id: request.workspace_id.clone(),
        }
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
            session.last_cancelled_turn = turn_id;
            return Ok(());
        }
        // 正在跑别的轮次，或本轮已经结束：迟到取消不能记到下一轮
        if session.active_turn.is_some() || turn_id <= session.last_turn {
            return Ok(());
        }
        session.pending_cancel_turn = Some(turn_id);
        session.last_cancelled_turn = turn_id;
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

    /// 是否有会话正在跑一轮；拉取换库前用来拒绝打断运行中的循环
    pub async fn is_busy(&self) -> bool {
        let sessions = self.sessions.lock().await;
        sessions
            .values()
            .any(|session| session.active_turn.is_some() || session.starting)
    }

    /// 启动登记前先标忙碌，避免与拉取关池抢窗口
    async fn begin_starting(&self, session_id: &str) -> AppResult<()> {
        let mut sessions = self.sessions.lock().await;
        let session = sessions
            .entry(session_id.to_string())
            .or_insert_with(empty_session);
        if session.cancel.is_some() || session.starting {
            return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
        }
        session.starting = true;
        Ok(())
    }

    /// 启动尚未登记成功时清掉忙碌标记
    async fn end_starting(&self, session_id: &str) {
        let mut sessions = self.sessions.lock().await;
        if let Some(session) = sessions.get_mut(session_id) {
            if session.cancel.is_none() {
                session.starting = false;
            }
        }
    }

    /// 启动在登记前失败时，丢弃早于登记到达的插话并通知前端未生效
    async fn discard_pending_steers(
        &self,
        session_id: &str,
        turn_id: u32,
        emit: &Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) {
        let mut sessions = self.sessions.lock().await;
        let session = sessions
            .entry(session_id.to_string())
            .or_insert_with(empty_session);
        session.failed_start_turn = turn_id;
        let ids: Vec<String> = session
            .pending_steers
            .iter()
            .filter(|(target, _)| *target == turn_id)
            .map(|(_, entry)| entry.id.clone())
            .collect();
        session
            .pending_steers
            .retain(|(target, _)| *target != turn_id);
        if !ids.is_empty() {
            EventSink::main(session_id.to_string(), emit.clone()).steer_discarded(ids);
        }
    }

    /// 登记后、进入循环前失败：记下失败轮次，先关插话队列，再释放运行占用
    async fn abort_setup_failure(
        &self,
        session_id: &str,
        turn_id: u32,
        steer: &SteerQueue,
        emit: &Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) {
        let pending = {
            let mut sessions = self.sessions.lock().await;
            let pending = steer.lock().await.close_and_discard();
            if let Some(session) = sessions.get_mut(session_id) {
                session.failed_start_turn = turn_id;
                session.cancel = None;
                session.active_turn = None;
                session.starting = false;
                session.runtime = None;
            }
            pending
        };
        EventSink::main(session_id.to_string(), emit.clone())
            .steer_discarded(pending.into_iter().map(|entry| entry.id).collect());
    }

    /// 启动尚未登记时记下界面已展示的提问，供下一轮上下文使用
    async fn remember_unstarted_user_message(&self, session_id: &str, input: String) {
        let mut sessions = self.sessions.lock().await;
        let session = sessions
            .entry(session_id.to_string())
            .or_insert_with(empty_session);
        if session.cancel.is_some() {
            return;
        }
        session.items.push(Item::User { text: input });
    }

    /// 启动一轮对话。`api_key` 仅测试传入；生产路径读凭据库。
    pub async fn start(
        &self,
        http: &Client,
        request: AgentStartRequestDto,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) -> AppResult<()> {
        self.run_turn(http, request.into(), api_key, workspaces, emit, false)
            .await
    }

    /// 执行中插话：循环仍在接收插话时入队；本轮已结束时作为普通用户消息开始新的一轮
    pub async fn steer(
        &self,
        http: &Client,
        request: AgentSteerRequestDto,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) -> AppResult<AgentSteerOutcome> {
        let session_id = request.session_id.trim().to_string();
        let input = request.input.trim().to_string();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        if input.is_empty() {
            return Err(AppError::InvalidArgument("消息不能为空".into()));
        }
        let steer_id = if request.steer_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            request.steer_id.trim().to_string()
        };

        let entry = SteerEntry {
            id: steer_id.clone(),
            text: input.clone(),
            source: SteerSource::User,
        };
        loop {
            {
                let mut sessions = self.sessions.lock().await;
                let running = sessions
                    .get(&session_id)
                    .is_some_and(|session| session.cancel.is_some());
                if running {
                    let session = sessions.get(&session_id).expect("会话已存在");
                    // 当前已是别的轮次：旧轮插话不能写入新一轮队列，也不能等新轮结束后再用旧轮次开跑
                    if session.active_turn != Some(request.turn_id) {
                        if request.expect_running
                            && request.turn_id != 0
                            && (session.last_cancelled_turn == request.turn_id
                                || request.turn_id <= session.last_turn)
                        {
                            EventSink::main(session_id.clone(), emit.clone())
                                .steer_discarded(vec![steer_id]);
                            return Ok(AgentSteerOutcome::Queued);
                        }
                        // 非运行中插话仍等当前轮释放，再按空闲路径决定是否开新一轮
                    } else {
                        let mut queue = session.steer.lock().await;
                        if queue.is_accepting() {
                            queue.push(entry);
                            // 仍握着队列再通知：runner 若已把这条抽进当前请求，随后 drain 后的清理会吃掉这次通知
                            if let Some(runtime) = session.runtime.as_ref() {
                                if runtime.allows_steer_interrupt() {
                                    runtime.generation_interrupt.notify_one();
                                }
                            }
                            drop(queue);
                            EventSink::main(session_id.clone(), emit.clone())
                                .steer_queued(steer_id, input);
                            return Ok(AgentSteerOutcome::Queued);
                        }
                        // 循环已停止接收插话但会话尚未释放运行状态，等它结束后再决定丢弃或开新一轮
                    }
                } else {
                    if request.expect_running
                        && sessions.get(&session_id).is_some_and(|session| {
                            session.last_cancelled_turn == request.turn_id && request.turn_id != 0
                        })
                    {
                        EventSink::main(session_id.clone(), emit.clone())
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    // 已登记过更新轮次：过期插话丢弃，避免用旧 turn_id 开轮并把 last_turn 写回去
                    if request.expect_running
                        && sessions
                            .get(&session_id)
                            .is_some_and(|session| request.turn_id < session.last_turn)
                    {
                        EventSink::main(session_id.clone(), emit.clone())
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    // 启动已经失败：迟到的运行中插话不能再暂存，也不能按空闲路径开新一轮
                    if request.expect_running
                        && sessions.get(&session_id).is_some_and(|session| {
                            session.failed_start_turn == request.turn_id && request.turn_id != 0
                        })
                    {
                        EventSink::main(session_id.clone(), emit.clone())
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    let not_started = match sessions.get(&session_id) {
                        Some(session) => request.turn_id > session.last_turn,
                        None => true,
                    };
                    if request.expect_running && not_started {
                        let session = sessions
                            .entry(session_id.clone())
                            .or_insert_with(empty_session);
                        session.pending_steers.push((request.turn_id, entry));
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        self.run_turn(
            http,
            TurnParams::from(&request),
            api_key,
            workspaces,
            emit,
            true,
        )
        .await?;
        Ok(AgentSteerOutcome::Started)
    }

    async fn run_turn(
        &self,
        http: &Client,
        request: TurnParams,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        new_round_from_steer: bool,
    ) -> AppResult<()> {
        let session_id = request.session_id.trim().to_string();
        let mut turn_id = request.turn_id;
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
            self.discard_pending_steers(&session_id, turn_id, &emit)
                .await;
            return Err(AppError::InvalidArgument("消息不能为空".into()));
        }
        if provider_id.is_empty() {
            self.discard_pending_steers(&session_id, turn_id, &emit)
                .await;
            return Err(AppError::InvalidArgument("供应商 id 不能为空".into()));
        }
        if model.is_empty() {
            self.discard_pending_steers(&session_id, turn_id, &emit)
                .await;
            return Err(AppError::InvalidArgument("模型不能为空".into()));
        }
        self.begin_starting(&session_id).await?;
        if workspaces.is_replacing() {
            self.end_starting(&session_id).await;
            self.discard_pending_steers(&session_id, turn_id, &emit)
                .await;
            return Err(AppError::Sync(
                crate::db::manager::SWAP_IN_PROGRESS_MESSAGE.to_string(),
            ));
        }
        let workspace_root: PathBuf =
            match workspaces.require_available(&request.workspace_id).await {
                Ok(root) => root,
                Err(err) => {
                    self.end_starting(&session_id).await;
                    self.remember_unstarted_user_message(&session_id, input)
                        .await;
                    self.discard_pending_steers(&session_id, turn_id, &emit)
                        .await;
                    return Err(err);
                }
            };

        let cancel = CancellationToken::new();
        let runtime = RunContext::new(workspace_root.clone());
        let steer;
        {
            let mut sessions = self.sessions.lock().await;
            let session = sessions
                .entry(session_id.clone())
                .or_insert_with(empty_session);
            if session.cancel.is_some() {
                session.starting = false;
                return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
            }
            // 插话开新一轮时请求仍带着已结束的旧轮次，必须换成新轮次，迟到取消才不会误伤
            if new_round_from_steer && turn_id <= session.last_turn {
                turn_id = session.last_turn + 1;
            }
            if turn_id < session.last_turn {
                session.starting = false;
                return Err(AppError::InvalidArgument("轮次已过期".into()));
            }
            // 目标轮次不是本轮的暂存插话不会进入本轮，标记为未生效
            let stale: Vec<String> = session
                .pending_steers
                .iter()
                .filter(|(target, _)| *target != turn_id)
                .map(|(_, entry)| entry.id.clone())
                .collect();
            session
                .pending_steers
                .retain(|(target, _)| *target == turn_id);
            EventSink::main(session_id.clone(), emit.clone()).steer_discarded(stale);
            session.cancel = Some(cancel.clone());
            session.active_turn = Some(turn_id);
            session.starting = false;
            session.last_turn = turn_id;
            if session.pending_cancel_turn == Some(turn_id) {
                cancel.cancel();
                session.last_cancelled_turn = turn_id;
            }
            session.pending_cancel_turn = None;
            if session.failed_start_turn == turn_id {
                session.failed_start_turn = 0;
            }
            session.workspace_id = Some(request.workspace_id.trim().to_string());
            session.runtime = Some(runtime.clone());
            steer = session.steer.clone();
            {
                let mut queue = steer.lock().await;
                queue.open();
                let pending = std::mem::take(&mut session.pending_steers);
                for (target_turn, entry) in pending {
                    if target_turn == turn_id {
                        queue.push(entry);
                    }
                }
            }
            // 先写入用户消息：后续读密钥或解析地址失败时，界面上的提问仍能进入下一轮上下文
            session.items.push(Item::User { text: input });
        }
        if new_round_from_steer {
            EventSink::main(session_id.clone(), emit.clone()).turn_started(turn_id);
        }

        let secret = match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(key) => key.to_string(),
            None => match secrets::get_provider_secret(&provider_id) {
                Ok(key) => key,
                Err(err) => {
                    self.abort_setup_failure(&session_id, turn_id, &steer, &emit)
                        .await;
                    return Err(err);
                }
            },
        };
        let base_url = match resolve_base_url(&provider_id, request.base_url.as_deref()) {
            Ok(url) => url,
            Err(err) => {
                self.abort_setup_failure(&session_id, turn_id, &steer, &emit)
                    .await;
                return Err(err);
            }
        };

        let history = {
            let sessions = self.sessions.lock().await;
            let Some(session) = sessions.get(&session_id) else {
                drop(sessions);
                self.abort_setup_failure(&session_id, turn_id, &steer, &emit)
                    .await;
                return Err(AppError::InvalidArgument("会话不存在".into()));
            };
            session.items.clone()
        };

        let adapter = Arc::new(OpenAiChatAdapter::new(http.clone(), base_url, secret));
        let mut config = AgentConfig::main_agent(
            provider_id,
            model,
            request.reasoning_enabled,
            request.reasoning_effort.clone(),
            &workspace_root,
        );
        config.max_output_tokens = request.max_output_tokens.filter(|value| *value > 0);
        let events = EventSink::main(session_id.clone(), emit.clone());
        let result = runner::run(
            config,
            history,
            adapter,
            cancel,
            events.clone(),
            steer.clone(),
            runtime,
        )
        .await;
        let leftover = {
            let mut sessions = self.sessions.lock().await;
            let leftover = steer.lock().await.close_and_discard();
            if let Some(session) = sessions.get_mut(&session_id) {
                session.cancel = None;
                session.active_turn = None;
                session.starting = false;
                session.runtime = None;
                match &result {
                    Ok(outcome) => {
                        session.items = outcome.items.clone();
                        if outcome.cancelled {
                            session.last_cancelled_turn = turn_id;
                        }
                    }
                    Err(failure) => {
                        session.items = failure.items.clone();
                        // 流失败、长度截断等循环错误与取消一样：迟到的运行中插话不能按空闲路径开新一轮
                        session.failed_start_turn = turn_id;
                    }
                }
            }
            leftover
        };
        events.steer_discarded(leftover.into_iter().map(|entry| entry.id).collect());

        match result {
            Ok(outcome) => {
                events.turn_finished(outcome.cancelled);
                Ok(())
            }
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
            "暂不支持供应商 {provider_id}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::OnceLock;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    struct TestWorkspace {
        _dir: tempfile::TempDir,
        user_dir: PathBuf,
        service: WorkspaceService,
        id: String,
    }

    fn open_test_workspaces(root: &std::path::Path) -> WorkspaceService {
        let app_dir = root.join("app");
        let user_dir = root.join("user");
        std::fs::create_dir_all(&app_dir).unwrap();
        let paths = crate::db::paths::resolve_paths(&app_dir, &user_dir).unwrap();
        WorkspaceService::new(
            crate::db::manager::DbManager::new(paths.target.clone()),
            paths,
        )
    }

    fn test_workspace() -> &'static TestWorkspace {
        static WORKSPACE: OnceLock<TestWorkspace> = OnceLock::new();
        WORKSPACE.get_or_init(|| {
            let dir = tempfile::tempdir().unwrap();
            let service = open_test_workspaces(dir.path());
            let id = std::thread::spawn({
                let dir_path = dir.path().to_path_buf();
                move || {
                    let service = open_test_workspaces(&dir_path);
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .unwrap();
                    runtime.block_on(service.list()).unwrap()[0].id.clone()
                }
            })
            .join()
            .unwrap();
            TestWorkspace {
                user_dir: dir.path().join("user"),
                _dir: dir,
                service,
                id,
            }
        })
    }

    fn test_workspaces() -> &'static WorkspaceService {
        &test_workspace().service
    }

    fn test_workspace_id() -> String {
        test_workspace().id.clone()
    }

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
                    workspace_id: test_workspace_id(),
                },
                Some("sk-test"),
                test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                    cancel: Some(CancellationToken::new()),
                    active_turn: Some(1),
                    last_turn: 1,
                    last_cancelled_turn: 0,
                    ..empty_session()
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
                    workspace_id: test_workspace_id(),
                },
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(err, AppError::InvalidArgument(ref msg) if msg.contains("已有任务在运行"))
        );
        assert!(hub.is_busy().await);
    }

    #[tokio::test]
    async fn idle_hub_is_not_busy() {
        let hub = AgentHub::new();
        assert!(!hub.is_busy().await);
    }

    #[tokio::test]
    async fn rejects_start_while_pulling() {
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        workspaces.list().await.unwrap();
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        workspaces.db().begin_swap();

        let hub = AgentHub::new();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "hi".into(),
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some("http://127.0.0.1:1".into()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                    workspace_id,
                },
                Some("sk-test"),
                &workspaces,
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("正在拉取"));
        assert!(!hub.is_busy().await);
        workspaces.db().end_swap();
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
                    workspace_id: test_workspace_id(),
                },
                Some("sk-test"),
                test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
    }

    fn request_body(request: &wiremock::Request) -> String {
        String::from_utf8_lossy(&request.body).into_owned()
    }

    fn request_messages(request: &wiremock::Request) -> Vec<serde_json::Value> {
        let body: serde_json::Value = serde_json::from_str(&request_body(request)).unwrap();
        body["messages"].as_array().unwrap().clone()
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                    workspace_id: test_workspace_id(),
                },
                Some("sk-test"),
                test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                    workspace_id: test_workspace_id(),
                },
                Some("sk-test"),
                test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                        workspace_id: test_workspace_id(),
                    },
                    Some("sk-test"),
                    test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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

    fn tool_calls_sse(calls: &[(&str, &str, &str)]) -> String {
        let calls: Vec<_> = calls
            .iter()
            .enumerate()
            .map(|(index, (id, name, args))| {
                serde_json::json!({
                    "index": index,
                    "id": id,
                    "function": { "name": name, "arguments": args }
                })
            })
            .collect();
        let chunk = serde_json::json!({
            "choices": [{ "delta": { "tool_calls": calls }, "finish_reason": "tool_calls" }]
        });
        format!("data: {chunk}\n\ndata: [DONE]\n\n")
    }

    fn start_request(session: &str, turn: u32, input: &str, base: &str) -> AgentStartRequestDto {
        AgentStartRequestDto {
            session_id: session.into(),
            turn_id: turn,
            input: input.into(),
            provider_id: "deepseek".into(),
            model: "deepseek-flash".into(),
            base_url: Some(base.into()),
            reasoning_enabled: false,
            reasoning_effort: None,
            max_output_tokens: None,
            workspace_id: test_workspace_id(),
        }
    }

    fn steer_request(
        session: &str,
        id: &str,
        turn: u32,
        input: &str,
        base: &str,
    ) -> AgentSteerRequestDto {
        AgentSteerRequestDto {
            session_id: session.into(),
            steer_id: id.into(),
            turn_id: turn,
            input: input.into(),
            provider_id: "deepseek".into(),
            model: "deepseek-flash".into(),
            base_url: Some(base.into()),
            reasoning_enabled: false,
            reasoning_effort: None,
            max_output_tokens: None,
            workspace_id: test_workspace_id(),
            expect_running: true,
        }
    }

    async fn mount_once(server: &MockServer, body: String, delay_ms: u64) {
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_delay(std::time::Duration::from_millis(delay_ms))
                    .set_body_string(body),
            )
            .up_to_n_times(1)
            .mount(server)
            .await;
    }

    fn default_workspace_file(name: &str, content: &str) {
        let root = default_workspace_root();
        std::fs::write(root.join(name), content).unwrap();
    }

    fn default_workspace_root() -> PathBuf {
        test_workspace().user_dir.join("workspaces").join("default")
    }

    #[tokio::test]
    async fn workspace_change_puts_current_path_before_latest_user_message() {
        let app = tempfile::tempdir().unwrap();
        let projects = tempfile::tempdir().unwrap();
        let first_dir = projects.path().join("zero-one");
        let moved_dir = projects.path().join("moved-project");
        std::fs::create_dir(&first_dir).unwrap();
        std::fs::create_dir(&moved_dir).unwrap();
        let workspaces = open_test_workspaces(app.path());
        let default_id = workspaces.list().await.unwrap()[0].id.clone();
        let project = workspaces.add(first_dir.to_str().unwrap()).await.unwrap();

        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"当前工作区根路径是默认目录\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n",
                    ),
            )
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        let mut first = start_request("workspace-change", 1, "当前在哪个目录", &server.uri());
        first.workspace_id = default_id;
        hub.start(
            &Client::new(),
            first,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let mut second = start_request("workspace-change", 2, "当前在哪个目录", &server.uri());
        second.workspace_id = project.id.clone();
        hub.start(
            &Client::new(),
            second,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        workspaces
            .relocate(&project.id, moved_dir.to_str().unwrap())
            .await
            .unwrap();
        let mut third = start_request("workspace-change", 3, "当前在哪个目录", &server.uri());
        third.workspace_id = project.id.clone();
        hub.start(
            &Client::new(),
            third,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let mut fourth = start_request("workspace-change", 4, "还在哪个目录", &server.uri());
        fourth.workspace_id = project.id.clone();
        hub.start(
            &Client::new(),
            fourth,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 4);
        let first_messages = request_messages(&requests[0]);
        let second_messages = request_messages(&requests[1]);
        let third_messages = request_messages(&requests[2]);
        let fourth_messages = request_messages(&requests[3]);
        assert_eq!(
            &second_messages[..first_messages.len()],
            first_messages.as_slice()
        );
        assert_eq!(
            &third_messages[..second_messages.len()],
            second_messages.as_slice()
        );
        assert_eq!(
            &fourth_messages[..third_messages.len()],
            third_messages.as_slice()
        );

        let contexts: Vec<usize> = third_messages
            .iter()
            .enumerate()
            .filter(|(_, message)| {
                message["content"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("<workspace-context>"))
            })
            .map(|(index, _)| index)
            .collect();
        assert_eq!(contexts.len(), 3);
        let context_index = *contexts.last().unwrap();
        let context = third_messages[context_index]["content"].as_str().unwrap();
        assert!(context.contains("moved-project"));
        assert_eq!(third_messages[context_index + 1]["role"], "user");
        assert_eq!(
            third_messages[context_index + 1]["content"],
            "当前在哪个目录"
        );
        assert_eq!(context_index + 2, third_messages.len());
        assert!(third_messages[contexts[0]]["content"]
            .as_str()
            .unwrap()
            .contains("default"));
        assert!(third_messages[contexts[1]]["content"]
            .as_str()
            .unwrap()
            .contains("zero-one"));

        let system = third_messages[0]["content"].as_str().unwrap();
        assert!(!system.contains("moved-project"));
        assert!(!system.contains("zero-one"));

        let fourth_contexts = fourth_messages
            .iter()
            .filter(|message| {
                message["content"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("<workspace-context>"))
            })
            .count();
        assert_eq!(fourth_contexts, 3);
    }

    #[tokio::test]
    async fn executes_tool_batch_and_returns_results_to_next_model_call() {
        default_workspace_file("note.txt", "第一行\n需要的内容\n");
        let server = MockServer::start().await;
        mount_once(
            &server,
            tool_calls_sse(&[
                ("c1", "read_file", r#"{"path":"note.txt"}"#),
                ("c2", "grep", r#"{"pattern":"需要"}"#),
                ("c3", "read_file", r#"{"path":"missing.txt"}"#),
                ("c4", "no_such_tool", "{}"),
            ]),
            0,
        )
        .await;
        mount_once(&server, sse_hello(), 0).await;

        let hub = AgentHub::new();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start(
            &Client::new(),
            start_request("tools", 1, "看看 note", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let first = request_body(&requests[0]);
        assert!(first.contains("\"name\":\"read_file\""));
        assert!(first.contains("\"name\":\"grep\""));
        assert!(first.contains("当前工作区根路径"));
        let second: serde_json::Value = serde_json::from_str(&request_body(&requests[1])).unwrap();
        let tool_messages: Vec<_> = second["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "tool")
            .collect();
        let ids: Vec<_> = tool_messages
            .iter()
            .map(|message| message["tool_call_id"].as_str().unwrap())
            .collect();
        assert_eq!(ids, vec!["c1", "c2", "c3", "c4"]);
        assert!(tool_messages[0]["content"]
            .as_str()
            .unwrap()
            .contains("需要的内容"));
        assert!(tool_messages[2]["content"]
            .as_str()
            .unwrap()
            .contains("不存在"));
        assert!(tool_messages[3]["content"]
            .as_str()
            .unwrap()
            .contains("未知工具"));

        let got = events.lock().unwrap();
        let kinds: Vec<String> = got
            .iter()
            .filter_map(|event| match event {
                AgentEventDto::ToolStarted {
                    call_id, agent_id, ..
                } => {
                    assert_eq!(agent_id, "main");
                    Some(format!("start:{call_id}"))
                }
                AgentEventDto::ToolFinished {
                    call_id, is_error, ..
                } => Some(format!("finish:{call_id}:{is_error}")),
                AgentEventDto::TextDelta { text, .. } => Some(format!("text:{text}")),
                _ => None,
            })
            .collect();
        for id in ["c1", "c2", "c3", "c4"] {
            assert!(kinds.contains(&format!("start:{id}")));
        }
        assert!(kinds.contains(&"finish:c1:false".to_string()));
        assert!(kinds.contains(&"finish:c3:true".to_string()));
        assert!(kinds.contains(&"finish:c4:true".to_string()));
        let last_finish = kinds
            .iter()
            .rposition(|kind| kind.starts_with("finish:"))
            .unwrap();
        let text = kinds.iter().position(|kind| kind == "text:你好").unwrap();
        assert!(last_finish < text);
    }

    #[tokio::test]
    async fn stops_at_turn_limit_and_pairs_pending_tool_calls() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(tool_calls_sse(&[("loop", "list_dir", "{}")])),
            )
            .mount(&server)
            .await;
        let hub = AgentHub::new();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start(
            &Client::new(),
            start_request("limit", 1, "一直查", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            super::super::config::MAIN_MAX_TURNS as usize
        );
        assert!(events
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AgentEventDto::LimitReached { .. })));
        let sessions = hub.sessions.lock().await;
        let items = &sessions.get("limit").unwrap().items;
        let calls = items
            .iter()
            .filter(|item| matches!(item, Item::ToolCall { .. }))
            .count();
        let results = items
            .iter()
            .filter(|item| matches!(item, Item::ToolResult { .. }))
            .count();
        assert_eq!(calls, results);
        assert!(items.iter().any(|item| matches!(
            item,
            Item::ToolResult { output, .. } if output.contains("已达轮数上限")
        )));
    }

    #[tokio::test]
    async fn steer_during_generation_interrupts_and_injects() {
        let server = MockServer::start().await;
        mount_once(
            &server,
            "data: {\"choices\":[{\"delta\":{\"content\":\"先答\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into(),
            800,
        )
        .await;
        mount_once(&server, sse_hello(), 0).await;

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("steer", 1, "问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if !server.received_requests().await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("steer", "st1", 1, "补充一句", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        start.await.unwrap().unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        assert!(request_body(&requests[1]).contains("补充一句"));
        let got = events.lock().unwrap();
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::SteerInjected { steer_ids, .. } if steer_ids == &vec!["st1".to_string()]
        )));
        assert_eq!(
            got.iter()
                .filter(|event| matches!(event, AgentEventDto::TurnFinished { .. }))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn steer_after_turn_finished_starts_new_turn() {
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
            start_request("after", 1, "问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let outcome = hub
            .steer(
                &Client::new(),
                AgentSteerRequestDto {
                    expect_running: false,
                    ..steer_request("after", "st2", 2, "结束后再问", &server.uri())
                },
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Started);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::TextDelta { text, .. } if text == "你好"
        )));
        let requests = server.received_requests().await.unwrap();
        assert!(request_body(&requests[1]).contains("结束后再问"));
    }

    #[tokio::test]
    async fn late_cancel_of_finished_turn_does_not_stop_steer_started_turn() {
        let server = MockServer::start().await;
        mount_once(&server, sse_hello(), 0).await;
        mount_once(&server, sse_hello(), 800).await;

        let hub = Arc::new(AgentHub::new());
        hub.start(
            &Client::new(),
            start_request("steer-cancel", 1, "先问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let steer_hub = hub.clone();
        let uri = server.uri();
        let steer = tokio::spawn(async move {
            steer_hub
                .steer(
                    &Client::new(),
                    steer_request("steer-cancel", "st-new", 1, "结束后再问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if server.received_requests().await.unwrap().len() >= 2 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        hub.cancel("steer-cancel", 1).await.unwrap();
        let outcome = steer.await.unwrap().unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Started);

        {
            let got = events.lock().unwrap();
            assert!(got.iter().any(|event| matches!(
                event,
                AgentEventDto::TurnStarted { turn_id, .. } if *turn_id == 2
            )));
            assert!(got.iter().any(
                |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if !cancelled)
            ));
            assert!(got.iter().any(|event| matches!(
                event,
                AgentEventDto::TextDelta { text, .. } if text == "你好"
            )));
        }

        let sessions = hub.sessions.lock().await;
        assert_eq!(sessions.get("steer-cancel").unwrap().last_turn, 2);
    }

    #[tokio::test]
    async fn cancelled_turn_discards_uninjected_steer() {
        let server = MockServer::start().await;
        mount_once(&server, sse_hello(), 800).await;
        mount_once(&server, sse_hello(), 0).await;
        mount_once(&server, sse_hello(), 0).await;
        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("cancel-steer", 1, "问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if !server.received_requests().await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        hub.steer(
            &Client::new(),
            steer_request("cancel-steer", "st3", 1, "不要带入", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.cancel("cancel-steer", 1).await.unwrap();
        start.await.unwrap().unwrap();

        hub.start(
            &Client::new(),
            start_request("cancel-steer", 2, "下一轮", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        let requests = server.received_requests().await.unwrap();
        let last = request_body(requests.last().unwrap());
        assert!(last.contains("下一轮"));
        assert!(!last.contains("不要带入"));
        let discarded_or_cancelled = events.lock().unwrap().iter().any(|event| {
            matches!(
                event,
                AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st3".to_string())
            ) || matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if *cancelled)
        });
        assert!(discarded_or_cancelled);
    }

    #[tokio::test]
    async fn steer_after_cancelled_turn_is_discarded() {
        let server = MockServer::start().await;
        mount_once(&server, sse_hello(), 800).await;
        mount_once(&server, sse_hello(), 0).await;
        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("late-steer", 1, "问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if !server.received_requests().await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        hub.cancel("late-steer", 1).await.unwrap();
        start.await.unwrap().unwrap();

        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("late-steer", "st-late", 1, "取消后才到", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new({
                    let events = events.clone();
                    move |event| events.lock().unwrap().push(event)
                }),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-late".to_string())
        )));
    }

    #[tokio::test]
    async fn cancelled_steer_does_not_enter_next_turn() {
        let server = MockServer::start().await;
        mount_once(&server, sse_hello(), 800).await;
        mount_once(&server, sse_hello(), 800).await;
        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("next-turn-steer", 1, "问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if !server.received_requests().await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        hub.cancel("next-turn-steer", 1).await.unwrap();
        start.await.unwrap().unwrap();

        let events_clone = events.clone();
        let second_hub = hub.clone();
        let uri = server.uri();
        let second = tokio::spawn(async move {
            second_hub
                .start(
                    &Client::new(),
                    start_request("next-turn-steer", 2, "下一轮", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if server.received_requests().await.unwrap().len() >= 2 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("next-turn-steer", "st-next", 1, "不要带入", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new({
                    let events = events.clone();
                    move |event| events.lock().unwrap().push(event)
                }),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        second.await.unwrap().unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let last = request_body(requests.last().unwrap());
        assert!(last.contains("下一轮"));
        assert!(!last.contains("不要带入"));
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-next".to_string())
        )));
    }

    #[tokio::test]
    async fn late_steer_of_finished_turn_does_not_start_after_newer_turn() {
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
            start_request("stale-steer", 1, "第一问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            start_request("stale-steer", 2, "第二问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("stale-steer", "st-stale", 1, "不要带入", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-stale".to_string())
        )));

        hub.start(
            &Client::new(),
            start_request("stale-steer", 3, "第三问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        let requests = server.received_requests().await.unwrap();
        let last = request_body(requests.last().unwrap());
        assert!(last.contains("第三问"));
        assert!(!last.contains("不要带入"));
        let sessions = hub.sessions.lock().await;
        assert_eq!(sessions.get("stale-steer").unwrap().last_turn, 3);
    }

    #[tokio::test]
    async fn late_steer_does_not_wait_for_newer_turn_to_finish() {
        let server = MockServer::start().await;
        mount_once(&server, sse_hello(), 0).await;
        mount_once(&server, sse_hello(), 800).await;

        let hub = Arc::new(AgentHub::new());
        hub.start(
            &Client::new(),
            start_request("stale-wait", 1, "第一问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let start_hub = hub.clone();
        let uri = server.uri();
        let second = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("stale-wait", 2, "第二问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(|_| {}),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if server.received_requests().await.unwrap().len() >= 2 {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let outcome = tokio::time::timeout(
            std::time::Duration::from_millis(300),
            hub.steer(
                &Client::new(),
                steer_request("stale-wait", "st-wait", 1, "不要带入", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new({
                    let events = events.clone();
                    move |event| events.lock().unwrap().push(event)
                }),
            ),
        )
        .await
        .expect("过期插话应立即丢弃，不能等新轮结束")
        .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-wait".to_string())
        )));
        second.await.unwrap().unwrap();
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn steer_before_start_registers_is_injected() {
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
        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("before-start", "st-early", 1, "先补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);

        hub.start(
            &Client::new(),
            start_request("before-start", 1, "问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        assert!(request_body(&requests[0]).contains("先补充"));
    }

    #[tokio::test]
    async fn late_steer_after_failed_start_before_register_is_discarded() {
        let hub = AgentHub::new();
        let mut request = start_request("fail-before", 1, "问", "http://127.0.0.1:1");
        request.workspace_id = "missing".into();
        hub.start(
            &Client::new(),
            request,
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap_err();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let outcome = hub
            .steer(
                &Client::new(),
                steer_request(
                    "fail-before",
                    "st-late",
                    1,
                    "迟到补充",
                    "http://127.0.0.1:1",
                ),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-late".to_string())
        )));
        let sessions = hub.sessions.lock().await;
        assert!(sessions
            .get("fail-before")
            .is_some_and(|session| session.pending_steers.is_empty()));
    }

    #[tokio::test]
    async fn late_steer_after_failed_start_after_register_is_discarded() {
        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                session_id: "fail-after".into(),
                turn_id: 1,
                input: "问".into(),
                provider_id: "unknown".into(),
                model: "deepseek-flash".into(),
                base_url: None,
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
                workspace_id: test_workspace_id(),
            },
            Some("sk-test"),
            test_workspaces(),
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

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("fail-after", "st-late", 1, "迟到补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-late".to_string())
        )));
        let sessions = hub.sessions.lock().await;
        assert_eq!(sessions.get("fail-after").unwrap().last_turn, 1);
        assert_eq!(sessions.get("fail-after").unwrap().failed_start_turn, 1);
    }

    #[tokio::test]
    async fn late_steer_after_loop_failure_is_discarded() {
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
            .mount(&server)
            .await;

        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            start_request("fail-loop", 1, "问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap_err();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let outcome = hub
            .steer(
                &Client::new(),
                steer_request("fail-loop", "st-late", 1, "迟到补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Queued);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-late".to_string())
        )));
        let sessions = hub.sessions.lock().await;
        assert_eq!(sessions.get("fail-loop").unwrap().last_turn, 1);
        assert_eq!(sessions.get("fail-loop").unwrap().failed_start_turn, 1);
    }

    #[tokio::test]
    async fn unavailable_or_unknown_workspace_rejects_start() {
        let hub = AgentHub::new();
        let mut request = start_request("ws", 1, "先问一句", "http://127.0.0.1:1");
        request.workspace_id = "missing".into();
        let err = hub
            .start(
                &Client::new(),
                request,
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("工作区不存在"));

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
            start_request("ws", 2, "再试", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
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
    async fn failed_start_closes_steer_queue_before_releasing_slot() {
        let hub = Arc::new(AgentHub::new());
        let queue = {
            let mut sessions = hub.sessions.lock().await;
            let session = sessions
                .entry("fail-order".into())
                .or_insert_with(empty_session);
            session.steer.clone()
        };

        // 先卡住队列，等启动停在 open；再让接手任务排进等待队列，打开后由它握住，失败收尾便停在关队列
        let gate = queue.clone().lock_owned().await;
        let start_hub = hub.clone();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    AgentStartRequestDto {
                        session_id: "fail-order".into(),
                        turn_id: 1,
                        input: "hi".into(),
                        provider_id: "unknown".into(),
                        model: "deepseek-flash".into(),
                        base_url: None,
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                        workspace_id: test_workspace_id(),
                    },
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(|_| {}),
                )
                .await
        });

        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if hub.sessions.try_lock().is_err() {
                    break;
                }
                if start.is_finished() {
                    panic!("启动未在插话队列上等待");
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("启动应在登记时等待插话队列");

        let grab_queue = queue.clone();
        let grab = tokio::spawn(async move {
            loop {
                let guard = grab_queue.clone().lock_owned().await;
                if guard.is_accepting() {
                    return guard;
                }
            }
        });
        tokio::task::yield_now().await;
        drop(gate);

        let held = tokio::time::timeout(std::time::Duration::from_secs(2), grab)
            .await
            .expect("应在队列打开后重新握住")
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if hub.sessions.try_lock().is_err() && !start.is_finished() {
                    break;
                }
                if start.is_finished() {
                    panic!("失败收尾未在会话锁上等待队列");
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("失败收尾应先持有会话锁再等待插话队列");
        drop(held);
        assert!(start.await.unwrap().is_err());
        let sessions = hub.sessions.lock().await;
        assert!(sessions
            .get("fail-order")
            .is_some_and(|session| session.cancel.is_none()));
    }

    #[tokio::test]
    async fn steer_during_turn_cleanup_does_not_deadlock() {
        let server = MockServer::start().await;
        mount_once(&server, sse_hello(), 200).await;
        mount_once(&server, sse_hello(), 0).await;

        let hub = Arc::new(AgentHub::new());
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("deadlock", 1, "问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(|_| {}),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if !server.received_requests().await.unwrap().is_empty() {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();

        let queue = {
            let sessions = hub.sessions.lock().await;
            sessions.get("deadlock").unwrap().steer.clone()
        };
        let held = queue.lock_owned().await;
        let steer_hub = hub.clone();
        let steer_uri = server.uri();
        let steer = tokio::spawn(async move {
            steer_hub
                .steer(
                    &Client::new(),
                    steer_request("deadlock", "st-lock", 1, "补充", &steer_uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(|_| {}),
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if hub.sessions.try_lock().is_err() {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("插话应先拿到会话锁再等待队列");

        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        drop(held);

        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            start.await.unwrap().unwrap();
            let _ = steer.await.unwrap();
        })
        .await
        .expect("收尾与插话重叠时不能互相等待卡死");
    }

    #[tokio::test]
    async fn start_immediately_after_turn_finished_succeeds() {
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

        let hub = Arc::new(AgentHub::new());
        let finished = Arc::new(tokio::sync::Notify::new());
        let finished_clone = finished.clone();
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("finish-slot", 1, "第一问", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| {
                        if matches!(event, AgentEventDto::TurnFinished { .. }) {
                            finished_clone.notify_one();
                        }
                    }),
                )
                .await
        });

        tokio::time::timeout(std::time::Duration::from_secs(2), finished.notified())
            .await
            .expect("应收到本轮结束事件");
        hub.start(
            &Client::new(),
            start_request("finish-slot", 2, "第二问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .expect("结束事件发出时会话占用应已释放");
        start.await.unwrap().unwrap();
    }
}
