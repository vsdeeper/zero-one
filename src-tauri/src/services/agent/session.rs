//! 进程内会话：M5 之前不落库，重启即丢。同一 agent 同时只允许一个顶层循环。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use reqwest::Client;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use super::config::{AgentConfig, MAIN_AGENT_ID};
use super::events::EventSink;
use super::interaction::InteractionBroker;
use super::outside::OutsideAccess;
use super::paths::AgentPaths;
use super::plan::{self, PlanRecord, SharedPlan};
use super::runner::{self, RunContext, SteerEntry, SteerQueue, SteerSource};
use super::tools::{PlanContext, PlanTurnState, ReadState};
use crate::dto::agent::{
    AgentEventDto, AgentExecutePlanRequestDto, AgentModelParamsDto, AgentStartRequestDto,
    AgentSteerOutcome, AgentSteerRequestDto, ApprovalDecision, PlanDetailDto, PlanDto, PlanStatus,
    QuestionAnswerDto, RunMode,
};
use crate::error::{AppError, AppResult};
use crate::services::llm::{Item, OpenAiChatAdapter};
use crate::services::providers::resolve_base_url;
use crate::services::secrets;
use crate::services::workspace::WorkspaceService;

/// 一个 agent 的对话历史与运行状态。M2～M6 每个会话只登记主 agent，M7 起同一会话按 agent_id 登记多个，
/// 取消、插话与轮次判断都只作用于各自的登记。
#[derive(Default)]
struct AgentSlot {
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
    runtime: Option<RunContext>,
    mode: RunMode,
    /// 按工作区记录本 agent 读过的文件，写前校验用
    read_states: HashMap<String, Arc<ReadState>>,
    interaction: Arc<InteractionBroker>,
    outside: Option<Arc<OutsideAccess>>,
}

/// 会话：工作区与当前计划按会话共享，运行状态按 agent 分开登记
#[derive(Default)]
struct Session {
    /// 会话绑定的工作区
    workspace_id: Option<String>,
    current_plan_ids: HashMap<String, String>,
    agents: HashMap<String, AgentSlot>,
}

impl Session {
    fn main(&self) -> Option<&AgentSlot> {
        self.agents.get(MAIN_AGENT_ID)
    }

    fn main_mut(&mut self) -> &mut AgentSlot {
        self.agents.entry(MAIN_AGENT_ID.to_string()).or_default()
    }
}

type Sessions = HashMap<String, Session>;

fn main_slot<'a>(sessions: &'a Sessions, session_id: &str) -> Option<&'a AgentSlot> {
    sessions.get(session_id).and_then(Session::main)
}

fn main_slot_mut<'a>(sessions: &'a mut Sessions, session_id: &str) -> Option<&'a mut AgentSlot> {
    sessions
        .get_mut(session_id)
        .and_then(|session| session.agents.get_mut(MAIN_AGENT_ID))
}

/// 取主 agent 的登记，会话或登记不存在时先建空的
fn ensure_main_slot<'a>(sessions: &'a mut Sessions, session_id: &str) -> &'a mut AgentSlot {
    sessions
        .entry(session_id.to_string())
        .or_default()
        .main_mut()
}

/// 一次模型循环所需的模型与工作区参数
struct TurnParams {
    session_id: String,
    turn_id: u32,
    input: String,
    model_params: AgentModelParamsDto,
    workspace_id: String,
    mode: RunMode,
    explicit_plan_execution: bool,
}

impl From<AgentStartRequestDto> for TurnParams {
    fn from(request: AgentStartRequestDto) -> Self {
        Self {
            session_id: request.session_id,
            turn_id: request.turn_id,
            input: request.input,
            model_params: request.model_params,
            workspace_id: request.workspace_id,
            mode: request.mode,
            explicit_plan_execution: false,
        }
    }
}

impl From<AgentSteerRequestDto> for TurnParams {
    fn from(request: AgentSteerRequestDto) -> Self {
        Self {
            session_id: request.session_id,
            turn_id: request.turn_id,
            input: request.input,
            model_params: request.model_params,
            workspace_id: request.workspace_id,
            mode: request.mode,
            explicit_plan_execution: false,
        }
    }
}

/// 内存会话表，挂在 AppState 上
pub struct AgentHub {
    sessions: Mutex<Sessions>,
    plans: Mutex<HashMap<String, SharedPlan>>,
    paths: AgentPaths,
}

impl AgentHub {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            plans: Mutex::new(HashMap::new()),
            paths: AgentPaths::isolated(),
        }
    }

    pub fn with_paths(mut self, paths: AgentPaths) -> Self {
        self.paths = paths;
        self
    }

    async fn get_plan_record(&self, plan_id: &str) -> Option<SharedPlan> {
        self.plans.lock().await.get(plan_id).cloned()
    }

    async fn create_plan(
        &self,
        session_id: &str,
        workspace_id: &str,
        plans_dir: &std::path::Path,
    ) -> AppResult<(String, PlanContext)> {
        let id = uuid::Uuid::new_v4().to_string();
        let (plans_root, workspace_plans) =
            plan::prepare_workspace_plans_dir(plans_dir, workspace_id).map_err(AppError::Config)?;
        let path = workspace_plans.join(format!("{id}.md"));
        let record = PlanRecord::new(
            id.clone(),
            session_id.to_string(),
            workspace_id.to_string(),
            plans_root,
            path.clone(),
        );
        let mut sessions = self.sessions.lock().await;
        let session = sessions.entry(session_id.to_string()).or_default();
        session
            .current_plan_ids
            .insert(workspace_id.to_string(), id.clone());
        session
            .main_mut()
            .read_states
            .insert(workspace_id.to_string(), Arc::new(ReadState::new()));
        let shared = Arc::new(tokio::sync::Mutex::new(record));
        self.plans.lock().await.insert(id.clone(), shared.clone());
        Ok((
            id,
            PlanContext {
                path,
                record: shared,
            },
        ))
    }

    async fn prepare_turn_plan(
        &self,
        session_id: &str,
        workspace_id: &str,
        mode: RunMode,
        plans_dir: &std::path::Path,
    ) -> AppResult<(Option<PlanContext>, Option<PlanDto>)> {
        let current_id = {
            let sessions = self.sessions.lock().await;
            sessions
                .get(session_id)
                .and_then(|session| session.current_plan_ids.get(workspace_id).cloned())
        };
        if mode == RunMode::Ask {
            let Some(id) = current_id else {
                return Ok((None, None));
            };
            let Some(plan) = self.get_plan_record(&id).await else {
                return Ok((None, None));
            };
            let record = plan.lock().await;
            if record.workspace_id != workspace_id || record.status == PlanStatus::Discarded {
                return Ok((None, None));
            }
            let path = record.body_path.clone();
            drop(record);
            return Ok((Some(PlanContext { path, record: plan }), None));
        }
        if mode == RunMode::Plan {
            if let Some(id) = current_id {
                if let Some(plan) = self.get_plan_record(&id).await {
                    let record = plan.lock().await;
                    let pending =
                        record.status == PlanStatus::Pending && record.workspace_id == workspace_id;
                    drop(record);
                    if pending {
                        let path = plan.lock().await.body_path.clone();
                        return Ok((Some(PlanContext { path, record: plan }), None));
                    }
                }
            }
            let (_, ctx) = self
                .create_plan(session_id, workspace_id, plans_dir)
                .await?;
            return Ok((Some(ctx), None));
        }
        let Some(id) = current_id else {
            return Ok((None, None));
        };
        let Some(plan) = self.get_plan_record(&id).await else {
            return Ok((None, None));
        };
        let (workspace_matches, submitted, status) = {
            let record = plan.lock().await;
            (
                record.workspace_id == workspace_id,
                record.submitted_body.is_some(),
                record.status,
            )
        };
        if !workspace_matches
            || !submitted
            || matches!(status, PlanStatus::Completed | PlanStatus::Discarded)
        {
            return Ok((None, None));
        }
        let path = plan.lock().await.body_path.clone();
        Ok((Some(PlanContext { path, record: plan }), None))
    }

    /// 读取计划元数据与可选正文。会话和计划必须匹配。
    pub async fn get_plan(&self, session_id: &str, plan_id: &str) -> AppResult<PlanDetailDto> {
        let session_id = session_id.trim();
        let plan_id = plan_id.trim();
        if session_id.is_empty() || plan_id.is_empty() {
            return Err(AppError::InvalidArgument(
                "会话 id 和计划 id 不能为空".into(),
            ));
        }
        let plan = self
            .get_plan_record(plan_id)
            .await
            .ok_or_else(|| AppError::InvalidArgument("计划不存在".into()))?;
        let record = plan.lock().await;
        if record.session_id != session_id {
            return Err(AppError::InvalidArgument("计划不属于当前会话".into()));
        }
        let body = plan::read_plan_text(&record).ok();
        Ok(record.detail(body))
    }

    /// 系统程序只能打开当前进程确实登记为计划的文件。
    pub async fn knows_plan_path(&self, path: &str) -> bool {
        let target = std::path::Path::new(path);
        let plans: Vec<SharedPlan> = self.plans.lock().await.values().cloned().collect();
        for plan in plans {
            let body_path = plan.lock().await.body_path.clone();
            if crate::services::workspace::normalize_for_compare(target)
                == crate::services::workspace::normalize_for_compare(&body_path)
            {
                return true;
            }
        }
        false
    }

    /// 移除工作区登记，并清理该工作区的计划状态与本机计划目录。
    /// 先校验计划目录再删登记，校验不过时不移除；登记删除后清理失败只记日志，不阻断移除。
    pub async fn remove_workspace(
        &self,
        workspaces: &WorkspaceService,
        workspace_id: &str,
        plans_dir: &std::path::Path,
    ) -> AppResult<()> {
        let target = self.workspace_plan_cleanup_target(workspace_id, plans_dir)?;
        workspaces.remove(workspace_id).await?;
        if let Err(err) = self.remove_workspace_plans(workspace_id, target).await {
            tracing::warn!("工作区 {workspace_id} 已移除，但清理本机计划目录失败: {err}");
        }
        Ok(())
    }

    /// 校验并返回工作区计划目录的待删除目标，不执行删除。
    fn workspace_plan_cleanup_target(
        &self,
        workspace_id: &str,
        plans_dir: &std::path::Path,
    ) -> AppResult<Option<PathBuf>> {
        plan::workspace_plan_dir_for_removal(plans_dir, workspace_id)
            .map_err(AppError::InvalidArgument)
    }

    /// 工作区登记移除后先清计划状态，再删除此前校验过的本机正文目录。
    async fn remove_workspace_plans(
        &self,
        workspace_id: &str,
        target: Option<PathBuf>,
    ) -> AppResult<()> {
        let candidates: Vec<(String, SharedPlan)> = self
            .plans
            .lock()
            .await
            .iter()
            .map(|(id, plan)| (id.clone(), plan.clone()))
            .collect();
        let mut removed = Vec::new();
        for (id, plan) in candidates {
            if plan.lock().await.workspace_id == workspace_id {
                removed.push(id);
            }
        }
        if !removed.is_empty() {
            let mut plans = self.plans.lock().await;
            for id in &removed {
                plans.remove(id);
            }
        }
        let mut sessions = self.sessions.lock().await;
        for session in sessions.values_mut() {
            session
                .current_plan_ids
                .retain(|workspace, _| workspace != workspace_id);
            for agent in session.agents.values_mut() {
                agent.read_states.remove(workspace_id);
            }
        }
        drop(sessions);
        if let Some(target) = target {
            tokio::fs::remove_dir_all(&target).await.map_err(|err| {
                AppError::Config(format!(
                    "删除工作区计划目录 {} 失败: {err}",
                    target.display()
                ))
            })?;
        }
        Ok(())
    }

    /// 取消指定轮次；启动尚未登记时记下，本轮已结束后的迟到取消忽略
    pub async fn cancel(&self, session_id: &str, turn_id: u32) -> AppResult<()> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        let mut sessions = self.sessions.lock().await;
        let agent = ensure_main_slot(&mut sessions, session_id);
        if agent.active_turn == Some(turn_id) {
            if let Some(cancel) = &agent.cancel {
                cancel.cancel();
            }
            agent.last_cancelled_turn = turn_id;
            return Ok(());
        }
        // 正在跑别的轮次，或本轮已经结束：迟到取消不能记到下一轮
        if agent.active_turn.is_some() || turn_id <= agent.last_turn {
            return Ok(());
        }
        agent.pending_cancel_turn = Some(turn_id);
        agent.last_cancelled_turn = turn_id;
        Ok(())
    }

    /// 用户对挂起审批作出决定
    pub async fn approve(
        &self,
        session_id: &str,
        call_id: &str,
        decision: ApprovalDecision,
    ) -> AppResult<()> {
        let session_id = session_id.trim();
        let call_id = call_id.trim();
        if session_id.is_empty() || call_id.is_empty() {
            return Err(AppError::InvalidArgument(
                "会话 id 和调用 id 不能为空".into(),
            ));
        }
        let interaction = {
            let sessions = self.sessions.lock().await;
            main_slot(&sessions, session_id)
                .map(|agent| agent.interaction.clone())
                .ok_or_else(|| AppError::InvalidArgument("会话不存在".into()))?
        };
        interaction
            .respond_approval(call_id, decision)
            .map_err(AppError::InvalidArgument)
    }

    /// 用户在提问卡上点「继续」提交回答
    pub async fn answer(
        &self,
        session_id: &str,
        call_id: &str,
        answers: Vec<QuestionAnswerDto>,
    ) -> AppResult<()> {
        let session_id = session_id.trim();
        let call_id = call_id.trim();
        if session_id.is_empty() || call_id.is_empty() {
            return Err(AppError::InvalidArgument(
                "会话 id 和调用 id 不能为空".into(),
            ));
        }
        let interaction = {
            let sessions = self.sessions.lock().await;
            main_slot(&sessions, session_id)
                .map(|agent| agent.interaction.clone())
                .ok_or_else(|| AppError::InvalidArgument("会话不存在".into()))?
        };
        interaction
            .respond_answer(call_id, answers)
            .map_err(AppError::InvalidArgument)
    }

    /// 退出应用时打断所有进行中的循环
    pub async fn cancel_all(&self) {
        let sessions = self.sessions.lock().await;
        for agent in sessions
            .values()
            .flat_map(|session| session.agents.values())
        {
            if let Some(cancel) = &agent.cancel {
                cancel.cancel();
            }
            agent.interaction.clear_all();
        }
    }

    /// 是否有 agent 正在跑一轮；拉取换库前用来拒绝打断运行中的循环
    pub async fn is_busy(&self) -> bool {
        let sessions = self.sessions.lock().await;
        sessions
            .values()
            .flat_map(|session| session.agents.values())
            .any(|agent| agent.active_turn.is_some() || agent.starting)
    }

    /// 启动登记前先标忙碌，避免与拉取关池抢窗口
    async fn begin_starting(&self, session_id: &str) -> AppResult<()> {
        let mut sessions = self.sessions.lock().await;
        let agent = ensure_main_slot(&mut sessions, session_id);
        if agent.cancel.is_some() || agent.starting {
            return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
        }
        agent.starting = true;
        Ok(())
    }

    /// 启动尚未登记成功时清掉忙碌标记
    async fn end_starting(&self, session_id: &str) {
        let mut sessions = self.sessions.lock().await;
        if let Some(agent) = main_slot_mut(&mut sessions, session_id) {
            if agent.cancel.is_none() {
                agent.starting = false;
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
        let agent = ensure_main_slot(&mut sessions, session_id);
        agent.failed_start_turn = turn_id;
        let ids: Vec<String> = agent
            .pending_steers
            .iter()
            .filter(|(target, _)| *target == turn_id)
            .map(|(_, entry)| entry.id.clone())
            .collect();
        agent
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
            if let Some(agent) = main_slot_mut(&mut sessions, session_id) {
                agent.failed_start_turn = turn_id;
                agent.cancel = None;
                agent.active_turn = None;
                agent.starting = false;
                agent.runtime = None;
            }
            pending
        };
        EventSink::main(session_id.to_string(), emit.clone())
            .steer_discarded(pending.into_iter().map(|entry| entry.id).collect());
    }

    /// 启动尚未登记时记下界面已展示的提问，供下一轮上下文使用
    async fn remember_unstarted_user_message(&self, session_id: &str, input: String) {
        let mut sessions = self.sessions.lock().await;
        let agent = ensure_main_slot(&mut sessions, session_id);
        if agent.cancel.is_some() {
            return;
        }
        agent.items.push(Item::User { text: input });
    }

    /// 按请求中的运行模式启动一轮对话。`api_key` 仅测试传入；生产路径读凭据库。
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

    /// 执行中插话：循环仍在接收插话时进入原轮次的队列；本轮已结束时作为普通用户消息，
    /// 按请求中的运行模式开始新的一轮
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
                let running =
                    main_slot(&sessions, &session_id).is_some_and(|agent| agent.cancel.is_some());
                if running {
                    let agent = main_slot(&sessions, &session_id).expect("主 agent 已登记");
                    // 当前已是别的轮次：旧轮插话不能写入新一轮队列，也不能等新轮结束后再用旧轮次开跑
                    if agent.active_turn != Some(request.turn_id) {
                        if request.expect_running
                            && request.turn_id != 0
                            && (agent.last_cancelled_turn == request.turn_id
                                || request.turn_id <= agent.last_turn)
                        {
                            EventSink::main(session_id.clone(), emit.clone())
                                .steer_discarded(vec![steer_id]);
                            return Ok(AgentSteerOutcome::Queued);
                        }
                        // 非运行中插话仍等当前轮释放，再按空闲路径决定是否开新一轮
                    } else {
                        let mut queue = agent.steer.lock().await;
                        if queue.is_accepting() {
                            queue.push(entry);
                            // 等待提问时直接消息回复：先发结束提问的插话事件，再唤醒提问工具，保证界面先收到标记
                            let ends_question = agent.interaction.has_pending_question();
                            let waiting_approval = agent.interaction.has_pending_approval();
                            // 仍握着队列再通知：runner 若已把这条抽进当前请求，随后 drain 后的清理会吃掉这次通知
                            if let Some(runtime) = agent.runtime.as_ref() {
                                if runtime.allows_steer_interrupt() {
                                    runtime.generation_interrupt.notify_one();
                                }
                            }
                            drop(queue);
                            EventSink::main(session_id.clone(), emit.clone()).steer_queued(
                                steer_id,
                                input,
                                waiting_approval,
                                ends_question,
                            );
                            if ends_question {
                                agent.interaction.end_question_by_message();
                            }
                            return Ok(AgentSteerOutcome::Queued);
                        }
                        // 循环已停止接收插话但会话尚未释放运行状态，等它结束后再决定丢弃或开新一轮
                    }
                } else {
                    let agent = main_slot(&sessions, &session_id);
                    if request.expect_running
                        && agent.is_some_and(|agent| {
                            agent.last_cancelled_turn == request.turn_id && request.turn_id != 0
                        })
                    {
                        EventSink::main(session_id.clone(), emit.clone())
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    // 已登记过更新轮次：过期插话丢弃，避免用旧 turn_id 开轮并把 last_turn 写回去
                    if request.expect_running
                        && agent.is_some_and(|agent| request.turn_id < agent.last_turn)
                    {
                        EventSink::main(session_id.clone(), emit.clone())
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    // 启动已经失败：迟到的运行中插话不能再暂存，也不能按空闲路径开新一轮
                    if request.expect_running
                        && agent.is_some_and(|agent| {
                            agent.failed_start_turn == request.turn_id && request.turn_id != 0
                        })
                    {
                        EventSink::main(session_id.clone(), emit.clone())
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    let not_started = match agent {
                        Some(agent) => request.turn_id > agent.last_turn,
                        None => true,
                    };
                    if request.expect_running && not_started {
                        ensure_main_slot(&mut sessions, &session_id)
                            .pending_steers
                            .push((request.turn_id, entry));
                        return Ok(AgentSteerOutcome::Queued);
                    }
                    break;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        self.run_turn(http, request.into(), api_key, workspaces, emit, true)
            .await?;
        Ok(AgentSteerOutcome::Started)
    }

    /// 用户显式点击计划上的执行。计划归属、正文与会话空闲都在真正登记轮次时校验。
    pub async fn execute_plan(
        &self,
        http: &Client,
        request: AgentExecutePlanRequestDto,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
        emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
    ) -> AppResult<()> {
        let session_id = request.session_id.trim().to_string();
        let plan_id = request.plan_id.trim().to_string();
        if session_id.is_empty() || plan_id.is_empty() {
            return Err(AppError::InvalidArgument(
                "会话 id 和计划 id 不能为空".into(),
            ));
        }
        let plan = self
            .get_plan_record(&plan_id)
            .await
            .ok_or_else(|| AppError::InvalidArgument("计划不存在".into()))?;
        let workspace_id = {
            let record = plan.lock().await;
            if record.session_id != session_id {
                return Err(AppError::InvalidArgument("计划不属于当前会话".into()));
            }
            if record.status != PlanStatus::Pending {
                return Err(AppError::InvalidArgument("只有待执行的计划可以执行".into()));
            }
            if plan::read_disk_plan_body(&record).is_err() {
                return Err(AppError::InvalidArgument(
                    "计划正文仅保存在创建它的设备上，无法执行尚未开始的计划".into(),
                ));
            }
            record.workspace_id.clone()
        };
        {
            let mut sessions = self.sessions.lock().await;
            if main_slot(&sessions, &session_id)
                .is_some_and(|agent| agent.cancel.is_some() || agent.starting)
            {
                return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
            }
            sessions
                .entry(session_id.clone())
                .or_default()
                .current_plan_ids
                .insert(workspace_id.clone(), plan_id);
        }
        let params = TurnParams {
            session_id,
            turn_id: request.turn_id,
            input: "执行当前计划".to_string(),
            model_params: request.model_params,
            workspace_id,
            mode: RunMode::Execute,
            explicit_plan_execution: true,
        };
        self.run_turn(http, params, api_key, workspaces, emit, false)
            .await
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
        let provider_id = request.model_params.provider_id.trim().to_string();
        let model = request.model_params.model.trim().to_string();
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

        let (turn_plan, _activated_plan) = match self
            .prepare_turn_plan(
                &session_id,
                &request.workspace_id,
                request.mode,
                workspaces.plans_dir(),
            )
            .await
        {
            Ok(value) => value,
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
        let (read_state, outside, interaction) = {
            let mut sessions = self.sessions.lock().await;
            let agent = ensure_main_slot(&mut sessions, &session_id);
            let read_state = agent
                .read_states
                .entry(request.workspace_id.clone())
                .or_insert_with(|| Arc::new(ReadState::new()))
                .clone();
            let outside = agent
                .outside
                .get_or_insert_with(|| Arc::new(OutsideAccess::new()))
                .clone();
            (read_state, outside, agent.interaction.clone())
        };
        let plan_turn = Arc::new(PlanTurnState::default());
        if request.explicit_plan_execution {
            plan_turn.require_start_before_write();
        }
        let runtime = RunContext::with_read_state(workspace_root.clone(), read_state)
            .with_workspace(request.workspace_id.clone())
            .with_paths(Arc::new(self.paths.clone()))
            .with_outside(outside.clone())
            .with_interaction(interaction.clone())
            .with_plan(turn_plan)
            .with_plan_turn(plan_turn.clone());
        let steer;
        {
            let mut sessions = self.sessions.lock().await;
            let session = sessions.entry(session_id.clone()).or_default();
            let agent = session.main_mut();
            if agent.cancel.is_some() {
                agent.starting = false;
                return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
            }
            // 插话开新一轮时请求仍带着已结束的旧轮次，必须换成新轮次，迟到取消才不会误伤
            if new_round_from_steer && turn_id <= agent.last_turn {
                turn_id = agent.last_turn + 1;
            }
            if turn_id < agent.last_turn {
                agent.starting = false;
                return Err(AppError::InvalidArgument("轮次已过期".into()));
            }
            // 目标轮次不是本轮的暂存插话不会进入本轮，标记为未生效
            let stale: Vec<String> = agent
                .pending_steers
                .iter()
                .filter(|(target, _)| *target != turn_id)
                .map(|(_, entry)| entry.id.clone())
                .collect();
            agent
                .pending_steers
                .retain(|(target, _)| *target == turn_id);
            EventSink::main(session_id.clone(), emit.clone()).steer_discarded(stale);
            agent.cancel = Some(cancel.clone());
            agent.active_turn = Some(turn_id);
            agent.starting = false;
            agent.last_turn = turn_id;
            if agent.pending_cancel_turn == Some(turn_id) {
                cancel.cancel();
                agent.last_cancelled_turn = turn_id;
            }
            agent.pending_cancel_turn = None;
            if agent.failed_start_turn == turn_id {
                agent.failed_start_turn = 0;
            }
            agent.mode = request.mode;
            agent.runtime = Some(runtime.clone());
            steer = agent.steer.clone();
            {
                let mut queue = steer.lock().await;
                queue.open();
                let pending = std::mem::take(&mut agent.pending_steers);
                for (target_turn, entry) in pending {
                    if target_turn == turn_id {
                        queue.push(entry);
                    }
                }
            }
            // 先写入用户消息：后续解析地址或读密钥失败时，界面上的提问仍能进入下一轮上下文
            agent.items.push(Item::User { text: input });
            session.workspace_id = Some(request.workspace_id.trim().to_string());
        }
        if new_round_from_steer {
            EventSink::main(session_id.clone(), emit.clone()).turn_started(turn_id);
        }

        // 先校验供应商再读密钥：不支持的供应商应报「暂不支持」，而不是误报未配置密钥
        let base_url =
            match resolve_base_url(&provider_id, request.model_params.base_url.as_deref()) {
                Ok(url) => url,
                Err(err) => {
                    self.abort_setup_failure(&session_id, turn_id, &steer, &emit)
                        .await;
                    return Err(err);
                }
            };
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

        let history = {
            let sessions = self.sessions.lock().await;
            let Some(agent) = main_slot(&sessions, &session_id) else {
                drop(sessions);
                self.abort_setup_failure(&session_id, turn_id, &steer, &emit)
                    .await;
                return Err(AppError::InvalidArgument("会话不存在".into()));
            };
            agent.items.clone()
        };

        let adapter = Arc::new(OpenAiChatAdapter::new(http.clone(), base_url, secret));
        let mut config = AgentConfig::main_agent(
            provider_id,
            model,
            request.model_params.reasoning_enabled,
            request.model_params.reasoning_effort.clone(),
            request.mode,
            runtime.current_plan.is_some(),
        );
        config.max_output_tokens = request
            .model_params
            .max_output_tokens
            .filter(|value| *value > 0);
        let events = EventSink::main(session_id.clone(), emit.clone());
        let run_plan = runtime.current_plan.clone();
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
        let mut plan_update = None;
        let mut result = result;
        if let Some(plan_ctx) = run_plan.as_ref() {
            let succeeded =
                matches!(&result, Ok(outcome) if !outcome.cancelled && !outcome.hit_max_turns);
            {
                let mut record = plan_ctx.record.lock().await;
                if plan_turn.attempted() && record.status == PlanStatus::Running {
                    record.status = if succeeded && plan::all_steps_settled(&record) {
                        PlanStatus::Completed
                    } else {
                        PlanStatus::Pending
                    };
                    record.clear_execution_state();
                    plan_update = Some(record.dto());
                }
            }
            let record = plan_ctx.record.lock().await;
            let path = record.body_path.clone();
            let title = record.title.clone();
            let summary = record.summary.clone();
            drop(record);
            match &mut result {
                Ok(outcome) => redact_plan_history(&mut outcome.items, &path, &title, &summary),
                Err(failure) => redact_plan_history(&mut failure.items, &path, &title, &summary),
            }
        }
        let leftover = {
            let mut sessions = self.sessions.lock().await;
            let leftover = steer.lock().await.close_and_discard();
            if let Some(agent) = main_slot_mut(&mut sessions, &session_id) {
                agent.cancel = None;
                agent.active_turn = None;
                agent.starting = false;
                agent.runtime = None;
                match &result {
                    Ok(outcome) => {
                        agent.items = outcome.items.clone();
                        if outcome.cancelled {
                            agent.last_cancelled_turn = turn_id;
                        }
                    }
                    Err(failure) => {
                        agent.items = failure.items.clone();
                        // 流失败、长度截断等循环错误与取消一样：迟到的运行中插话不能按空闲路径开新一轮
                        agent.failed_start_turn = turn_id;
                    }
                }
            }
            leftover
        };
        interaction.clear_all();
        outside.clear_denials();
        events.steer_discarded(leftover.into_iter().map(|entry| entry.id).collect());
        if let Some(plan) = plan_update {
            events.plan_updated(plan);
        }

        match result {
            Ok(outcome) => {
                events.turn_finished(outcome.cancelled);
                Ok(())
            }
            Err(failure) => {
                emit(AgentEventDto::Error {
                    session_id,
                    agent_id: MAIN_AGENT_ID.to_string(),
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

/// 模型历史只留下计划路径与摘要，避免多轮修改把整份正文重复塞入上下文。
fn redact_plan_history(
    items: &mut [crate::services::llm::Item],
    path: &std::path::Path,
    title: &str,
    summary: &str,
) {
    use crate::services::llm::Item;
    use crate::services::workspace::normalize_for_compare;

    let mut call_ids = std::collections::HashSet::new();
    for item in items.iter_mut() {
        let Item::ToolCall {
            id,
            name,
            arguments,
        } = item
        else {
            continue;
        };
        if !matches!(name.as_str(), "read_file" | "write_file" | "edit_file") {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(arguments) else {
            continue;
        };
        let Some(candidate) = value.get("path").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if normalize_for_compare(std::path::Path::new(candidate)) != normalize_for_compare(path) {
            continue;
        }
        call_ids.insert(id.clone());
        *arguments = serde_json::json!({ "path": path.to_string_lossy() }).to_string();
    }
    if call_ids.is_empty() {
        return;
    }
    let placeholder = format!(
        "计划文件：{}；标题：{title}；摘要：{summary}。完整正文已从模型历史移除，需要时请重新读取。",
        path.display()
    );
    for item in items.iter_mut() {
        if let Item::ToolResult {
            call_id, output, ..
        } = item
        {
            if call_ids.contains(call_id) {
                *output = placeholder.clone();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::agent::PlanProgressDto;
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
                    mode: RunMode::Execute,
                    session_id: " ".into(),
                    turn_id: 1,
                    input: "hi".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: None,
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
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
    async fn plan_metadata_tracks_submit_external_change_and_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let plans_dir = dir.path().join("plans");
        let hub = AgentHub::new();
        let first = hub
            .prepare_turn_plan("s-plan", "w-plan", RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        let plan_id = first.record.lock().await.id.clone();
        std::fs::write(&first.path, "## 待办\n- [ ] 原步骤\n").unwrap();
        {
            let mut record = first.record.lock().await;
            record.title = "原计划".into();
            record.summary = "原摘要".into();
            record.submitted_body = Some(std::fs::read(&first.path).unwrap());
            let submitted = record.submitted_body.clone();
            record.observed_body = submitted;
        }

        let repeated = hub
            .prepare_turn_plan("s-plan", "w-plan", RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        assert_eq!(repeated.record.lock().await.id, plan_id);
        let other_workspace = hub
            .prepare_turn_plan("s-plan", "w-other", RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        assert_ne!(other_workspace.record.lock().await.id, plan_id);

        std::fs::write(&first.path, "## 待办\n- [ ] 用户删改后的步骤\n").unwrap();
        let (_, activated) = hub
            .prepare_turn_plan("s-plan", "w-plan", RunMode::Execute, &plans_dir)
            .await
            .unwrap();
        assert!(activated.is_none());
        {
            let mut record = first.record.lock().await;
            plan::begin_execution(&mut record).unwrap();
            assert_eq!(record.status, PlanStatus::Running);
        }
        let record = first.record.lock().await;
        assert!(record.refresh_required);
        assert_eq!(record.title, "原计划");
        assert_eq!(
            record.submitted_body.as_deref(),
            Some("## 待办\n- [ ] 原步骤\n".as_bytes())
        );
        drop(record);

        let detail = hub.get_plan("s-plan", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Running);
        assert_eq!(
            detail.body.as_deref(),
            Some("## 待办\n- [ ] 用户删改后的步骤\n")
        );

        let target = hub
            .workspace_plan_cleanup_target("w-plan", &plans_dir)
            .unwrap();
        hub.remove_workspace_plans("w-plan", target).await.unwrap();
        assert!(hub.get_plan("s-plan", &plan_id).await.is_err());
        assert!(!plans_dir.join("w-plan").exists());
    }

    #[tokio::test]
    async fn removing_a_workspace_drops_its_registration_and_plans() {
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let plans_dir = dir.path().join("plans");
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan("s-remove", &added.id, RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        let plan_id = plan.record.lock().await.id.clone();

        hub.remove_workspace(&workspaces, &added.id, &plans_dir)
            .await
            .unwrap();

        assert!(workspaces
            .list()
            .await
            .unwrap()
            .iter()
            .all(|workspace| workspace.id != added.id));
        assert!(hub.get_plan("s-remove", &plan_id).await.is_err());
        assert!(!plans_dir.join(&added.id).exists());
    }

    #[tokio::test]
    async fn workspace_plan_cleanup_failure_still_clears_plan_state() {
        let dir = tempfile::tempdir().unwrap();
        let plans_dir = dir.path().join("plans");
        let hub = AgentHub::new();
        let first = hub
            .prepare_turn_plan("s-clean-fail", "w-clean-fail", RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        let plan_id = first.record.lock().await.id.clone();
        let file = plans_dir.join("w-clean-fail").join("not-a-directory");
        std::fs::write(&file, "x").unwrap();

        let err = hub
            .remove_workspace_plans("w-clean-fail", Some(file))
            .await
            .unwrap_err();

        assert!(err.to_string().contains("删除工作区计划目录"));
        assert!(hub.get_plan("s-clean-fail", &plan_id).await.is_err());
    }

    #[tokio::test]
    async fn discarded_plan_is_not_reused_in_plan_ask_or_execute_mode() {
        let dir = tempfile::tempdir().unwrap();
        let plans_dir = dir.path().join("plans");
        let hub = AgentHub::new();
        let first = hub
            .prepare_turn_plan("s-discard", "w-discard", RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        let first_id = first.record.lock().await.id.clone();
        {
            let mut record = first.record.lock().await;
            record.status = PlanStatus::Discarded;
            record.submitted_body = Some(b"# discarded".to_vec());
        }

        let ask = hub
            .prepare_turn_plan("s-discard", "w-discard", RunMode::Ask, &plans_dir)
            .await
            .unwrap()
            .0;
        assert!(ask.is_none());
        let execute = hub
            .prepare_turn_plan("s-discard", "w-discard", RunMode::Execute, &plans_dir)
            .await
            .unwrap()
            .0;
        assert!(execute.is_none());

        let next = hub
            .prepare_turn_plan("s-discard", "w-discard", RunMode::Plan, &plans_dir)
            .await
            .unwrap()
            .0
            .unwrap();
        assert_ne!(next.record.lock().await.id, first_id);
        assert_eq!(next.record.lock().await.status, PlanStatus::Pending);
    }

    #[tokio::test]
    async fn plan_stays_pending_when_execution_setup_fails() {
        let dir = tempfile::tempdir().unwrap();
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-setup-plan",
                &test_workspace_id(),
                RunMode::Plan,
                &dir.path().join("plans"),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 原步骤\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.title = "原计划".into();
            record.summary = "原摘要".into();
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();
        let err = hub
            .execute_plan(
                &Client::new(),
                AgentExecutePlanRequestDto {
                    session_id: "s-setup-plan".into(),
                    plan_id: plan_id.clone(),
                    turn_id: 1,
                    model_params: AgentModelParamsDto {
                        provider_id: "unknown".into(),
                        model: "deepseek-flash".into(),
                        base_url: None,
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                },
                None,
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("暂不支持供应商"));
        assert_eq!(
            hub.get_plan("s-setup-plan", &plan_id)
                .await
                .unwrap()
                .plan
                .status,
            PlanStatus::Pending
        );
    }

    #[test]
    fn plan_history_redacts_body_but_keeps_path_title_and_summary() {
        use crate::services::llm::Item;
        let path = PathBuf::from(r"C:\data\plans\p1.md");
        let mut items = vec![
            Item::ToolCall {
                id: "c1".into(),
                name: "write_file".into(),
                arguments: serde_json::json!({
                    "path": path,
                    "content": "很长的计划正文"
                })
                .to_string(),
            },
            Item::ToolResult {
                call_id: "c1".into(),
                output: "很长的工具输出".into(),
                is_error: false,
            },
        ];
        redact_plan_history(&mut items, &path, "标题", "摘要");
        assert!(
            !matches!(&items[0], Item::ToolCall { arguments, .. } if arguments.contains("很长的计划正文"))
        );
        assert!(matches!(
            &items[1],
            Item::ToolResult { output, .. }
                if output.contains("标题") && output.contains("摘要") && !output.contains("很长的工具输出")
        ));
    }

    #[tokio::test]
    async fn plan_mode_uses_plan_tools_and_leaves_unsubmitted_plan_pending() {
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
        hub.start_with_mode(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-plan-run".into(),
                turn_id: 1,
                input: "先整理方案".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: test_workspace_id(),
            },
            RunMode::Plan,
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let plan_id = {
            let sessions = hub.sessions.lock().await;
            sessions["s-plan-run"]
                .current_plan_ids
                .get(&test_workspace_id())
                .cloned()
                .unwrap()
        };
        let detail = hub.get_plan("s-plan-run", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Pending);
        assert!(!detail.plan.body_available);

        let requests = server.received_requests().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        let tools: Vec<_> = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert!(tools.contains(&"write_file"));
        assert!(tools.contains(&"submit_plan"));
        assert!(!tools.contains(&"run_shell"));
        let messages = body["messages"].as_array().unwrap();
        let base = messages[0]["content"].as_str().unwrap();
        assert!(!base.contains("当前运行模式"));
        assert!(!base.contains("当前日期"));
        assert!(base.contains("计划模式："));
        assert!(base.contains("工作区改动按计划任务处理"));
        assert!(base.contains("只有用户明确要求执行当前计划时"));
        assert!(base.contains("不读取或修改文件"));
        let mode = context_text(messages, "<mode-context>");
        assert!(mode.contains("submit_plan"));
        assert!(!mode.contains("当前运行模式"));
        let current_mode = context_text(messages, "<current-mode>");
        assert!(current_mode.contains("当前运行模式：计划"));
        let plan = context_text(messages, "<plan-context>");
        assert!(plan.contains("计划文件"));
        assert!(!plan.contains(r"\\?\"));
        assert!(plan.contains("计划正文：不存在"));
    }

    #[tokio::test]
    async fn plan_mode_rejects_workspace_edit_before_publishing_tool_events() {
        default_workspace_file("plan-mode-edit-blocked.txt", "hello\n");
        let server = MockServer::start().await;
        mount_once(
            &server,
            tool_calls_sse(&[(
                "edit-1",
                "edit_file",
                r#"{"path":"plan-mode-edit-blocked.txt","old_text":"hello","new_text":"changed"}"#,
            )]),
            0,
        )
        .await;
        mount_once(&server, sse_hello(), 0).await;

        let hub = AgentHub::new();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_with_mode(
            &Client::new(),
            start_request("s-plan-edit-blocked", 1, "执行计划", &server.uri()),
            RunMode::Plan,
            Some("sk-test"),
            test_workspaces(),
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(default_workspace_root().join("plan-mode-edit-blocked.txt"))
                .unwrap(),
            "hello\n"
        );
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let second: serde_json::Value = serde_json::from_str(&request_body(&requests[1])).unwrap();
        let tool_messages: Vec<_> = second["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "tool")
            .collect();
        assert_eq!(tool_messages.len(), 1);
        assert!(tool_messages[0]["content"]
            .as_str()
            .unwrap()
            .contains("计划模式只能修改当前计划文件"));

        let got = events.lock().unwrap();
        assert!(!got.iter().any(|event| matches!(
            event,
            AgentEventDto::ToolStarted { .. } | AgentEventDto::ToolFinished { .. }
        )));
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::TextDelta { text, .. } if text == "你好"
        )));
    }

    #[tokio::test]
    async fn ask_mode_only_exposes_readonly_tools_and_hides_disallowed_calls() {
        default_workspace_file("ask-existing.txt", "hello\n");
        let server = MockServer::start().await;
        mount_once(
            &server,
            tool_calls_sse(&[
                (
                    "write-1",
                    "write_file",
                    r#"{"path":"ask-write-blocked.md","content":"x"}"#,
                ),
                (
                    "edit-1",
                    "edit_file",
                    r#"{"path":"ask-existing.txt","old_text":"hello","new_text":"changed"}"#,
                ),
            ]),
            0,
        )
        .await;
        mount_once(&server, sse_hello(), 0).await;

        let hub = AgentHub::new();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_with_mode(
            &Client::new(),
            start_request("s-ask-readonly", 1, "写个简历模板", &server.uri()),
            RunMode::Ask,
            Some("sk-test"),
            test_workspaces(),
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let first: serde_json::Value = serde_json::from_str(&request_body(&requests[0])).unwrap();
        let tools: Vec<_> = first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert_eq!(
            tools,
            vec!["read_file", "list_dir", "glob", "grep", "ask_question"]
        );
        let messages = first["messages"].as_array().unwrap();
        let mode = context_text(messages, "<mode-context>");
        assert!(!mode.contains("当前运行模式"));
        assert!(mode.contains("本轮不可用工具：write_file、edit_file、run_shell、submit_plan"));
        let current_mode = context_text(messages, "<current-mode>");
        assert!(current_mode.contains("当前运行模式：询问"));

        let second: serde_json::Value = serde_json::from_str(&request_body(&requests[1])).unwrap();
        let tool_messages: Vec<_> = second["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "tool")
            .collect();
        assert_eq!(tool_messages.len(), 2);
        assert!(tool_messages[0]["content"]
            .as_str()
            .unwrap()
            .contains("本轮不提供工具 write_file"));
        assert!(tool_messages[1]["content"]
            .as_str()
            .unwrap()
            .contains("本轮不提供工具 edit_file"));

        let got = events.lock().unwrap();
        assert!(!got.iter().any(|event| matches!(
            event,
            AgentEventDto::ToolStarted { .. } | AgentEventDto::ToolFinished { .. }
        )));
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::TextDelta { text, .. } if text == "你好"
        )));
        assert!(!default_workspace_root()
            .join("ask-write-blocked.md")
            .exists());
        assert_eq!(
            std::fs::read_to_string(default_workspace_root().join("ask-existing.txt")).unwrap(),
            "hello\n"
        );
    }

    #[tokio::test]
    async fn execute_mode_question_does_not_require_pending_plan_body() {
        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-missing-plan-body",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 原步骤\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        std::fs::remove_file(&plan.path).unwrap();

        let (execute_plan, _) = hub
            .prepare_turn_plan(
                "s-missing-plan-body",
                &workspace_id,
                RunMode::Execute,
                workspaces.plans_dir(),
            )
            .await
            .unwrap();
        assert!(execute_plan.is_some());
        let (ask_plan, _) = hub
            .prepare_turn_plan(
                "s-missing-plan-body",
                &workspace_id,
                RunMode::Ask,
                workspaces.plans_dir(),
            )
            .await
            .unwrap();
        assert!(ask_plan.is_some());

        let plan_id = plan.record.lock().await.id.clone();
        let error = hub
            .execute_plan(
                &Client::new(),
                AgentExecutePlanRequestDto {
                    session_id: "s-missing-plan-body".into(),
                    plan_id,
                    turn_id: 1,
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some("http://127.0.0.1:1".into()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                },
                Some("sk-test"),
                &workspaces,
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(error.to_string().contains("计划正文"));
    }

    #[tokio::test]
    async fn ask_and_execute_questions_do_not_complete_a_running_plan() {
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

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-plan-question",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [x] 原步骤\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.status = PlanStatus::Running;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.execution_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let emit = Arc::new(move |event| events_clone.lock().unwrap().push(event));

        for (turn, mode, input) in [
            (1, RunMode::Ask, "这个计划是什么意思"),
            (2, RunMode::Execute, "只是讨论一下"),
        ] {
            let mut request = start_request("s-plan-question", turn, input, &server.uri());
            request.workspace_id = workspace_id.clone();
            hub.start_with_mode(
                &Client::new(),
                request,
                mode,
                Some("sk-test"),
                &workspaces,
                emit.clone(),
            )
            .await
            .unwrap();
            assert_eq!(
                hub.get_plan("s-plan-question", &plan_id)
                    .await
                    .unwrap()
                    .plan
                    .status,
                PlanStatus::Running
            );
        }
        assert!(!events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. } if plan.status == PlanStatus::Completed
        )));
    }

    #[tokio::test]
    async fn changed_files_are_attached_only_when_explicitly_executing_the_plan() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let body = match response_step.fetch_add(1, Ordering::SeqCst) {
                    0 => tool_calls_sse(&[("read-note", "read_file", r#"{"path":"note.txt"}"#)]),
                    3 => tool_calls_sse(&[("start-plan", "start_plan", "{}")]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let listed = workspaces.list().await.unwrap();
        let workspace_id = listed[0].id.clone();
        let workspace_root = PathBuf::from(&listed[0].root_path);
        std::fs::write(workspace_root.join("note.txt"), "old\n").unwrap();

        let hub = AgentHub::new();
        let mut plan_request = start_request("s-changed-files", 1, "先读文件", &server.uri());
        plan_request.workspace_id = workspace_id.clone();
        hub.start_with_mode(
            &Client::new(),
            plan_request,
            RunMode::Plan,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let plan = hub
            .prepare_turn_plan(
                "s-changed-files",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 修改 note.txt\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();
        std::fs::write(workspace_root.join("note.txt"), "new\n").unwrap();

        let mut question = start_request("s-changed-files", 2, "只是讨论一下", &server.uri());
        question.workspace_id = workspace_id.clone();
        hub.start_with_mode(
            &Client::new(),
            question,
            RunMode::Execute,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        hub.execute_plan(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-changed-files".into(),
                plan_id,
                turn_id: 3,
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        let question_body = request_body(&requests[2]);
        assert!(!question_body.contains("计划期间读过且状态已变化的工作区文件"));
        let execute_body = request_body(&requests[3]);
        assert!(!execute_body.contains("计划期间读过且状态已变化的工作区文件"));
        let start_followup = request_messages(&requests[4]);
        let start_result = start_followup
            .iter()
            .rev()
            .find(|message| message["role"] == "tool")
            .and_then(|message| message["content"].as_str())
            .unwrap();
        assert!(start_result.contains("计划期间读过且状态已变化的工作区文件"));
        assert!(start_result.contains("note.txt"));
    }

    #[tokio::test]
    async fn failed_plan_execution_returns_to_pending_instead_of_completing() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string("data: not-json\n\n"),
            )
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-failed-plan",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 原步骤\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.execute_plan(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-failed-plan".into(),
                plan_id: plan_id.clone(),
                turn_id: 1,
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap_err();

        let detail = hub.get_plan("s-failed-plan", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Pending);
        assert!(plan.record.lock().await.execution_body.is_none());
        let events = events.lock().unwrap();
        assert!(!events.iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. } if plan.status == PlanStatus::Running
        )));
        assert!(!events.iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. } if plan.status == PlanStatus::Completed
        )));
    }

    #[tokio::test]
    async fn external_plan_edit_after_execution_starts_is_ignored() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        let plan_path = Arc::new(std::sync::Mutex::new(PathBuf::new()));
        let response_plan_path = plan_path.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let current = response_step.fetch_add(1, Ordering::SeqCst);
                let body = match current {
                    0 => tool_calls_sse(&[("start-plan", "start_plan", "{}")]),
                    1 => {
                        let path = response_plan_path.lock().unwrap().clone();
                        std::fs::write(&path, "external edit\n").unwrap();
                        tool_calls_sse(&[(
                            "read-plan",
                            "read_file",
                            &serde_json::json!({ "path": path }).to_string(),
                        )])
                    }
                    2 => tool_calls_sse(&[(
                        "write-note",
                        "write_file",
                        r#"{"path":"note.txt","content":"changed\n"}"#,
                    )]),
                    3 => tool_calls_sse(&[(
                        "done-step",
                        "update_plan_step",
                        r#"{"step":1,"status":"done"}"#,
                    )]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let listed = workspaces.list().await.unwrap();
        let workspace_id = listed[0].id.clone();
        let workspace_root = PathBuf::from(&listed[0].root_path);
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-ignore-external",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        *plan_path.lock().unwrap() = plan.path.clone();
        std::fs::write(&plan.path, "## 待办\n- [ ] frozen plan\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();

        hub.execute_plan(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-ignore-external".into(),
                plan_id: plan_id.clone(),
                turn_id: 1,
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(workspace_root.join("note.txt")).unwrap(),
            "changed\n"
        );
        assert_eq!(
            std::fs::read_to_string(&plan.path).unwrap(),
            "external edit\n"
        );
        let requests = server.received_requests().await.unwrap();
        let third = request_messages(&requests[2]);
        let tool_result = third
            .iter()
            .rev()
            .find(|message| message["role"] == "tool")
            .and_then(|message| message["content"].as_str())
            .unwrap();
        assert!(tool_result.contains("frozen plan"));
        assert!(!tool_result.contains("external edit"));
        let fifth = request_messages(&requests[4]);
        let step_result = fifth
            .iter()
            .rev()
            .find(|message| message["role"] == "tool")
            .and_then(|message| message["content"].as_str())
            .unwrap();
        assert!(step_result.contains("外部修改"), "{step_result}");
        let detail = hub.get_plan("s-ignore-external", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Completed);
    }

    #[tokio::test]
    async fn mode_switch_keeps_message_prefix_and_only_appends_new_context() {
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
        for (turn, input, mode) in [
            (1, "先问", RunMode::Ask),
            (2, "再执行", RunMode::Execute),
            (3, "继续", RunMode::Execute),
        ] {
            hub.start_with_mode(
                &Client::new(),
                start_request("s-prefix", turn, input, &server.uri()),
                mode,
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        }

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 3);
        let first = request_messages(&requests[0]);
        let second = request_messages(&requests[1]);
        let third = request_messages(&requests[2]);
        assert_eq!(&second[..first.len()], first.as_slice());
        assert_eq!(&third[..second.len()], second.as_slice());
        assert_eq!(first[0], second[0]);
        assert_eq!(second[0], third[0]);

        let contexts = |messages: &[serde_json::Value], prefix: &str| {
            messages
                .iter()
                .filter(|message| message["role"] == "system")
                .filter_map(|message| message["content"].as_str())
                .filter(|text| text.starts_with(prefix))
                .map(str::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(contexts(&second, "<environment-context>").len(), 1);
        assert_eq!(contexts(&second, "<workspace-context>").len(), 1);
        let modes = contexts(&second, "<mode-context>");
        assert_eq!(modes.len(), 2);
        assert!(modes[0].contains("本轮不可用工具：write_file、edit_file、run_shell、submit_plan"));
        assert!(modes[1].contains("本轮不可用工具：submit_plan"));
        assert!(modes.iter().all(|mode| !mode.contains("当前运行模式")));
        assert_eq!(contexts(&third, "<mode-context>").len(), 2);
    }

    #[tokio::test]
    async fn current_mode_value_is_refreshed_before_each_new_user_message() {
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
        for (turn, input) in [(1, "执行"), (2, "执行计划")] {
            hub.start_with_mode(
                &Client::new(),
                start_request("s-current-mode", turn, input, &server.uri()),
                RunMode::Plan,
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        }

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let first = request_messages(&requests[0]);
        let second = request_messages(&requests[1]);
        assert_eq!(&second[..first.len()], first.as_slice());
        for messages in [&first, &second] {
            let user_index = messages
                .iter()
                .rposition(|message| message["role"] == "user")
                .unwrap();
            let current = messages[user_index - 1]["content"].as_str().unwrap();
            assert!(current.starts_with("<current-mode>"));
            assert!(current.contains("当前运行模式：计划"));
            assert!(!current.contains("不能执行计划"));
        }
    }

    #[tokio::test]
    async fn external_plan_change_opens_workspace_write_only_after_resubmit() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        let plan_path_slot = Arc::new(std::sync::Mutex::new(PathBuf::new()));
        let response_plan_path = plan_path_slot.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let current = response_step.fetch_add(1, Ordering::SeqCst);
                let plan_path = response_plan_path.lock().unwrap().clone();
                let body = match current {
                    0 => tool_calls_sse(&[("start-plan", "start_plan", "{}")]),
                    1 => tool_calls_sse(&[(
                        "read-plan",
                        "read_file",
                        &serde_json::json!({ "path": plan_path }).to_string(),
                    )]),
                    2 => tool_calls_sse(&[(
                        "submit-plan",
                        "submit_plan",
                        r#"{"title":"修改后的计划","summary":"先更新摘要再执行"}"#,
                    )]),
                    3 => tool_calls_sse(&[(
                        "write-note",
                        "write_file",
                        r#"{"path":"note.txt","content":"changed\n"}"#,
                    )]),
                    4 => tool_calls_sse(&[
                        (
                            "done-step-1",
                            "update_plan_step",
                            r#"{"step":1,"status":"done"}"#,
                        ),
                        (
                            "skip-step-2",
                            "update_plan_step",
                            r#"{"step":2,"status":"skipped"}"#,
                        ),
                    ]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let listed = workspaces.list().await.unwrap();
        let workspace_id = listed[0].id.clone();
        let workspace_root = PathBuf::from(&listed[0].root_path);

        let hub = AgentHub::new();
        let plan_ctx = hub
            .prepare_turn_plan(
                "s-execute-plan",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        *plan_path_slot.lock().unwrap() = plan_ctx.path.clone();
        std::fs::write(&plan_ctx.path, "## 待办\n- [ ] 修改 note.txt\n").unwrap();
        {
            let mut record = plan_ctx.record.lock().await;
            record.title = "原计划".into();
            record.summary = "原摘要".into();
            record.submitted_body = Some(std::fs::read(&plan_ctx.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        // 模拟用户在执行前从外部编辑器补充一个待办。
        std::fs::write(
            &plan_ctx.path,
            "## 待办\n- [ ] 修改 note.txt\n- [ ] 再读一遍结果\n",
        )
        .unwrap();
        let plan_id = plan_ctx.record.lock().await.id.clone();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.execute_plan(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-execute-plan".into(),
                plan_id: plan_id.clone(),
                turn_id: 1,
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(workspace_root.join("note.txt")).unwrap(),
            "changed\n"
        );
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 6);
        let messages: Vec<_> = requests.iter().map(request_messages).collect();
        for pair in messages.windows(2) {
            assert_eq!(&pair[1][..pair[0].len()], pair[0].as_slice());
            assert_eq!(pair[0][0], pair[1][0]);
        }
        let first: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        let first_tools: Vec<_> = first["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert!(first_tools.contains(&"read_file"));
        assert!(first_tools.contains(&"start_plan"));
        assert!(first_tools.contains(&"write_file"));

        let second: serde_json::Value = serde_json::from_slice(&requests[1].body).unwrap();
        let second_tools: Vec<_> = second["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert!(second_tools.contains(&"submit_plan"));
        assert!(!second_tools.contains(&"write_file"));
        assert!(!second_tools.contains(&"update_plan_step"));

        let fourth: serde_json::Value = serde_json::from_slice(&requests[3].body).unwrap();
        let fourth_tools: Vec<_> = fourth["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|tool| tool["function"]["name"].as_str())
            .collect();
        assert!(fourth_tools.contains(&"write_file"));

        let completed = hub.get_plan("s-execute-plan", &plan_id).await.unwrap();
        assert_eq!(completed.plan.status, PlanStatus::Completed);
        assert_eq!(completed.plan.title, "修改后的计划");
        assert_eq!(completed.plan.summary, "先更新摘要再执行");
        assert_eq!(
            completed.plan.progress,
            Some(PlanProgressDto { done: 2, total: 2 })
        );
        assert_eq!(
            std::fs::read_to_string(&plan_ctx.path).unwrap(),
            "## 待办\n- [x] 修改 note.txt\n- [-] 再读一遍结果\n"
        );
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. }
                if plan.status == PlanStatus::Running
        )));

        let sessions = hub.sessions.lock().await;
        let items = &main_slot(&sessions, "s-execute-plan").unwrap().items;
        assert!(!items.iter().any(|item| matches!(
            item,
            crate::services::llm::Item::ToolResult { output, .. }
                if output.contains("- [ ] 再读一遍结果")
        )));
    }

    #[tokio::test]
    async fn execute_mode_plan_update_without_execution_stays_pending() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        let plan_path_slot = Arc::new(std::sync::Mutex::new(PathBuf::new()));
        let response_plan_path = plan_path_slot.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let current = response_step.fetch_add(1, Ordering::SeqCst);
                let plan_path = response_plan_path.lock().unwrap().clone();
                let body = match current {
                    0 => tool_calls_sse(&[(
                        "read-plan",
                        "read_file",
                        &serde_json::json!({ "path": plan_path }).to_string(),
                    )]),
                    1 => tool_calls_sse(&[(
                        "write-plan",
                        "write_file",
                        &serde_json::json!({
                            "path": plan_path,
                            "content": "# 更新后的计划\n\n补充教育背景。\n\n## 待办\n\n- [ ] 补充教育背景\n"
                        })
                        .to_string(),
                    )]),
                    2 => tool_calls_sse(&[(
                        "submit-plan",
                        "submit_plan",
                        r#"{"title":"更新后的计划","summary":"补充教育背景，暂不执行"}"#,
                    )]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let listed = workspaces.list().await.unwrap();
        let workspace_id = listed[0].id.clone();
        let workspace_root = PathBuf::from(&listed[0].root_path);
        std::fs::write(workspace_root.join("note.txt"), "原内容\n").unwrap();

        let hub = AgentHub::new();
        let plan_ctx = hub
            .prepare_turn_plan(
                "s-update-plan",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        *plan_path_slot.lock().unwrap() = plan_ctx.path.clone();
        std::fs::write(&plan_ctx.path, "# 原计划\n").unwrap();
        {
            let mut record = plan_ctx.record.lock().await;
            record.title = "原计划".into();
            record.summary = "原摘要".into();
            record.submitted_body = Some(std::fs::read(&plan_ctx.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan_ctx.record.lock().await.id.clone();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_with_mode(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-update-plan".into(),
                turn_id: 1,
                input: "增加教育背景，暂不执行".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id,
            },
            RunMode::Execute,
            Some("sk-test"),
            &workspaces,
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        let detail = hub.get_plan("s-update-plan", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Pending);
        assert_eq!(detail.plan.title, "更新后的计划");
        assert_eq!(detail.plan.summary, "补充教育背景，暂不执行");
        assert_eq!(
            detail.body.as_deref(),
            Some("# 更新后的计划\n\n补充教育背景。\n\n## 待办\n\n- [ ] 补充教育背景\n")
        );
        assert_eq!(
            std::fs::read_to_string(workspace_root.join("note.txt")).unwrap(),
            "原内容\n"
        );
        assert!(!events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. }
                if plan.status != PlanStatus::Pending
        )));

        let requests = server.received_requests().await.unwrap();
        let final_request: serde_json::Value = serde_json::from_slice(&requests[3].body).unwrap();
        assert!(final_request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|message| message["role"] == "tool"
                && message["content"]
                    .as_str()
                    .is_some_and(|text| text.contains("当前计划仍为待执行"))));
    }

    #[tokio::test]
    async fn execute_mode_message_can_run_the_current_plan() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let body = match response_step.fetch_add(1, Ordering::SeqCst) {
                    0 => tool_calls_sse(&[("start-plan", "start_plan", "{}")]),
                    1 => tool_calls_sse(&[(
                        "write-note",
                        "write_file",
                        r#"{"path":"note.txt","content":"changed\n"}"#,
                    )]),
                    2 => tool_calls_sse(&[(
                        "done-step",
                        "update_plan_step",
                        r#"{"step":1,"status":"done"}"#,
                    )]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let listed = workspaces.list().await.unwrap();
        let workspace_id = listed[0].id.clone();
        let workspace_root = PathBuf::from(&listed[0].root_path);
        let hub = AgentHub::new();
        let plan_ctx = hub
            .prepare_turn_plan(
                "s-execute-message",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan_ctx.path, "## 待办\n- [ ] 修改 note.txt\n").unwrap();
        {
            let mut record = plan_ctx.record.lock().await;
            record.title = "计划".into();
            record.summary = "修改文件".into();
            record.submitted_body = Some(std::fs::read(&plan_ctx.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan_ctx.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.start_with_mode(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-execute-message".into(),
                turn_id: 1,
                input: "按计划执行".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id,
            },
            RunMode::Execute,
            Some("sk-test"),
            &workspaces,
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(workspace_root.join("note.txt")).unwrap(),
            "changed\n"
        );
        let detail = hub.get_plan("s-execute-message", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Completed);
        let events = events.lock().unwrap();
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. } if plan.status == PlanStatus::Running
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. } if plan.status == PlanStatus::Completed
        )));
    }

    #[tokio::test]
    async fn unfinished_steps_return_plan_to_pending_and_keep_progress_on_disk() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let body = match response_step.fetch_add(1, Ordering::SeqCst) {
                    0 => tool_calls_sse(&[("start-plan", "start_plan", "{}")]),
                    1 => tool_calls_sse(&[(
                        "write-note",
                        "write_file",
                        r#"{"path":"note.txt","content":"changed\n"}"#,
                    )]),
                    2 => tool_calls_sse(&[(
                        "done-step",
                        "update_plan_step",
                        r#"{"step":1,"status":"done"}"#,
                    )]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = AgentHub::new();
        let plan_ctx = hub
            .prepare_turn_plan(
                "s-partial",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(
            &plan_ctx.path,
            "## 待办\n- [ ] 修改 note.txt\n- [ ] 补测试\n",
        )
        .unwrap();
        {
            let mut record = plan_ctx.record.lock().await;
            record.title = "计划".into();
            record.summary = "两步".into();
            record.submitted_body = Some(std::fs::read(&plan_ctx.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan_ctx.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.start_with_mode(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-partial".into(),
                turn_id: 1,
                input: "按计划执行".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id,
            },
            RunMode::Execute,
            Some("sk-test"),
            &workspaces,
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        let expected = "## 待办\n- [x] 修改 note.txt\n- [ ] 补测试\n";
        let detail = hub.get_plan("s-partial", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Pending);
        assert_eq!(
            detail.plan.progress,
            Some(PlanProgressDto { done: 1, total: 2 })
        );
        assert_eq!(detail.body.as_deref(), Some(expected));
        {
            let record = plan_ctx.record.lock().await;
            assert_eq!(record.submitted_body.as_deref(), Some(expected.as_bytes()));
            assert!(record.execution_body.is_none());
        }
        assert!(!plan::take_external_update(&plan_ctx.record).await);
        let events = events.lock().unwrap();
        assert!(!events.iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. } if plan.status == PlanStatus::Completed
        )));
        assert!(events.iter().any(|event| matches!(
            event,
            AgentEventDto::PlanUpdated { plan, .. }
                if plan.status == PlanStatus::Pending
                    && plan.progress == Some(PlanProgressDto { done: 1, total: 2 })
        )));
    }

    #[tokio::test]
    async fn execute_plan_without_start_or_write_stays_pending() {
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

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-execute-idle",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 原步骤\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();

        hub.execute_plan(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-execute-idle".into(),
                plan_id: plan_id.clone(),
                turn_id: 1,
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let detail = hub.get_plan("s-execute-idle", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Pending);
        assert!(plan.record.lock().await.execution_body.is_none());
    }

    /// 点「执行」跑一轮只调用计划工具、不写工作区的执行，返回结束后的计划状态与推送的事件。
    async fn run_plan_without_workspace_write(
        session_id: &str,
        body: &str,
        tool_batches: &[&[(&str, &str, &str)]],
    ) -> (PlanStatus, bool, Vec<AgentEventDto>) {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let responses: Vec<String> = tool_batches
            .iter()
            .map(|calls| tool_calls_sse(calls))
            .collect();
        let step = Arc::new(AtomicUsize::new(0));
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let body = responses
                    .get(step.fetch_add(1, Ordering::SeqCst))
                    .cloned()
                    .unwrap_or_else(sse_hello);
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                session_id,
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, body).unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.execute_plan(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: session_id.into(),
                plan_id: plan_id.clone(),
                turn_id: 1,
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(move |event| events_clone.lock().unwrap().push(event)),
        )
        .await
        .unwrap();

        let status = hub
            .get_plan(session_id, &plan_id)
            .await
            .unwrap()
            .plan
            .status;
        let snapshot_cleared = plan.record.lock().await.execution_body.is_none();
        let events = events.lock().unwrap().clone();
        (status, snapshot_cleared, events)
    }

    fn has_plan_status(events: &[AgentEventDto], status: PlanStatus) -> bool {
        events.iter().any(|event| {
            matches!(
                event,
                AgentEventDto::PlanUpdated { plan, .. } if plan.status == status
            )
        })
    }

    #[tokio::test]
    async fn execute_plan_start_with_unfinished_steps_returns_to_pending() {
        let (status, snapshot_cleared, events) = run_plan_without_workspace_write(
            "s-execute-start-only",
            "## 待办\n- [ ] 原步骤\n",
            &[&[("start-plan", "start_plan", "{}")]],
        )
        .await;

        assert_eq!(status, PlanStatus::Pending);
        assert!(snapshot_cleared);
        assert!(has_plan_status(&events, PlanStatus::Running));
        assert!(has_plan_status(&events, PlanStatus::Pending));
        assert!(!has_plan_status(&events, PlanStatus::Completed));
    }

    #[tokio::test]
    async fn settling_remaining_steps_completes_plan_without_workspace_write() {
        let (status, snapshot_cleared, events) = run_plan_without_workspace_write(
            "s-execute-settle-only",
            "## 待办\n- [x] 已改代码\n- [ ] 最后核对\n",
            &[
                &[("start-plan", "start_plan", "{}")],
                &[(
                    "settle",
                    "update_plan_step",
                    r#"{"step":2,"status":"done"}"#,
                )],
            ],
        )
        .await;

        assert_eq!(status, PlanStatus::Completed);
        assert!(snapshot_cleared);
        assert!(has_plan_status(&events, PlanStatus::Completed));
    }

    #[tokio::test]
    async fn already_settled_plan_completes_after_start_only() {
        let (status, snapshot_cleared, events) = run_plan_without_workspace_write(
            "s-execute-already-settled",
            "## 待办\n- [x] 原步骤\n- [-] 不需要的步骤\n",
            &[&[("start-plan", "start_plan", "{}")]],
        )
        .await;

        assert_eq!(status, PlanStatus::Completed);
        assert!(snapshot_cleared);
        assert!(has_plan_status(&events, PlanStatus::Completed));
    }

    #[tokio::test]
    async fn ordinary_execute_write_does_not_complete_pending_plan() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let server = MockServer::start().await;
        let step = Arc::new(AtomicUsize::new(0));
        let response_step = step.clone();
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(move |_request: &wiremock::Request| {
                let body = match response_step.fetch_add(1, Ordering::SeqCst) {
                    0 => tool_calls_sse(&[(
                        "write-note",
                        "write_file",
                        r#"{"path":"note.txt","content":"changed\n"}"#,
                    )]),
                    _ => sse_hello(),
                };
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(body)
            })
            .mount(&server)
            .await;

        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let listed = workspaces.list().await.unwrap();
        let workspace_id = listed[0].id.clone();
        let workspace_root = PathBuf::from(&listed[0].root_path);
        let hub = AgentHub::new();
        let plan = hub
            .prepare_turn_plan(
                "s-ordinary-write",
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 原步骤\n").unwrap();
        {
            let mut record = plan.record.lock().await;
            record.submitted_body = Some(std::fs::read(&plan.path).unwrap());
            record.observed_body = record.submitted_body.clone();
        }
        let plan_id = plan.record.lock().await.id.clone();

        hub.start_with_mode(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-ordinary-write".into(),
                turn_id: 1,
                input: "把 note.txt 改一下".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id,
            },
            RunMode::Execute,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        assert_eq!(
            std::fs::read_to_string(workspace_root.join("note.txt")).unwrap(),
            "changed\n"
        );
        let detail = hub.get_plan("s-ordinary-write", &plan_id).await.unwrap();
        assert_eq!(detail.plan.status, PlanStatus::Pending);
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "在吗".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
            let agent = ensure_main_slot(&mut sessions, "s1");
            agent.cancel = Some(CancellationToken::new());
            agent.active_turn = Some(1);
            agent.last_turn = 1;
        }

        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: s1_id(),
                    turn_id: 1,
                    input: "hi".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some("http://127.0.0.1:1".into()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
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
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "hi".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some("http://127.0.0.1:1".into()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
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
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "hi".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "unknown".into(),
                        model: "deepseek-flash".into(),
                        base_url: None,
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "再试".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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

    fn context_text(messages: &[serde_json::Value], prefix: &str) -> String {
        messages
            .iter()
            .filter(|message| message["role"] == "system")
            .filter_map(|message| message["content"].as_str())
            .find(|text| text.starts_with(prefix))
            .unwrap_or_else(|| panic!("缺少 {prefix} 上下文"))
            .to_string()
    }

    #[tokio::test]
    async fn failed_start_keeps_user_message_for_next_turn() {
        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "先问一句".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "unknown".into(),
                    model: "deepseek-flash".into(),
                    base_url: None,
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "再试".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
    async fn failed_plan_preparation_keeps_user_message_for_next_turn() {
        let runtime = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(runtime.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        std::fs::write(workspaces.plans_dir(), "blocked").unwrap();

        let hub = AgentHub::new();
        let first = hub
            .start_with_mode(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "s-plan-failed".into(),
                    turn_id: 1,
                    input: "先记住这句".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: None,
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: workspace_id.clone(),
                },
                RunMode::Plan,
                Some("sk-test"),
                &workspaces,
                Arc::new(|_| {}),
            )
            .await
            .unwrap_err();
        assert!(first.to_string().contains("计划目录"));
        std::fs::remove_file(workspaces.plans_dir()).unwrap();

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

        hub.start_with_mode(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-plan-failed".into(),
                turn_id: 1,
                input: "再试".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id,
            },
            RunMode::Plan,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        let body = request_body(requests.last().unwrap());
        assert!(body.contains("先记住这句"));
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "在吗".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "继续".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "写长文".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "接着写".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
                    turn_id: 1,
                    input: "在吗".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: Some(4096),
                    },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "继续".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: Some(4096),
                },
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
                        mode: RunMode::Execute,
                        session_id: "s1".into(),
                        turn_id: 1,
                        input: "在吗".into(),
                        model_params: AgentModelParamsDto {
                            provider_id: "deepseek".into(),
                            model: "deepseek-flash".into(),
                            base_url: Some(server.uri()),
                            reasoning_enabled: false,
                            reasoning_effort: None,
                            max_output_tokens: None,
                        },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "在吗".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 1,
                input: "先问".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
                mode: RunMode::Execute,
                session_id: "s1".into(),
                turn_id: 2,
                input: "再问".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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

    impl AgentHub {
        async fn start_with_mode(
            &self,
            http: &Client,
            mut request: AgentStartRequestDto,
            mode: RunMode,
            api_key: Option<&str>,
            workspaces: &WorkspaceService,
            emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        ) -> AppResult<()> {
            request.mode = mode;
            self.start(http, request, api_key, workspaces, emit).await
        }
    }

    fn start_request(session: &str, turn: u32, input: &str, base: &str) -> AgentStartRequestDto {
        AgentStartRequestDto {
            mode: RunMode::Execute,
            session_id: session.into(),
            turn_id: turn,
            input: input.into(),
            model_params: AgentModelParamsDto {
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(base.into()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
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
            mode: RunMode::Execute,
            session_id: session.into(),
            steer_id: id.into(),
            turn_id: turn,
            input: input.into(),
            model_params: AgentModelParamsDto {
                provider_id: "deepseek".into(),
                model: "deepseek-flash".into(),
                base_url: Some(base.into()),
                reasoning_enabled: false,
                reasoning_effort: None,
                max_output_tokens: None,
            },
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
        let user_index = third_messages
            .iter()
            .rposition(|message| message["role"] == "user")
            .unwrap();
        assert!(context_index < user_index);
        assert_eq!(third_messages[user_index - 1]["role"], "system");
        assert!(third_messages[user_index - 1]["content"]
            .as_str()
            .unwrap()
            .starts_with("<current-mode>"));
        assert_eq!(third_messages[user_index]["role"], "user");
        assert_eq!(third_messages[user_index]["content"], "当前在哪个目录");
        assert_eq!(user_index + 1, third_messages.len());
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
        assert!(first.contains("<workspace-context>"));
        assert!(first.contains("工作区根路径"));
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
            .contains("本轮不提供工具 no_such_tool"));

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
        for id in ["c1", "c2", "c3"] {
            assert!(kinds.contains(&format!("start:{id}")));
        }
        assert!(!kinds.contains(&"start:c4".to_string()));
        assert!(kinds.contains(&"finish:c1:false".to_string()));
        assert!(kinds.contains(&"finish:c3:true".to_string()));
        assert!(!kinds.contains(&"finish:c4:true".to_string()));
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
        let items = &main_slot(&sessions, "limit").unwrap().items;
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
        assert_eq!(main_slot(&sessions, "steer-cancel").unwrap().last_turn, 2);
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
        assert_eq!(main_slot(&sessions, "stale-steer").unwrap().last_turn, 3);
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
        assert!(main_slot(&sessions, "fail-before")
            .is_some_and(|agent| agent.pending_steers.is_empty()));
    }

    #[tokio::test]
    async fn late_steer_after_failed_start_after_register_is_discarded() {
        let hub = AgentHub::new();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "fail-after".into(),
                turn_id: 1,
                input: "问".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "unknown".into(),
                    model: "deepseek-flash".into(),
                    base_url: None,
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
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
        assert_eq!(main_slot(&sessions, "fail-after").unwrap().last_turn, 1);
        assert_eq!(
            main_slot(&sessions, "fail-after")
                .unwrap()
                .failed_start_turn,
            1
        );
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
        assert_eq!(main_slot(&sessions, "fail-loop").unwrap().last_turn, 1);
        assert_eq!(
            main_slot(&sessions, "fail-loop").unwrap().failed_start_turn,
            1
        );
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
            ensure_main_slot(&mut sessions, "fail-order").steer.clone()
        };

        // 先卡住队列，等启动停在 open；再让接手任务排进等待队列，打开后由它握住，失败收尾便停在关队列
        let gate = queue.clone().lock_owned().await;
        let start_hub = hub.clone();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    AgentStartRequestDto {
                        mode: RunMode::Execute,
                        session_id: "fail-order".into(),
                        turn_id: 1,
                        input: "hi".into(),
                        model_params: AgentModelParamsDto {
                            provider_id: "unknown".into(),
                            model: "deepseek-flash".into(),
                            base_url: None,
                            reasoning_enabled: false,
                            reasoning_effort: None,
                            max_output_tokens: None,
                        },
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
        assert!(main_slot(&sessions, "fail-order").is_some_and(|agent| agent.cancel.is_none()));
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
            main_slot(&sessions, "deadlock").unwrap().steer.clone()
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

    #[tokio::test]
    async fn steer_twice_during_approval_then_allow_continues_the_turn() {
        let server = MockServer::start().await;
        let command = if cfg!(windows) {
            "Write-Output approved"
        } else {
            "printf approved"
        };
        let args = serde_json::json!({ "command": command, "timeout_seconds": 30 }).to_string();
        mount_once(&server, tool_calls_sse(&[("c1", "run_shell", &args)]), 0).await;
        mount_once(
            &server,
            "data: {\"choices\":[{\"delta\":{\"content\":\"已停下，等你决定。\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into(),
            0,
        )
        .await;

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let start_hub = hub.clone();
        let uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    start_request("approve-steer", 1, "看一下路径", &uri),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(move |event| events_clone.lock().unwrap().push(event)),
                )
                .await
        });

        let call_id = tokio::time::timeout(std::time::Duration::from_secs(8), async {
            loop {
                if let Some(call_id) = events.lock().unwrap().iter().find_map(|event| match event {
                    AgentEventDto::ApprovalRequired { call_id, .. } => Some(call_id.clone()),
                    _ => None,
                }) {
                    break call_id;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("应进入审批等待");

        for (id, text) in [("st1", "先停一下，等我决定"), ("st2", "先停一下，等我决定")]
        {
            let outcome = hub
                .steer(
                    &Client::new(),
                    steer_request("approve-steer", id, 1, text, &server.uri()),
                    Some("sk-test"),
                    test_workspaces(),
                    Arc::new(|_| {}),
                )
                .await
                .unwrap();
            assert_eq!(outcome, AgentSteerOutcome::Queued);
        }
        hub.approve("approve-steer", &call_id, ApprovalDecision::Allow)
            .await
            .unwrap();
        start.await.unwrap().unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let follow_up = request_body(&requests[1]);
        assert!(follow_up.contains("先停一下，等我决定"));
        let got = events.lock().unwrap();
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::SteerInjected { steer_ids, .. }
                if steer_ids == &vec!["st1".to_string(), "st2".to_string()]
        )));
        assert!(got.iter().any(|event| matches!(
            event,
            AgentEventDto::TextDelta { text, .. } if text == "已停下，等你决定。"
        )));
    }
}
