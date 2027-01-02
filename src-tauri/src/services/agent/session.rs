//! 会话表：运行句柄在进程内，条目与计划记录与主库同步。同一 agent 同时只允许一个顶层循环。

use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use reqwest::Client;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use super::config::{AgentConfig, MAIN_AGENT_ID};
use super::events::EventSink;
use super::interaction::InteractionBroker;
use super::outside::OutsideAccess;
use super::paths::AgentPaths;
use super::persist::StoredItem;
use super::plan::{self, PlanRecord, SharedPlan};
use super::runner::{self, RunContext, SteerEntry, SteerQueue};
use super::session_db;
use super::title::{
    parse_title_decision, title_max_tokens, title_system_prompt, title_user_prompt, TitleDecision,
};
use super::tools::{PlanContext, PlanTurnState, ReadState};
use crate::db::manager::DbManager;
use crate::dto::agent::{
    AgentEventDto, AgentExecutePlanRequestDto, AgentItemPageDto, AgentModelParamsDto,
    AgentSessionDto, AgentStartRequestDto, AgentSteerOutcome, AgentSteerRequestDto,
    AgentSteerResultDto, AgentTurnAcceptedDto, AgentUpdateSessionDto, AgentUsageDto,
    ApprovalDecision, PendingApprovalDto, PendingQuestionDto, PlanDetailDto, PlanDto, PlanStatus,
    QuestionAnswerDto, QueuedSteerDto, RunMode,
};
use crate::error::{AppError, AppResult};
use crate::services::llm::{Item, ModelAdapter, OpenAiChatAdapter};
use crate::services::providers::resolve_base_url;
use crate::services::secrets;
use crate::services::workspace::WorkspaceService;

/// 会话事件出口；返回 false 表示对端已断开
pub type AgentEmit = Arc<dyn Fn(AgentEventDto) -> bool + Send + Sync>;

struct Subscription {
    /// 当前接收端；重订时只换这里，进行中的轮次下次发送就会走到新 Channel
    emit: Arc<std::sync::Mutex<AgentEmit>>,
    send_lock: Arc<std::sync::Mutex<()>>,
    active_cancel: Arc<std::sync::Mutex<Option<(u32, CancellationToken)>>>,
    /// 已发出的最大事件序号
    event_seq: Arc<std::sync::atomic::AtomicU64>,
    /// 历史落库时覆盖到的事件序号
    history_seq: Arc<std::sync::atomic::AtomicU64>,
    /// 与这次落库对应的进行中轮次；空闲为 None
    history_turn: Arc<std::sync::Mutex<Option<u32>>>,
    /// 与这次落库对应、仍在排队的插话
    history_steers: Arc<std::sync::Mutex<Vec<QueuedSteerDto>>>,
    /// 尚未被历史覆盖的事件；重订时补给新接收端
    pending: Arc<std::sync::Mutex<Vec<AgentEventDto>>>,
}

/// 一个 agent 的对话历史与运行状态。M2～M6 每个会话只登记主 agent，M7 起同一会话按 agent_id 登记多个，
/// 取消、插话与轮次判断都只作用于各自的登记。
#[derive(Default)]
struct AgentSlot {
    items: Vec<Item>,
    /// 与 items 对齐的落库标记
    item_flags: Vec<StoredItem>,
    /// 与 items 对齐的轮次；0 表示系统提示等前缀
    item_turns: Vec<u32>,
    cancel: Option<CancellationToken>,
    steer: SteerQueue,
    /// 当前正在跑的轮次；空闲为 None
    active_turn: Option<u32>,
    /// 已开始启动、尚未登记 active_turn；拉取据此视为忙碌
    starting: bool,
    /// 已登记过的最大轮次；用于丢掉本轮结束后的迟到取消
    last_turn: u32,
    /// 最近一次被取消的轮次；该轮晚到的插话不再开新一轮
    last_cancelled_turn: u32,
    /// 本轮循环失败的轮次；之后针对该轮的迟到插话不能按空闲路径开新一轮
    last_failed_turn: u32,
    runtime: Option<RunContext>,
    mode: RunMode,
    /// 按工作区记录本 agent 读过的文件，写前校验用
    read_states: HashMap<String, Arc<ReadState>>,
    interaction: Arc<InteractionBroker>,
    outside: Option<Arc<OutsideAccess>>,
    /// 本轮后台循环；移除工作区时等到收尾结束
    run_join: Option<JoinHandle<()>>,
}

/// 会话：工作区与当前计划按会话共享，运行状态按 agent 分开登记
#[derive(Default)]
struct Session {
    /// 会话绑定的工作区
    workspace_id: Option<String>,
    current_plan_ids: HashMap<String, String>,
    agents: HashMap<String, AgentSlot>,
    /// 同一会话的标题任务按到达顺序排队
    title_queue: VecDeque<TitleJob>,
    /// 该会话是否已有标题 worker 在跑
    title_worker: bool,
    /// 正在执行的标题任务及其取消令牌
    title_inflight: Option<TitleInflight>,
    /// 最近一次已经落定的标题，供下一次决定沿用或更换
    settled_title: Option<String>,
    /// 标题提交与作废互斥，避免检查通过后仍被取消写入
    title_commit: Arc<Mutex<()>>,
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

/// 一次标题刷新入队所需的参数
struct TitleRefresh<'a> {
    http: &'a Client,
    api_key: Option<&'a str>,
    session_id: &'a str,
    turn_id: u32,
    steer_id: Option<&'a str>,
    message: &'a str,
    model_params: &'a AgentModelParamsDto,
}

/// 后台标题任务；同一会话只按队列顺序执行
struct TitleJob {
    db: DbManager,
    http: Client,
    api_key: Option<String>,
    session_id: String,
    message: String,
    model_params: AgentModelParamsDto,
    turn_id: u32,
    /// 插话任务带上插话 id；开轮消息为空
    steer_id: Option<String>,
    cancel: CancellationToken,
    /// 入队时的内存会话世代；换库后旧任务不得写新库
    store_generation: u64,
}

/// 正在执行的标题任务
struct TitleInflight {
    turn_id: u32,
    steer_id: Option<String>,
    cancel: CancellationToken,
}

/// 作废尚未写成功的标题任务
enum TitleAbort {
    /// 该轮全部未完成任务，含开轮消息
    Turn(u32),
    /// 仅作废这些被丢弃插话对应的任务
    Steers(Vec<String>),
    /// 该会话全部未完成任务
    All,
}

/// 作废尚未写成功的标题任务；`turn_id` 为空时清掉该会话全部未完成任务
fn abort_unfinished_titles(session: &mut Session, turn_id: Option<u32>) {
    abort_titles_matching(session, |job_turn, _| {
        turn_id.map(|id| job_turn == id).unwrap_or(true)
    });
}

/// 作废这些插话对应、尚未写成功的标题任务
fn abort_steer_titles(session: &mut Session, steer_ids: &[String]) {
    abort_titles_matching(session, |_, steer_id| {
        steer_id.is_some_and(|id| steer_ids.iter().any(|wanted| wanted == id))
    });
}

fn abort_titles_matching(session: &mut Session, should_drop: impl Fn(u32, Option<&str>) -> bool) {
    session.title_queue.retain(|job| {
        if should_drop(job.turn_id, job.steer_id.as_deref()) {
            job.cancel.cancel();
            false
        } else {
            true
        }
    });
    if let Some(inflight) = &session.title_inflight {
        if should_drop(inflight.turn_id, inflight.steer_id.as_deref()) {
            inflight.cancel.cancel();
        }
    }
}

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
    input: String,
    model_params: AgentModelParamsDto,
    workspace_id: String,
    mode: RunMode,
    explicit_plan_execution: bool,
    /// 由插话开出新一轮时带上，写入 TurnStarted
    steer_id: Option<String>,
}

impl From<AgentStartRequestDto> for TurnParams {
    fn from(request: AgentStartRequestDto) -> Self {
        Self {
            session_id: request.session_id,
            input: request.input,
            model_params: request.model_params,
            workspace_id: request.workspace_id,
            mode: request.mode,
            explicit_plan_execution: false,
            steer_id: None,
        }
    }
}

impl From<AgentSteerRequestDto> for TurnParams {
    fn from(request: AgentSteerRequestDto) -> Self {
        Self {
            session_id: request.session_id,
            input: request.input,
            model_params: request.model_params,
            workspace_id: request.workspace_id,
            mode: request.mode,
            explicit_plan_execution: false,
            steer_id: Some(request.steer_id),
        }
    }
}

/// 准备阶段的产物；全部成功后才登记轮次
struct PreparedTurn {
    params: TurnParams,
    session_id: String,
    input: String,
    workspace_root: PathBuf,
    turn_plan: Option<PlanContext>,
    adapter: Arc<dyn ModelAdapter>,
    emit: AgentEmit,
    http: Client,
    api_key: Option<String>,
}

/// 一轮结束时的收尾入参
struct FinishTurn<'a> {
    session_id: &'a str,
    turn_id: u32,
    steer: &'a SteerQueue,
    events: &'a EventSink,
    interaction: &'a InteractionBroker,
    outside: &'a OutsideAccess,
    plan_update: Option<PlanDto>,
    result: Result<runner::RunOutcome, Box<runner::RunFailure>>,
}

/// 已登记、即将在后台跑的一轮
struct RunningTurn {
    session_id: String,
    turn_id: u32,
    cancel: CancellationToken,
    steer: SteerQueue,
    runtime: RunContext,
    adapter: Arc<dyn ModelAdapter>,
    config: AgentConfig,
    history: Vec<Item>,
    history_flags: Vec<StoredItem>,
    history_turns: Vec<u32>,
    events: EventSink,
    interaction: Arc<InteractionBroker>,
    outside: Arc<OutsideAccess>,
}

/// 会话表，挂在 AppState 上
pub struct AgentHub {
    sessions: Mutex<Sessions>,
    plans: Mutex<HashMap<String, SharedPlan>>,
    paths: AgentPaths,
    subscriptions: Mutex<HashMap<String, Subscription>>,
    persist_lock: Mutex<()>,
    /// 串行化从库装入会话，避免半成品占位
    load_lock: Mutex<()>,
    /// 拉取换库后内存会话作废时递增，供前端判断是否丢掉聊天缓存
    store_generation: AtomicU64,
    db: Option<DbManager>,
    /// 单测默认关闭，避免标题请求抢走对话 mock；生产与标题用例再打开
    title_enabled: std::sync::atomic::AtomicBool,
    /// 单测把主循环轮数上限压低，便于覆盖达到上限时丢弃插话
    #[cfg(test)]
    max_turns_override: std::sync::atomic::AtomicU32,
    /// 单测在条目已写入、水位尚未推进时暂停，用来确认历史读取会等待
    #[cfg(test)]
    persist_hold: Mutex<Option<PersistHold>>,
}

#[cfg(test)]
struct PersistHold {
    reached: Arc<tokio::sync::Notify>,
    release: Arc<tokio::sync::Notify>,
}

impl AgentHub {
    pub fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            plans: Mutex::new(HashMap::new()),
            paths: AgentPaths::isolated(),
            subscriptions: Mutex::new(HashMap::new()),
            persist_lock: Mutex::new(()),
            load_lock: Mutex::new(()),
            store_generation: AtomicU64::new(0),
            db: None,
            title_enabled: std::sync::atomic::AtomicBool::new(!cfg!(test)),
            #[cfg(test)]
            max_turns_override: std::sync::atomic::AtomicU32::new(0),
            #[cfg(test)]
            persist_hold: Mutex::new(None),
        }
    }

    /// 打开会话标题生成；单测默认关闭
    #[cfg(test)]
    pub fn enable_title_generation(&self) {
        self.title_enabled.store(true, Ordering::SeqCst);
    }

    /// 单测覆盖主循环轮数上限；0 表示沿用默认值
    #[cfg(test)]
    pub fn set_max_turns(&self, max_turns: u32) {
        self.max_turns_override.store(max_turns, Ordering::SeqCst);
    }

    /// 接入主库后，会话、条目、计划与用量会落库
    pub fn with_db(mut self, db: DbManager) -> Self {
        self.db = Some(db);
        self
    }

    /// 订阅会话事件。重复订阅时只替换接收端，保留发送锁和取消槽，开发环境 StrictMode 会订两次。
    /// 返回当前历史已覆盖到的事件序号。
    pub async fn subscribe(&self, session_id: &str, emit: AgentEmit) -> AppResult<u64> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        let mut subscriptions = self.subscriptions.lock().await;
        if let Some(existing) = subscriptions.get(session_id) {
            // 与发送共用同一把锁，避免替换过程中同一事件落到新旧两个接收端
            let _guard = existing.send_lock.lock().expect("发送锁 poisoned");
            *existing.emit.lock().expect("订阅锁 poisoned") = emit.clone();
            // 刷新后旧页面已经收过的增量，要补给新页面；已写入历史的由前端按序号丢掉
            let pending = existing.pending.lock().expect("事件缓冲 poisoned").clone();
            for event in pending {
                let _ = emit(event);
            }
            return Ok(existing.history_seq.load(Ordering::SeqCst));
        }
        subscriptions.insert(
            session_id.to_string(),
            Subscription {
                emit: Arc::new(std::sync::Mutex::new(emit)),
                send_lock: Arc::new(std::sync::Mutex::new(())),
                active_cancel: Arc::new(std::sync::Mutex::new(None)),
                event_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                history_seq: Arc::new(std::sync::atomic::AtomicU64::new(0)),
                history_turn: Arc::new(std::sync::Mutex::new(None)),
                history_steers: Arc::new(std::sync::Mutex::new(Vec::new())),
                pending: Arc::new(std::sync::Mutex::new(Vec::new())),
            },
        );
        Ok(0)
    }

    async fn require_subscription(&self, session_id: &str) -> AppResult<Subscription> {
        self.subscriptions
            .lock()
            .await
            .get(session_id)
            .map(|subscription| Subscription {
                emit: subscription.emit.clone(),
                send_lock: subscription.send_lock.clone(),
                active_cancel: subscription.active_cancel.clone(),
                event_seq: subscription.event_seq.clone(),
                history_seq: subscription.history_seq.clone(),
                history_turn: subscription.history_turn.clone(),
                history_steers: subscription.history_steers.clone(),
                pending: subscription.pending.clone(),
            })
            .ok_or_else(|| AppError::InvalidArgument("请先订阅会话事件".into()))
    }

    /// 串行发送；失败时取消本轮。发送时不取会话锁，避免与收尾互相等待。
    fn serial_emit(&self, session_id: &str, subscription: &Subscription) -> AgentEmit {
        let emit = subscription.emit.clone();
        let send_lock = subscription.send_lock.clone();
        let active_cancel = subscription.active_cancel.clone();
        let event_seq = subscription.event_seq.clone();
        let history_seq = subscription.history_seq.clone();
        let pending = subscription.pending.clone();
        let session_id = session_id.to_string();
        Arc::new(move |mut event| {
            let _guard = send_lock.lock().expect("发送锁 poisoned");
            let seq = event_seq.fetch_add(1, Ordering::SeqCst) + 1;
            event.set_seq(seq);
            pending
                .lock()
                .expect("事件缓冲 poisoned")
                .push(event.clone());
            let current = emit.lock().expect("订阅锁 poisoned").clone();
            let delivered = current(event);
            let covered = history_seq.load(Ordering::SeqCst);
            pending
                .lock()
                .expect("事件缓冲 poisoned")
                .retain(|item| item.seq() > covered);
            if delivered {
                return true;
            }
            tracing::warn!(session_id = %session_id, "会话事件发送失败，取消本轮");
            if let Some((_, cancel)) = active_cancel.lock().expect("取消锁 poisoned").clone() {
                cancel.cancel();
            }
            false
        })
    }

    async fn session_emit(&self, session_id: &str) -> AppResult<AgentEmit> {
        let subscription = self.require_subscription(session_id).await?;
        Ok(self.serial_emit(session_id, &subscription))
    }

    async fn history_seq_of(&self, session_id: &str) -> u64 {
        self.subscriptions
            .lock()
            .await
            .get(session_id)
            .map(|subscription| subscription.history_seq.load(Ordering::SeqCst))
            .unwrap_or(0)
    }

    async fn history_turn_of(&self, session_id: &str) -> Option<u32> {
        self.subscriptions
            .lock()
            .await
            .get(session_id)
            .and_then(|subscription| *subscription.history_turn.lock().expect("历史轮次 poisoned"))
    }

    async fn history_steers_of(&self, session_id: &str) -> Vec<QueuedSteerDto> {
        self.subscriptions
            .lock()
            .await
            .get(session_id)
            .map(|subscription| {
                subscription
                    .history_steers
                    .lock()
                    .expect("历史插话 poisoned")
                    .clone()
            })
            .unwrap_or_default()
    }

    /// 历史写入成功后推进覆盖序号、对应轮次和排队插话，并丢掉已经写进历史的事件
    async fn mark_history_seq(
        &self,
        session_id: &str,
        covered: u64,
        active_turn: Option<u32>,
        queued_steers: Vec<QueuedSteerDto>,
    ) {
        let subscriptions = self.subscriptions.lock().await;
        let Some(subscription) = subscriptions.get(session_id) else {
            return;
        };
        let _guard = subscription.send_lock.lock().expect("发送锁 poisoned");
        subscription.history_seq.store(covered, Ordering::SeqCst);
        *subscription.history_turn.lock().expect("历史轮次 poisoned") = active_turn;
        *subscription
            .history_steers
            .lock()
            .expect("历史插话 poisoned") = queued_steers;
        subscription
            .pending
            .lock()
            .expect("事件缓冲 poisoned")
            .retain(|event| event.seq() > covered);
    }

    #[cfg(test)]
    async fn pause_after_persist_write(&self) {
        let Some(hold) = self.persist_hold.lock().await.take() else {
            return;
        };
        hold.reached.notify_one();
        hold.release.notified().await;
    }

    pub fn with_paths(mut self, paths: AgentPaths) -> Self {
        self.paths = paths;
        self
    }

    fn db(&self) -> Option<&DbManager> {
        self.db.as_ref()
    }

    /// 内存会话作废世代号；拉取换库并 `reset_after_pull` 后递增
    pub fn store_generation(&self) -> u64 {
        self.store_generation.load(Ordering::SeqCst)
    }

    /// 若已接主库且内存还没有该会话，从库重建条目与计划。全部恢复成功后才视为已加载。
    async fn ensure_loaded(&self, session_id: &str) -> AppResult<()> {
        let Some(db) = self.db() else {
            return Ok(());
        };
        let _load = self.load_lock.lock().await;
        {
            let sessions = self.sessions.lock().await;
            if sessions.contains_key(session_id) {
                return Ok(());
            }
        }
        let Some(row) = session_db::load_session_row(db, session_id).await? else {
            return Ok(());
        };
        let live = session_db::load_live_items(db, session_id).await?;
        let plan_rows = session_db::load_plan_rows(db, session_id).await?;
        let mut items = session_db::items_from_live(&live);
        let mut flags: Vec<_> = live.iter().map(|item| item.stored.clone()).collect();
        let mut turns: Vec<_> = live.iter().map(|item| item.turn_id).collect();
        let last_turn = turns.iter().copied().max().unwrap_or(0);
        let closed = runner::close_unpaired_tool_calls(&mut items, &mut flags, &mut turns);
        if closed {
            let _guard = self.persist_lock.lock().await;
            session_db::sync_items(db, session_id, &items, &flags, &turns).await?;
        }
        let mode = match row.mode.as_str() {
            "ask" => RunMode::Ask,
            "plan" => RunMode::Plan,
            _ => RunMode::Execute,
        };
        let mut restored_plans = Vec::new();
        let mut current_plan_ids = HashMap::new();
        if let Some(plans_dir) = self.paths.plans_dir.clone() {
            for plan_row in plan_rows {
                if self.plans.lock().await.contains_key(&plan_row.id) {
                    if matches!(
                        session_db::plan_status(&plan_row),
                        PlanStatus::Pending | PlanStatus::Running
                    ) {
                        current_plan_ids.insert(plan_row.workspace_id.clone(), plan_row.id.clone());
                    }
                    continue;
                }
                let (plans_root, workspace_plans) =
                    plan::prepare_workspace_plans_dir(&plans_dir, &plan_row.workspace_id)
                        .map_err(AppError::Config)?;
                let path = workspace_plans.join(format!("{}.md", plan_row.id));
                let mut record = PlanRecord::new(
                    plan_row.id.clone(),
                    plan_row.session_id.clone(),
                    plan_row.workspace_id.clone(),
                    plans_root,
                    path,
                );
                record.title = plan_row.title.clone();
                record.summary = plan_row.summary.clone();
                record.status = session_db::plan_status(&plan_row);
                plan::restore_submitted_state(
                    &mut record,
                    plan_row.submitted != 0,
                    plan_row.submitted_hash.clone(),
                );
                if matches!(record.status, PlanStatus::Pending | PlanStatus::Running) {
                    current_plan_ids.insert(plan_row.workspace_id.clone(), plan_row.id.clone());
                }
                restored_plans.push(record);
            }
        }
        {
            let mut sessions = self.sessions.lock().await;
            if sessions.contains_key(session_id) {
                return Ok(());
            }
            let session = sessions.entry(session_id.to_string()).or_default();
            session.workspace_id = Some(row.workspace_id.clone());
            session.current_plan_ids = current_plan_ids;
            let agent = session.main_mut();
            agent.items = items;
            agent.item_flags = flags;
            agent.item_turns = turns;
            agent.last_turn = last_turn;
            agent.mode = mode;
        }
        let mut plans = self.plans.lock().await;
        for record in restored_plans {
            plans
                .entry(record.id.clone())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(record)));
        }
        Ok(())
    }

    async fn persist_items(&self, session_id: &str) -> AppResult<()> {
        let Some(db) = self.db() else {
            return Ok(());
        };
        let _guard = self.persist_lock.lock().await;
        // 先取出序号计数，再和条目放进同一次会话锁，避免中间新发出的事件被算进已覆盖范围
        let event_seq = {
            self.subscriptions
                .lock()
                .await
                .get(session_id)
                .map(|subscription| subscription.event_seq.clone())
        };
        let (items, flags, turns, covered, active_turn, queued_steers) = {
            let sessions = self.sessions.lock().await;
            let Some(agent) = main_slot(&sessions, session_id) else {
                return Ok(());
            };
            let covered = event_seq
                .as_ref()
                .map(|seq| seq.load(Ordering::SeqCst))
                .unwrap_or(0);
            // 先会话后队列，与 steer 入队时相同；steerQueued 也在这两把锁内发出
            let queued_steers = agent
                .steer
                .lock()
                .await
                .snapshot()
                .into_iter()
                .map(|entry| QueuedSteerDto {
                    steer_id: entry.id,
                    text: entry.text,
                    waiting_approval: entry.waiting_approval,
                    ends_question: entry.ends_question,
                })
                .collect();
            (
                agent.items.clone(),
                agent.item_flags.clone(),
                agent.item_turns.clone(),
                covered,
                agent.active_turn,
                queued_steers,
            )
        };
        session_db::sync_items(db, session_id, &items, &flags, &turns).await?;
        #[cfg(test)]
        self.pause_after_persist_write().await;
        self.mark_history_seq(session_id, covered, active_turn, queued_steers)
            .await;
        Ok(())
    }

    async fn persist_items_logged(&self, session_id: &str) {
        if let Err(err) = self.persist_items(session_id).await {
            tracing::warn!("写入会话条目失败: {err}");
        }
    }

    /// 运行中条目变更时同步内存并落库
    async fn apply_live_history(
        &self,
        session_id: &str,
        items: Vec<Item>,
        flags: Vec<StoredItem>,
        turns: Vec<u32>,
    ) {
        {
            let mut sessions = self.sessions.lock().await;
            if let Some(agent) = main_slot_mut(&mut sessions, session_id) {
                agent.items = items;
                agent.item_flags = flags;
                agent.item_turns = turns;
            }
        }
        self.persist_items_logged(session_id).await;
    }

    /// 拉取换库后丢掉过期内存会话与计划，下次从新库重建
    pub async fn reset_after_pull(&self) {
        self.wait_for_titles().await;
        self.abort_all_titles().await;
        self.wait_for_titles().await;
        self.sessions.lock().await.clear();
        self.plans.lock().await.clear();
        {
            let subscriptions = self.subscriptions.lock().await;
            for subscription in subscriptions.values() {
                let _guard = subscription.send_lock.lock().expect("发送锁 poisoned");
                subscription
                    .pending
                    .lock()
                    .expect("事件缓冲 poisoned")
                    .clear();
                let seq = subscription.event_seq.load(Ordering::SeqCst);
                subscription.history_seq.store(seq, Ordering::SeqCst);
                *subscription.history_turn.lock().expect("历史轮次 poisoned") = None;
                subscription
                    .history_steers
                    .lock()
                    .expect("历史插话 poisoned")
                    .clear();
            }
        }
        self.store_generation.fetch_add(1, Ordering::SeqCst);
    }

    async fn persist_current_plan(&self, session_id: &str) -> AppResult<()> {
        let Some(db) = self.db() else {
            return Ok(());
        };
        let plan_ids: Vec<String> = {
            let sessions = self.sessions.lock().await;
            sessions
                .get(session_id)
                .map(|session| session.current_plan_ids.values().cloned().collect())
                .unwrap_or_default()
        };
        for id in plan_ids {
            if let Some(plan) = self.get_plan_record(&id).await {
                let record = plan.lock().await;
                session_db::save_plan(db, &record).await?;
            }
        }
        let plans: Vec<SharedPlan> = self.plans.lock().await.values().cloned().collect();
        for plan in plans {
            let record = plan.lock().await;
            if record.session_id == session_id {
                session_db::save_plan(db, &record).await?;
            }
        }
        Ok(())
    }

    /// 取得或创建该工作区的对话
    pub async fn get_session(&self, workspace_id: &str) -> AppResult<AgentSessionDto> {
        let workspace_id = workspace_id.trim();
        if workspace_id.is_empty() {
            return Err(AppError::InvalidArgument("工作区 id 不能为空".into()));
        }
        let Some(db) = self.db() else {
            return Err(AppError::Config("会话存储未就绪".into()));
        };
        let row = session_db::get_or_create_session(db, workspace_id).await?;
        self.ensure_loaded(&row.id).await?;
        if !self.session_busy(&row.id).await {
            session_db::revert_idle_running_plans(db, &row.id).await?;
        }
        self.persist_current_plan(&row.id).await.ok();
        let plan_id = {
            let sessions = self.sessions.lock().await;
            sessions
                .get(&row.id)
                .and_then(|session| session.current_plan_ids.get(workspace_id).cloned())
        };
        let current_plan = if let Some(plan_id) = plan_id {
            if let Some(plan) = self.get_plan_record(&plan_id).await {
                Some(plan.lock().await.dto())
            } else {
                None
            }
        } else {
            None
        };
        let row = session_db::load_session_row(db, &row.id)
            .await?
            .unwrap_or(row);
        let (active_turn, last_turn) = self.runtime_turns(&row.id).await;
        let (pending_approval, pending_question) = self.pending_interaction(&row.id).await;
        Ok(session_db::session_dto(
            &row,
            current_plan,
            active_turn,
            last_turn,
            pending_approval,
            pending_question,
        ))
    }

    async fn pending_interaction(
        &self,
        session_id: &str,
    ) -> (Option<PendingApprovalDto>, Option<PendingQuestionDto>) {
        let sessions = self.sessions.lock().await;
        let Some(agent) = main_slot(&sessions, session_id) else {
            return (None, None);
        };
        let Some(turn_id) = agent.active_turn else {
            return (None, None);
        };
        let pending_approval = agent
            .interaction
            .pending_approval()
            .map(|(call_id, approval)| PendingApprovalDto {
                call_id,
                turn_id,
                approval,
            });
        let pending_question = agent
            .interaction
            .pending_question()
            .map(|(call_id, questions)| PendingQuestionDto {
                call_id,
                turn_id,
                questions,
            });
        (pending_approval, pending_question)
    }

    async fn runtime_turns(&self, session_id: &str) -> (Option<u32>, u32) {
        let sessions = self.sessions.lock().await;
        match main_slot(&sessions, session_id) {
            Some(agent) => (agent.active_turn, agent.last_turn),
            None => (None, 0),
        }
    }

    async fn session_busy(&self, session_id: &str) -> bool {
        let sessions = self.sessions.lock().await;
        main_slot(&sessions, session_id)
            .is_some_and(|agent| agent.active_turn.is_some() || agent.starting)
    }

    /// 打开工作区：写入当前选择并返回该工作区会话。`workspace_id` 为空时按库中记录恢复。
    pub async fn open_workspace(
        &self,
        workspaces: &WorkspaceService,
        workspace_id: Option<&str>,
    ) -> AppResult<AgentSessionDto> {
        let listed = workspaces.list().await?;
        let requested = workspace_id.map(str::trim).filter(|id| !id.is_empty());
        let target = if let Some(id) = requested {
            workspaces.require_registered(id).await?
        } else {
            let stored = if let Some(db) = self.db() {
                let pool = db.get_pool_or_connect().await?;
                crate::db::current_workspace::get_current_workspace(&pool).await?
            } else {
                None
            };
            stored
                .filter(|id| listed.iter().any(|item| item.id == *id))
                .or_else(|| {
                    listed
                        .iter()
                        .find(|item| item.kind == crate::dto::workspace::WorkspaceKind::Chat)
                        .map(|item| item.id.clone())
                })
                .or_else(|| listed.first().map(|item| item.id.clone()))
                .ok_or_else(|| AppError::InvalidArgument("没有可打开的工作区".into()))?
        };
        workspaces.mark_opened(&target).await?;
        if let Some(db) = self.db() {
            let pool = db.get_pool_or_connect().await?;
            crate::db::current_workspace::set_current_workspace(&pool, &target).await?;
        }
        self.get_session(&target).await
    }

    /// 按轮分页加载历史
    pub async fn list_items(
        &self,
        session_id: &str,
        before_seq: Option<i64>,
    ) -> AppResult<AgentItemPageDto> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        self.ensure_loaded(session_id).await?;
        let Some(db) = self.db() else {
            return Err(AppError::Config("会话存储未就绪".into()));
        };
        // 装入过程自己会取 persist_lock，这里必须等它结束再持锁，内容和水位才是同一次落库
        let _guard = self.persist_lock.lock().await;
        let mut page = session_db::list_item_page(db, session_id, before_seq).await?;
        page.history_seq = self.history_seq_of(session_id).await;
        page.active_turn = self.history_turn_of(session_id).await;
        if before_seq.is_none() {
            page.queued_steers = self.history_steers_of(session_id).await;
        }
        Ok(page)
    }

    /// 保存会话的模型、模式与推理
    pub async fn update_session(
        &self,
        request: AgentUpdateSessionDto,
    ) -> AppResult<AgentSessionDto> {
        let session_id = request.session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        self.ensure_loaded(session_id).await?;
        {
            let mut sessions = self.sessions.lock().await;
            let agent = ensure_main_slot(&mut sessions, session_id);
            agent.mode = request.mode;
        }
        let Some(db) = self.db() else {
            return Err(AppError::Config("会话存储未就绪".into()));
        };
        session_db::save_session_prefs(
            db,
            session_id,
            request.provider_id.as_deref(),
            request.model.as_deref(),
            request.mode,
            request.reasoning_enabled,
            request.reasoning_effort.as_deref(),
        )
        .await?;
        let row = session_db::load_session_row(db, session_id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("会话不存在".into()))?;
        let (active_turn, last_turn) = self.runtime_turns(session_id).await;
        let (pending_approval, pending_question) = self.pending_interaction(session_id).await;
        Ok(session_db::session_dto(
            &row,
            None,
            active_turn,
            last_turn,
            pending_approval,
            pending_question,
        ))
    }

    /// 读取占用与本会话累计用量
    pub async fn get_usage(
        &self,
        session_id: &str,
        context_window: Option<u64>,
    ) -> AppResult<AgentUsageDto> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        let Some(db) = self.db() else {
            return Err(AppError::Config("会话存储未就绪".into()));
        };
        session_db::usage_dto(db, session_id, context_window).await
    }

    async fn persist_usage_event(&self, event: session_db::UsageEvent<'_>) {
        let Some(db) = self.db() else {
            return;
        };
        if let Err(err) = session_db::save_usage(db, event).await {
            tracing::warn!("写入用量失败: {err}");
        }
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
        if let Some(db) = self.db() {
            let record = shared.lock().await;
            let _ = session_db::save_plan(db, &record).await;
        }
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
                record.submitted,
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
    /// 会话删除、当前工作区重置、登记删除与路径映射写回同一次成败；本机计划目录清理失败只记日志。
    pub async fn remove_workspace(
        &self,
        workspaces: &WorkspaceService,
        workspace_id: &str,
        plans_dir: &std::path::Path,
    ) -> AppResult<()> {
        let target = self.workspace_plan_cleanup_target(workspace_id, plans_dir)?;
        self.stop_workspace_session(workspace_id).await;
        let _persist = self.persist_lock.lock().await;
        if let Some(db) = self.db() {
            let (_workspace_guard, prep) = workspaces.prepare_remove(workspace_id).await?;
            let pool = db.get_pool_or_connect().await?;
            let mut tx = pool.begin().await?;
            if let Some(row) =
                crate::db::sessions::get_session_by_workspace_on(&mut *tx, workspace_id).await?
            {
                session_db::delete_session_data_on(&mut tx, &row.id).await?;
            }
            let current = crate::db::current_workspace::get_current_workspace_on(&mut *tx).await?;
            if current.as_deref() == Some(workspace_id) {
                crate::db::current_workspace::set_current_workspace_on(
                    &mut *tx,
                    crate::services::workspace::CHAT_WORKSPACE_ID,
                )
                .await?;
            }
            workspaces
                .delete_registration_on(&mut tx, workspace_id)
                .await?;
            if let Err(err) = workspaces.save_remove_paths(&prep) {
                drop(tx);
                return Err(err);
            }
            if let Err(err) = tx.commit().await {
                let _ = workspaces.restore_remove_paths(&prep);
                return Err(err.into());
            }
        } else {
            workspaces.remove(workspace_id).await?;
        }
        drop(_persist);
        if let Err(err) = self.remove_workspace_plans(workspace_id, target).await {
            tracing::warn!("工作区 {workspace_id} 已移除，但清理本机计划目录失败: {err}");
        }
        Ok(())
    }

    /// 归档工作区：停下会话并隐藏登记，对话、计划与路径映射都保留。
    pub async fn archive_workspace(
        &self,
        workspaces: &WorkspaceService,
        workspace_id: &str,
    ) -> AppResult<()> {
        self.stop_workspace_session(workspace_id).await;
        let _persist = self.persist_lock.lock().await;
        workspaces.archive(workspace_id).await?;
        if let Some(db) = self.db() {
            let pool = db.get_pool_or_connect().await?;
            let current = crate::db::current_workspace::get_current_workspace(&pool).await?;
            if current.as_deref() == Some(workspace_id) {
                crate::db::current_workspace::set_current_workspace(
                    &pool,
                    crate::services::workspace::CHAT_WORKSPACE_ID,
                )
                .await?;
            }
        }
        Ok(())
    }

    async fn stop_workspace_session(&self, workspace_id: &str) {
        loop {
            let mut joins = Vec::new();
            let mut busy = false;
            {
                let mut sessions = self.sessions.lock().await;
                let ids: Vec<String> = sessions
                    .iter()
                    .filter(|(_, session)| session.workspace_id.as_deref() == Some(workspace_id))
                    .map(|(id, _)| id.clone())
                    .collect();
                for id in ids {
                    if let Some(session) = sessions.get_mut(&id) {
                        for agent in session.agents.values_mut() {
                            if let Some(cancel) = &agent.cancel {
                                cancel.cancel();
                            }
                            agent.interaction.clear_all();
                            if let Some(join) = agent.run_join.take() {
                                joins.push(join);
                            }
                            busy |= agent.starting
                                || agent.active_turn.is_some()
                                || agent.run_join.is_some();
                        }
                    }
                }
            }
            for join in joins {
                let _ = join.await;
            }
            if !busy {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        self.wait_for_workspace_titles(workspace_id).await;
        let mut sessions = self.sessions.lock().await;
        sessions.retain(|_, session| session.workspace_id.as_deref() != Some(workspace_id));
    }

    fn titles_pending(session: &Session) -> bool {
        session.title_worker || !session.title_queue.is_empty() || session.title_inflight.is_some()
    }

    /// 等到全部标题任务落定，避免丢掉内存会话或关池时标题还在写库
    pub async fn wait_for_titles(&self) {
        loop {
            let pending = {
                let sessions = self.sessions.lock().await;
                sessions.values().any(Self::titles_pending)
            };
            if !pending {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    async fn wait_for_workspace_titles(&self, workspace_id: &str) {
        loop {
            let pending = {
                let sessions = self.sessions.lock().await;
                sessions.values().any(|session| {
                    session.workspace_id.as_deref() == Some(workspace_id)
                        && Self::titles_pending(session)
                })
            };
            if !pending {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    }

    async fn abort_all_titles(&self) {
        let session_ids: Vec<String> = self.sessions.lock().await.keys().cloned().collect();
        for session_id in session_ids {
            self.abort_titles(&session_id, TitleAbort::All).await;
        }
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

    /// 取消指定轮次；本轮尚未登记或已经结束时忽略，避免误伤下一轮
    pub async fn cancel(&self, session_id: &str, turn_id: u32) -> AppResult<()> {
        let session_id = session_id.trim();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        let abort_titles = {
            let mut sessions = self.sessions.lock().await;
            let agent = ensure_main_slot(&mut sessions, session_id);
            if agent.active_turn == Some(turn_id) {
                if let Some(cancel) = &agent.cancel {
                    cancel.cancel();
                }
                agent.last_cancelled_turn = turn_id;
                true
            } else {
                false
            }
        };
        if abort_titles {
            self.abort_titles(session_id, TitleAbort::Turn(turn_id))
                .await;
        }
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
        let session_ids: Vec<String> = {
            let mut sessions = self.sessions.lock().await;
            for session in sessions.values_mut() {
                for agent in session.agents.values() {
                    if let Some(cancel) = &agent.cancel {
                        cancel.cancel();
                    }
                    agent.interaction.clear_all();
                }
            }
            sessions.keys().cloned().collect()
        };
        for session_id in session_ids {
            self.abort_titles(&session_id, TitleAbort::All).await;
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

    /// 准备失败时记下界面已展示的提问，供下一轮上下文使用
    async fn remember_unstarted_user_message(&self, session_id: &str, input: String) {
        let mut sessions = self.sessions.lock().await;
        let agent = ensure_main_slot(&mut sessions, session_id);
        if agent.cancel.is_some() {
            return;
        }
        let turn_id = agent.last_turn + 1;
        agent.last_turn = turn_id;
        agent.items.push(Item::User {
            text: input.clone(),
        });
        agent
            .item_flags
            .push(StoredItem::from_item(Item::User { text: input }));
        agent.item_turns.push(turn_id);
        drop(sessions);
        self.persist_items_logged(session_id).await;
    }

    /// 按请求中的运行模式启动一轮对话。`api_key` 仅测试传入；生产路径读凭据库。
    /// 准备成功后登记轮次并立即返回，循环在后台跑完。
    pub async fn start(
        self: &Arc<Self>,
        http: &Client,
        request: AgentStartRequestDto,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
    ) -> AppResult<AgentTurnAcceptedDto> {
        self.accept_turn(http, request.into(), api_key, workspaces)
            .await
    }

    /// 执行中插话：循环仍在接收插话时进入原轮次的队列；本轮已结束时作为普通用户消息，
    /// 按请求中的运行模式开始新的一轮
    pub async fn steer(
        self: &Arc<Self>,
        http: &Client,
        mut request: AgentSteerRequestDto,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
    ) -> AppResult<AgentSteerResultDto> {
        let session_id = request.session_id.trim().to_string();
        let input = request.input.trim().to_string();
        if session_id.is_empty() {
            return Err(AppError::InvalidArgument("会话 id 不能为空".into()));
        }
        if input.is_empty() {
            return Err(AppError::InvalidArgument("消息不能为空".into()));
        }
        let emit = self.session_emit(&session_id).await?;
        let steer_id = if request.steer_id.trim().is_empty() {
            uuid::Uuid::new_v4().to_string()
        } else {
            request.steer_id.trim().to_string()
        };
        request.steer_id = steer_id.clone();
        request.session_id = session_id.clone();
        request.input = input.clone();

        let mut entry = SteerEntry::user(steer_id.clone(), input.clone());
        loop {
            let sessions = self.sessions.lock().await;
            let running =
                main_slot(&sessions, &session_id).is_some_and(|agent| agent.cancel.is_some());
            if running {
                let agent = main_slot(&sessions, &session_id).expect("主 agent 已登记");
                // 当前已是别的轮次：旧轮插话不能写入新一轮队列
                if agent.active_turn != Some(request.turn_id) {
                    if request.turn_id != 0
                        && (agent.last_cancelled_turn == request.turn_id
                            || agent.last_failed_turn == request.turn_id
                            || request.turn_id <= agent.last_turn)
                    {
                        drop(sessions);
                        EventSink::main(session_id.clone(), emit_fn(&emit))
                            .steer_discarded(vec![steer_id]);
                        return Ok(AgentSteerResultDto {
                            outcome: AgentSteerOutcome::Discarded,
                            turn_id: request.turn_id,
                        });
                    }
                } else {
                    let mut queue = agent.steer.lock().await;
                    if queue.is_accepting() {
                        let ends_question = agent.interaction.has_pending_question();
                        let waiting_approval = agent.interaction.has_pending_approval();
                        entry.ends_question = ends_question;
                        entry.waiting_approval = waiting_approval;
                        queue.push(entry);
                        if let Some(runtime) = agent.runtime.as_ref() {
                            if runtime.allows_steer_interrupt() {
                                runtime.generation_interrupt.notify_one();
                            }
                        }
                        // 仍握着队列再通知，保证 SteerQueued 先于随后的 SteerInjected
                        EventSink::main(session_id.clone(), emit_fn(&emit)).steer_queued(
                            steer_id.clone(),
                            input.clone(),
                            waiting_approval,
                            ends_question,
                        );
                        let interaction = agent.interaction.clone();
                        drop(queue);
                        drop(sessions);
                        if ends_question {
                            interaction.end_question_by_message();
                        }
                        self.spawn_title_refresh(TitleRefresh {
                            http,
                            api_key,
                            session_id: &session_id,
                            turn_id: request.turn_id,
                            steer_id: Some(steer_id.as_str()),
                            message: &input,
                            model_params: &request.model_params,
                        })
                        .await;
                        return Ok(AgentSteerResultDto {
                            outcome: AgentSteerOutcome::Queued,
                            turn_id: request.turn_id,
                        });
                    }
                    drop(queue);
                }
            } else {
                let agent = main_slot(&sessions, &session_id);
                if agent.is_some_and(|agent| {
                    (agent.last_cancelled_turn == request.turn_id
                        || agent.last_failed_turn == request.turn_id)
                        && request.turn_id != 0
                }) {
                    drop(sessions);
                    EventSink::main(session_id.clone(), emit_fn(&emit))
                        .steer_discarded(vec![steer_id]);
                    return Ok(AgentSteerResultDto {
                        outcome: AgentSteerOutcome::Discarded,
                        turn_id: request.turn_id,
                    });
                }
                if agent.is_some_and(|agent| request.turn_id < agent.last_turn) {
                    drop(sessions);
                    EventSink::main(session_id.clone(), emit_fn(&emit))
                        .steer_discarded(vec![steer_id]);
                    return Ok(AgentSteerResultDto {
                        outcome: AgentSteerOutcome::Discarded,
                        turn_id: request.turn_id,
                    });
                }
                drop(sessions);
                break;
            }
            drop(sessions);
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        let accepted = self
            .accept_turn(http, request.into(), api_key, workspaces)
            .await?;
        Ok(AgentSteerResultDto {
            outcome: AgentSteerOutcome::Started,
            turn_id: accepted.turn_id,
        })
    }

    /// 用户显式点击计划上的执行。计划归属、正文与会话空闲都在真正登记轮次时校验。
    pub async fn execute_plan(
        self: &Arc<Self>,
        http: &Client,
        request: AgentExecutePlanRequestDto,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
    ) -> AppResult<AgentTurnAcceptedDto> {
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
            if !record.submitted {
                return Err(AppError::InvalidArgument(
                    "当前计划尚未提交，不能执行".into(),
                ));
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
            input: "执行当前计划".to_string(),
            model_params: request.model_params,
            workspace_id,
            mode: RunMode::Execute,
            explicit_plan_execution: true,
            steer_id: None,
        };
        self.accept_turn(http, params, api_key, workspaces).await
    }

    async fn accept_turn(
        self: &Arc<Self>,
        http: &Client,
        request: TurnParams,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
    ) -> AppResult<AgentTurnAcceptedDto> {
        let prepared = self
            .prepare_turn(http, request, api_key, workspaces)
            .await?;
        let running = self.register_turn(prepared).await?;
        let turn_id = running.turn_id;
        self.spawn_turn(running).await;
        Ok(AgentTurnAcceptedDto { turn_id })
    }

    /// 用户消息发出后把标题任务排进该会话队列；失败只记日志，不打断对话
    async fn spawn_title_refresh(self: &Arc<Self>, refresh: TitleRefresh<'_>) {
        if !self.title_enabled.load(Ordering::SeqCst) {
            return;
        }
        let Some(db) = self.db().cloned() else {
            return;
        };
        let store_generation = self.store_generation();
        let should_spawn = {
            let mut sessions = self.sessions.lock().await;
            let Some(session) = sessions.get_mut(refresh.session_id) else {
                return;
            };
            let Some(parent) = session.main().and_then(|agent| agent.cancel.clone()) else {
                return;
            };
            session.title_queue.push_back(TitleJob {
                db,
                http: refresh.http.clone(),
                api_key: refresh.api_key.map(str::to_string),
                session_id: refresh.session_id.to_string(),
                message: refresh.message.to_string(),
                model_params: refresh.model_params.clone(),
                turn_id: refresh.turn_id,
                steer_id: refresh.steer_id.map(str::to_string),
                cancel: parent.child_token(),
                store_generation,
            });
            if session.title_worker {
                false
            } else {
                session.title_worker = true;
                true
            }
        };
        if should_spawn {
            let hub = Arc::clone(self);
            let session_id = refresh.session_id.to_string();
            tokio::spawn(async move {
                hub.run_title_worker(&session_id, store_generation).await;
            });
        }
    }

    /// 同一会话按队列顺序生成标题；队列空了才停下
    async fn run_title_worker(self: Arc<Self>, session_id: &str, store_generation: u64) {
        loop {
            if self.store_generation() != store_generation {
                return;
            }
            let job = {
                let mut sessions = self.sessions.lock().await;
                if self.store_generation() != store_generation {
                    return;
                }
                let Some(session) = sessions.get_mut(session_id) else {
                    return;
                };
                match session.title_queue.pop_front() {
                    Some(job) => {
                        session.title_inflight = Some(TitleInflight {
                            turn_id: job.turn_id,
                            steer_id: job.steer_id.clone(),
                            cancel: job.cancel.clone(),
                        });
                        job
                    }
                    None => {
                        session.title_worker = false;
                        session.title_inflight = None;
                        return;
                    }
                }
            };
            if !job.cancel.is_cancelled() {
                if let Err(err) = self.refresh_title(&job).await {
                    if !job.cancel.is_cancelled() {
                        tracing::warn!("更新会话标题失败: {err}");
                    }
                }
            }
            if self.store_generation() != store_generation {
                return;
            }
            let mut sessions = self.sessions.lock().await;
            if self.store_generation() != store_generation {
                return;
            }
            if let Some(session) = sessions.get_mut(session_id) {
                session.title_inflight = None;
            }
        }
    }

    async fn previous_title(&self, job: &TitleJob) -> AppResult<Option<String>> {
        {
            let sessions = self.sessions.lock().await;
            if let Some(title) = sessions
                .get(&job.session_id)
                .and_then(|session| session.settled_title.clone())
            {
                return Ok(Some(title));
            }
        }
        let previous = session_db::load_session_row(&job.db, &job.session_id)
            .await?
            .and_then(|row| row.title)
            .and_then(|title| {
                let trimmed = title.trim().to_string();
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                }
            });
        if let Some(title) = previous.clone() {
            let mut sessions = self.sessions.lock().await;
            if let Some(session) = sessions.get_mut(&job.session_id) {
                if session.settled_title.is_none() {
                    session.settled_title = Some(title);
                }
            }
        }
        Ok(previous)
    }

    async fn refresh_title(&self, job: &TitleJob) -> AppResult<()> {
        if job.cancel.is_cancelled() {
            return Ok(());
        }
        let previous = self.previous_title(job).await?;
        let base_url = resolve_base_url(
            &job.model_params.provider_id,
            job.model_params.base_url.as_deref(),
        )?;
        let secret = match job
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            Some(key) => key.to_string(),
            None => secrets::get_provider_secret(&job.model_params.provider_id)?,
        };
        let adapter = OpenAiChatAdapter::new(job.http.clone(), base_url, secret);
        let Some(raw) = adapter
            .complete_text(
                &job.model_params.model,
                title_system_prompt(),
                &title_user_prompt(previous.as_deref(), &job.message),
                title_max_tokens(),
                &job.cancel,
            )
            .await?
        else {
            return Ok(());
        };
        if job.cancel.is_cancelled() {
            return Ok(());
        }
        let Some(decision) = parse_title_decision(&raw, previous.is_some()) else {
            return Ok(());
        };
        let TitleDecision::Replace(title) = decision else {
            return Ok(());
        };
        self.commit_title(job, title).await
    }

    /// 任务仍有效时落库、记下已定标题并推送页头；写库失败不改内存、不推事件
    async fn commit_title(&self, job: &TitleJob, title: String) -> AppResult<()> {
        let gate = {
            let sessions = self.sessions.lock().await;
            sessions
                .get(&job.session_id)
                .map(|session| session.title_commit.clone())
        };
        let Some(gate) = gate else {
            return Ok(());
        };
        let _commit = gate.lock().await;
        {
            let sessions = self.sessions.lock().await;
            if sessions.get(&job.session_id).is_none()
                || job.cancel.is_cancelled()
                || job.store_generation != self.store_generation()
            {
                return Ok(());
            }
        }
        // 作废可能发生在写库期间；打开会话读的是库里的标题，取消后要把旧标题写回去
        let previous = self.previous_title(job).await?;
        session_db::save_session_title(&job.db, &job.session_id, &title).await?;
        if job.store_generation != self.store_generation() || job.cancel.is_cancelled() {
            session_db::save_session_title(
                &job.db,
                &job.session_id,
                previous.as_deref().unwrap_or(""),
            )
            .await?;
            return Ok(());
        }
        {
            let mut sessions = self.sessions.lock().await;
            if job.store_generation != self.store_generation() {
                return Ok(());
            }
            if let Some(session) = sessions.get_mut(&job.session_id) {
                session.settled_title = Some(title.clone());
            }
        }
        if let Ok(emit) = self.session_emit(&job.session_id).await {
            let _ = emit(AgentEventDto::TitleUpdated {
                session_id: job.session_id.clone(),
                agent_id: MAIN_AGENT_ID.to_string(),
                parent_agent_id: None,
                seq: 0,
                title,
            });
        }
        Ok(())
    }

    /// 作废尚未写入的标题；与提交共用同一把锁，避免作废后仍被写入
    async fn abort_titles(&self, session_id: &str, abort: TitleAbort) {
        let gate = {
            let sessions = self.sessions.lock().await;
            sessions
                .get(session_id)
                .map(|session| session.title_commit.clone())
        };
        let Some(gate) = gate else {
            return;
        };
        let _commit = gate.lock().await;
        let mut sessions = self.sessions.lock().await;
        let Some(session) = sessions.get_mut(session_id) else {
            return;
        };
        match abort {
            TitleAbort::Turn(turn_id) => abort_unfinished_titles(session, Some(turn_id)),
            TitleAbort::Steers(steer_ids) => abort_steer_titles(session, &steer_ids),
            TitleAbort::All => abort_unfinished_titles(session, None),
        }
    }

    /// 插话被丢弃后，作废这些插话尚未写入的标题
    async fn abort_titles_for_steers(&self, session_id: &str, steer_ids: Vec<String>) {
        if steer_ids.is_empty() {
            return;
        }
        self.abort_titles(session_id, TitleAbort::Steers(steer_ids))
            .await;
    }

    async fn prepare_turn(
        &self,
        http: &Client,
        request: TurnParams,
        api_key: Option<&str>,
        workspaces: &WorkspaceService,
    ) -> AppResult<PreparedTurn> {
        let session_id = request.session_id.trim().to_string();
        let input = request.input.trim().to_string();
        let provider_id = request.model_params.provider_id.trim().to_string();
        let model = request.model_params.model.trim().to_string();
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
        self.ensure_loaded(&session_id).await?;
        {
            let sessions = self.sessions.lock().await;
            if let Some(bound) = sessions
                .get(&session_id)
                .and_then(|session| session.workspace_id.as_deref())
            {
                if bound != request.workspace_id.trim() {
                    return Err(AppError::InvalidArgument("工作区与当前会话不匹配".into()));
                }
            }
        }
        let emit = self.session_emit(&session_id).await?;
        self.begin_starting(&session_id).await?;
        if workspaces.is_replacing() {
            self.end_starting(&session_id).await;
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
                    return Err(err);
                }
            };

        let (turn_plan, _) = match self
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
                return Err(err);
            }
        };

        let base_url =
            match resolve_base_url(&provider_id, request.model_params.base_url.as_deref()) {
                Ok(url) => url,
                Err(err) => {
                    self.end_starting(&session_id).await;
                    self.remember_unstarted_user_message(&session_id, input)
                        .await;
                    return Err(err);
                }
            };
        let secret = match api_key.map(str::trim).filter(|s| !s.is_empty()) {
            Some(key) => key.to_string(),
            None => match secrets::get_provider_secret(&provider_id) {
                Ok(key) => key,
                Err(err) => {
                    self.end_starting(&session_id).await;
                    self.remember_unstarted_user_message(&session_id, input)
                        .await;
                    return Err(err);
                }
            },
        };
        let adapter: Arc<dyn ModelAdapter> =
            Arc::new(OpenAiChatAdapter::new(http.clone(), base_url, secret));
        Ok(PreparedTurn {
            params: TurnParams {
                session_id: session_id.clone(),
                input: input.clone(),
                model_params: AgentModelParamsDto {
                    provider_id,
                    model,
                    ..request.model_params
                },
                workspace_id: request.workspace_id,
                mode: request.mode,
                explicit_plan_execution: request.explicit_plan_execution,
                steer_id: request.steer_id,
            },
            session_id,
            input,
            workspace_root,
            turn_plan,
            adapter,
            emit,
            http: http.clone(),
            api_key: api_key.map(str::to_string),
        })
    }

    async fn register_turn(self: &Arc<Self>, prepared: PreparedTurn) -> AppResult<RunningTurn> {
        let session_id = prepared.session_id.clone();
        let cancel = CancellationToken::new();
        let (read_state, outside, interaction) = {
            let mut sessions = self.sessions.lock().await;
            let agent = ensure_main_slot(&mut sessions, &session_id);
            let read_state = agent
                .read_states
                .entry(prepared.params.workspace_id.clone())
                .or_insert_with(|| Arc::new(ReadState::new()))
                .clone();
            let outside = agent
                .outside
                .get_or_insert_with(|| Arc::new(OutsideAccess::new()))
                .clone();
            (read_state, outside, agent.interaction.clone())
        };
        let plan_turn = Arc::new(PlanTurnState::default());
        if prepared.params.explicit_plan_execution {
            plan_turn.require_start_before_write();
        }
        let runtime = RunContext::with_read_state(prepared.workspace_root.clone(), read_state)
            .with_workspace(prepared.params.workspace_id.clone())
            .with_paths(Arc::new(self.paths.clone()))
            .with_outside(outside.clone())
            .with_interaction(interaction.clone())
            .with_plan(prepared.turn_plan)
            .with_plan_turn(plan_turn);
        let turn_id;
        let steer;
        let history;
        let history_flags;
        let history_turns;
        {
            let mut sessions = self.sessions.lock().await;
            let session = sessions.entry(session_id.clone()).or_default();
            let agent = session.main_mut();
            if agent.cancel.is_some() {
                agent.starting = false;
                return Err(AppError::InvalidArgument("当前会话已有任务在运行".into()));
            }
            turn_id = agent.last_turn + 1;
            agent.cancel = Some(cancel.clone());
            agent.active_turn = Some(turn_id);
            agent.starting = false;
            agent.last_turn = turn_id;
            agent.mode = prepared.params.mode;
            agent.runtime = Some(runtime.clone());
            steer = agent.steer.clone();
            {
                let mut queue = steer.lock().await;
                queue.open();
            }
            agent.items.push(Item::User {
                text: prepared.input.clone(),
            });
            agent.item_flags.push(StoredItem::from_item(Item::User {
                text: prepared.input.clone(),
            }));
            agent.item_turns.push(turn_id);
            history = agent.items.clone();
            history_flags = agent.item_flags.clone();
            history_turns = agent.item_turns.clone();
            if session.workspace_id.is_none() {
                session.workspace_id = Some(prepared.params.workspace_id.trim().to_string());
            }
        }
        if let Ok(subscription) = self.require_subscription(&session_id).await {
            *subscription.active_cancel.lock().expect("取消锁 poisoned") =
                Some((turn_id, cancel.clone()));
        }
        if let Some(db) = self.db() {
            let _ = session_db::save_session_prefs(
                db,
                &session_id,
                Some(&prepared.params.model_params.provider_id),
                Some(&prepared.params.model_params.model),
                prepared.params.mode,
                prepared.params.model_params.reasoning_enabled,
                prepared.params.model_params.reasoning_effort.as_deref(),
            )
            .await;
        }
        self.persist_items_logged(&session_id).await;
        if let Err(err) = self.persist_current_plan(&session_id).await {
            tracing::warn!("写入当前计划失败: {err}");
        }
        let mut config = AgentConfig::main_agent(
            prepared.params.model_params.provider_id.clone(),
            prepared.params.model_params.model.clone(),
            prepared.params.model_params.reasoning_enabled,
            prepared.params.model_params.reasoning_effort.clone(),
            prepared.params.mode,
        );
        config.max_output_tokens = prepared
            .params
            .model_params
            .max_output_tokens
            .filter(|value| *value > 0);
        #[cfg(test)]
        {
            let over = self.max_turns_override.load(Ordering::SeqCst);
            if over > 0 {
                config.max_turns = over;
            }
        }
        if !prepared.params.explicit_plan_execution {
            self.spawn_title_refresh(TitleRefresh {
                http: &prepared.http,
                api_key: prepared.api_key.as_deref(),
                session_id: &session_id,
                turn_id,
                steer_id: None,
                message: &prepared.input,
                model_params: &prepared.params.model_params,
            })
            .await;
        }
        let events =
            EventSink::main(session_id.clone(), emit_fn(&prepared.emit)).with_turn(turn_id);
        events.turn_started(turn_id, prepared.params.steer_id.clone());
        Ok(RunningTurn {
            session_id,
            turn_id,
            cancel,
            steer,
            runtime,
            adapter: prepared.adapter,
            config,
            history,
            history_flags,
            history_turns,
            events,
            interaction,
            outside,
        })
    }

    async fn spawn_turn(self: &Arc<Self>, running: RunningTurn) {
        let hub = Arc::clone(self);
        let session_id = running.session_id.clone();
        let turn_id = running.turn_id;
        let mut running = running;
        let usage_hub = Arc::clone(&hub);
        let usage_session = session_id.clone();
        running.runtime =
            running
                .runtime
                .with_on_usage(Arc::new(move |input, output, hit, miss, occupancy| {
                    let hub = Arc::clone(&usage_hub);
                    let session_id = usage_session.clone();
                    Box::pin(async move {
                        hub.persist_usage_event(session_db::UsageEvent {
                            session_id: &session_id,
                            turn_id,
                            input_tokens: input,
                            output_tokens: output,
                            cache_hit_tokens: hit,
                            cache_miss_tokens: miss,
                            occupancy: &occupancy,
                        })
                        .await;
                        hub.get_usage(&session_id, None)
                            .await
                            .unwrap_or(AgentUsageDto {
                                input_tokens: Some(input),
                                context_window: None,
                                occupancy: Some(occupancy),
                                totals: crate::dto::agent::UsageTotalsDto {
                                    input_tokens: input,
                                    output_tokens: output,
                                    cache_hit_tokens: hit,
                                    cache_miss_tokens: miss,
                                },
                            })
                    })
                }));
        let history_hub = Arc::clone(&hub);
        let history_session = session_id.clone();
        running.runtime = running.runtime.with_history_persist(
            turn_id,
            running.history_flags.clone(),
            running.history_turns.clone(),
            Arc::new(move |items, flags, turns| {
                let hub = Arc::clone(&history_hub);
                let session_id = history_session.clone();
                Box::pin(async move {
                    hub.apply_live_history(&session_id, items, flags, turns)
                        .await;
                })
            }),
        );
        let discard_hub = Arc::clone(&hub);
        let discard_session = session_id.clone();
        running.runtime = running
            .runtime
            .with_on_steer_discarded(Arc::new(move |steer_ids| {
                let hub = Arc::clone(&discard_hub);
                let session_id = discard_session.clone();
                Box::pin(async move {
                    hub.abort_titles_for_steers(&session_id, steer_ids).await;
                })
            }));
        let join = tokio::spawn({
            let hub = Arc::clone(&hub);
            async move { hub.execute_turn(running).await }
        });
        let watch_session = session_id.clone();
        let watcher = tokio::spawn(async move {
            if join.await.is_err() {
                tracing::error!(session_id = %watch_session, turn_id, "对话循环异常结束");
                hub.finish_crashed(&watch_session, turn_id).await;
            }
        });
        let mut sessions = self.sessions.lock().await;
        if let Some(agent) = main_slot_mut(&mut sessions, &session_id) {
            agent.run_join = Some(watcher);
        }
    }

    async fn execute_turn(&self, running: RunningTurn) {
        let RunningTurn {
            session_id,
            turn_id,
            cancel,
            steer,
            runtime,
            adapter,
            config,
            history,
            history_flags: _,
            history_turns: _,
            events,
            interaction,
            outside,
        } = running;
        let run_plan = runtime.current_plan.clone();
        let plan_turn = runtime.plan_turn.clone();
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
        self.finish_turn(FinishTurn {
            session_id: &session_id,
            turn_id,
            steer: &steer,
            events: &events,
            interaction: &interaction,
            outside: &outside,
            plan_update,
            result,
        })
        .await;
    }

    /// 后台任务崩溃时补发错误与结束，并把执行中的计划退回待执行
    async fn finish_crashed(&self, session_id: &str, turn_id: u32) {
        let (steer, interaction, outside, plan) = {
            let sessions = self.sessions.lock().await;
            let Some(agent) = main_slot(&sessions, session_id) else {
                return;
            };
            if agent.active_turn != Some(turn_id) {
                return;
            }
            (
                agent.steer.clone(),
                agent.interaction.clone(),
                agent
                    .outside
                    .clone()
                    .unwrap_or_else(|| Arc::new(OutsideAccess::new())),
                agent
                    .runtime
                    .as_ref()
                    .and_then(|runtime| runtime.current_plan.clone()),
            )
        };
        let mut plan_update = None;
        if let Some(plan_ctx) = plan {
            let mut record = plan_ctx.record.lock().await;
            if record.status == PlanStatus::Running {
                record.status = PlanStatus::Pending;
                record.clear_execution_state();
                plan_update = Some(record.dto());
            }
        }
        let (items, flags, turns) = {
            let mut sessions = self.sessions.lock().await;
            let Some(agent) = main_slot_mut(&mut sessions, session_id) else {
                return;
            };
            runner::close_unpaired_tool_calls(
                &mut agent.items,
                &mut agent.item_flags,
                &mut agent.item_turns,
            );
            (
                agent.items.clone(),
                agent.item_flags.clone(),
                agent.item_turns.clone(),
            )
        };
        let emit = match self.session_emit(session_id).await {
            Ok(emit) => emit,
            Err(_) => Arc::new(|_| true),
        };
        let events = EventSink::main(session_id.to_string(), emit_fn(&emit)).with_turn(turn_id);
        self.finish_turn(FinishTurn {
            session_id,
            turn_id,
            steer: &steer,
            events: &events,
            interaction: &interaction,
            outside: &outside,
            plan_update,
            result: Err(Box::new(crate::services::agent::runner::RunFailure {
                error: AppError::InvalidArgument("对话循环异常结束".into()),
                items,
                flags,
                turns,
            })),
        })
        .await;
    }

    async fn finish_turn(&self, finish: FinishTurn<'_>) {
        let FinishTurn {
            session_id,
            turn_id,
            steer,
            events,
            interaction,
            outside,
            plan_update,
            result,
        } = finish;
        let leftover_ids = {
            let leftover = steer.lock().await.close_and_discard();
            interaction.clear_all();
            outside.clear_denials();
            let leftover_ids: Vec<String> = leftover.into_iter().map(|entry| entry.id).collect();
            events.steer_discarded(leftover_ids.clone());
            leftover_ids
        };
        self.abort_titles_for_steers(session_id, leftover_ids).await;
        {
            let mut sessions = self.sessions.lock().await;
            if let Some(plan) = plan_update {
                events.plan_updated(plan);
            }
            if let Err(failure) = &result {
                events.error(failure.error.user_message());
            }
            let mut finished = false;
            if let Some(agent) = main_slot_mut(&mut sessions, session_id) {
                if agent.active_turn == Some(turn_id) {
                    agent.cancel = None;
                    agent.active_turn = None;
                    agent.starting = false;
                    agent.runtime = None;
                    match &result {
                        Ok(outcome) => {
                            agent.items = outcome.items.clone();
                            agent.item_flags = outcome.flags.clone();
                            agent.item_turns = outcome.turns.clone();
                            align_item_meta(agent, turn_id);
                            if outcome.cancelled {
                                agent.last_cancelled_turn = turn_id;
                            }
                        }
                        Err(failure) => {
                            agent.items = failure.items.clone();
                            agent.item_flags = failure.flags.clone();
                            agent.item_turns = failure.turns.clone();
                            align_item_meta(agent, turn_id);
                            agent.last_failed_turn = turn_id;
                        }
                    }
                    finished = true;
                }
            }
            if finished {
                let cancelled = matches!(&result, Ok(outcome) if outcome.cancelled);
                events.turn_finished(cancelled);
            }
        }
        self.persist_items_logged(session_id).await;
        if let Err(err) = self.persist_current_plan(session_id).await {
            tracing::warn!("写入当前计划失败: {err}");
        }
        if let Ok(subscription) = self.require_subscription(session_id).await {
            let mut slot = subscription.active_cancel.lock().expect("取消锁 poisoned");
            // TurnFinished 发出后下一轮可能已写入新令牌，只能清本轮
            if slot
                .as_ref()
                .is_some_and(|(active_turn, _)| *active_turn == turn_id)
            {
                *slot = None;
            }
        }
    }
}

fn align_item_meta(agent: &mut AgentSlot, turn_id: u32) {
    if agent.item_flags.len() > agent.items.len() {
        agent.item_flags.truncate(agent.items.len());
    }
    if agent.item_turns.len() > agent.items.len() {
        agent.item_turns.truncate(agent.items.len());
    }
    while agent.item_flags.len() < agent.items.len() {
        let item = agent.items[agent.item_flags.len()].clone();
        agent.item_flags.push(StoredItem::from_item(item));
    }
    while agent.item_turns.len() < agent.items.len() {
        agent.item_turns.push(turn_id);
    }
    for (index, item) in agent.items.iter().enumerate() {
        let hidden = agent.item_flags[index].hidden;
        let ends_question = agent.item_flags[index].ends_question;
        let waiting_approval = agent.item_flags[index].waiting_approval;
        let steer_id = agent.item_flags[index].steer_id.clone();
        agent.item_flags[index].item = item.clone();
        agent.item_flags[index].hidden = hidden;
        agent.item_flags[index].ends_question = ends_question;
        agent.item_flags[index].waiting_approval = waiting_approval;
        agent.item_flags[index].steer_id = steer_id;
        if agent.item_turns[index] == 0 && !matches!(item, Item::System { .. }) {
            agent.item_turns[index] = turn_id;
        }
    }
}

fn emit_fn(emit: &AgentEmit) -> Arc<dyn Fn(AgentEventDto) + Send + Sync> {
    let emit = emit.clone();
    Arc::new(move |event| {
        let _ = emit(event);
    })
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
    use crate::dto::agent::{ApprovalStatusDto, PlanProgressDto};
    use std::sync::OnceLock;
    use wiremock::matchers::{body_partial_json, body_string_contains, method, path};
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

    async fn wait_turn_finished(events: &Arc<std::sync::Mutex<Vec<AgentEventDto>>>, turn_id: u32) {
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            loop {
                if events.lock().unwrap().iter().any(|event| {
                    matches!(event, AgentEventDto::TurnFinished { turn_id: id, .. } if *id == turn_id)
                }) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("等待轮次结束超时");
    }

    fn turn_error(events: &[AgentEventDto], turn_id: u32) -> Option<String> {
        events.iter().find_map(|event| match event {
            AgentEventDto::Error {
                turn_id: id,
                message,
                ..
            } if *id == turn_id => Some(message.clone()),
            _ => None,
        })
    }

    impl AgentHub {
        async fn start_and_wait(
            self: &Arc<Self>,
            http: &Client,
            request: AgentStartRequestDto,
            api_key: Option<&str>,
            workspaces: &WorkspaceService,
            emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        ) -> AppResult<()> {
            let session_id = request.session_id.trim().to_string();
            let events = Arc::new(std::sync::Mutex::new(Vec::new()));
            let collected = events.clone();
            self.subscribe(
                &session_id,
                Arc::new(move |event| {
                    collected.lock().unwrap().push(event.clone());
                    emit(event);
                    true
                }),
            )
            .await?;
            let accepted = self.start(http, request, api_key, workspaces).await?;
            wait_turn_finished(&events, accepted.turn_id).await;
            if let Some(message) = turn_error(&events.lock().unwrap(), accepted.turn_id) {
                return Err(AppError::Config(message));
            }
            Ok(())
        }

        async fn execute_plan_and_wait(
            self: &Arc<Self>,
            http: &Client,
            request: AgentExecutePlanRequestDto,
            api_key: Option<&str>,
            workspaces: &WorkspaceService,
            emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        ) -> AppResult<()> {
            let session_id = request.session_id.trim().to_string();
            let events = Arc::new(std::sync::Mutex::new(Vec::new()));
            let collected = events.clone();
            self.subscribe(
                &session_id,
                Arc::new(move |event| {
                    collected.lock().unwrap().push(event.clone());
                    emit(event);
                    true
                }),
            )
            .await?;
            let accepted = self
                .execute_plan(http, request, api_key, workspaces)
                .await?;
            wait_turn_finished(&events, accepted.turn_id).await;
            if let Some(message) = turn_error(&events.lock().unwrap(), accepted.turn_id) {
                return Err(AppError::Config(message));
            }
            Ok(())
        }

        async fn steer_and_wait(
            self: &Arc<Self>,
            http: &Client,
            request: AgentSteerRequestDto,
            api_key: Option<&str>,
            workspaces: &WorkspaceService,
            emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        ) -> AppResult<AgentSteerOutcome> {
            let session_id = request.session_id.trim().to_string();
            let events = Arc::new(std::sync::Mutex::new(Vec::new()));
            let collected = events.clone();
            let previous = self
                .subscriptions
                .lock()
                .await
                .get(&session_id)
                .map(|subscription| subscription.emit.lock().expect("订阅锁 poisoned").clone());
            self.subscribe(
                &session_id,
                Arc::new(move |event| {
                    collected.lock().unwrap().push(event.clone());
                    emit(event.clone());
                    previous.as_ref().map(|prev| prev(event)).unwrap_or(true)
                }),
            )
            .await?;
            let result = self.steer(http, request, api_key, workspaces).await?;
            if result.outcome == AgentSteerOutcome::Started {
                wait_turn_finished(&events, result.turn_id).await;
                if let Some(message) = turn_error(&events.lock().unwrap(), result.turn_id) {
                    return Err(AppError::Config(message));
                }
            }
            Ok(result.outcome)
        }
    }

    #[tokio::test]
    async fn rejects_blank_fields_before_secret_lookup() {
        let hub = Arc::new(AgentHub::new());
        let err = hub
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: " ".into(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&first.path).unwrap());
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
        let hub = Arc::new(AgentHub::new());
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
        let hub = Arc::new(AgentHub::new());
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(b"# discarded".to_vec());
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();
        let err = hub
            .execute_plan_and_wait(
                &Client::new(),
                AgentExecutePlanRequestDto {
                    session_id: "s-setup-plan".into(),
                    plan_id: plan_id.clone(),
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
        let hub = Arc::new(AgentHub::new());
        hub.start_with_mode_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-plan-run".into(),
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
        assert!(messages.iter().all(|message| {
            message["content"]
                .as_str()
                .map(|text| !text.contains("<mode-context>"))
                .unwrap_or(true)
        }));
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

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_with_mode_and_wait(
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

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_with_mode_and_wait(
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
        assert!(messages.iter().all(|message| {
            message["content"]
                .as_str()
                .map(|text| !text.contains("<mode-context>"))
                .unwrap_or(true)
        }));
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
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
            .execute_plan_and_wait(
                &Client::new(),
                AgentExecutePlanRequestDto {
                    session_id: "s-missing-plan-body".into(),
                    plan_id,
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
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
            hub.start_with_mode_and_wait(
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

        let hub = Arc::new(AgentHub::new());
        let mut plan_request = start_request("s-changed-files", 1, "先读文件", &server.uri());
        plan_request.workspace_id = workspace_id.clone();
        hub.start_with_mode_and_wait(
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();
        std::fs::write(workspace_root.join("note.txt"), "new\n").unwrap();

        let mut question = start_request("s-changed-files", 2, "只是讨论一下", &server.uri());
        question.workspace_id = workspace_id.clone();
        hub.start_with_mode_and_wait(
            &Client::new(),
            question,
            RunMode::Execute,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-changed-files".into(),
                plan_id,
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-failed-plan".into(),
                plan_id: plan_id.clone(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();

        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-ignore-external".into(),
                plan_id: plan_id.clone(),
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

        let hub = Arc::new(AgentHub::new());
        for (turn, input, mode) in [
            (1, "先问", RunMode::Ask),
            (2, "再执行", RunMode::Execute),
            (3, "继续", RunMode::Execute),
        ] {
            hub.start_with_mode_and_wait(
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
        assert_eq!(contexts(&second, "<mode-context>").len(), 0);
        assert_eq!(contexts(&third, "<mode-context>").len(), 0);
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

        let hub = Arc::new(AgentHub::new());
        for (turn, input) in [(1, "执行"), (2, "执行计划")] {
            hub.start_with_mode_and_wait(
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

        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan_ctx.path).unwrap());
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
        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-execute-plan".into(),
                plan_id: plan_id.clone(),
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

        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan_ctx.path).unwrap());
        }
        let plan_id = plan_ctx.record.lock().await.id.clone();

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_with_mode_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-update-plan".into(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan_ctx.path).unwrap());
        }
        let plan_id = plan_ctx.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.start_with_mode_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-execute-message".into(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan_ctx.path).unwrap());
        }
        let plan_id = plan_ctx.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.start_with_mode_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-partial".into(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();

        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: "s-execute-idle".into(),
                plan_id: plan_id.clone(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();

        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: session_id.into(),
                plan_id: plan_id.clone(),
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
        let hub = Arc::new(AgentHub::new());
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();

        hub.start_with_mode_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-ordinary-write".into(),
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

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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
        let hub = Arc::new(AgentHub::new());
        {
            let mut sessions = hub.sessions.lock().await;
            let agent = ensure_main_slot(&mut sessions, "s1");
            agent.cancel = Some(CancellationToken::new());
            agent.active_turn = Some(1);
            agent.last_turn = 1;
        }

        let err = hub
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: s1_id(),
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
        let hub = Arc::new(AgentHub::new());
        assert!(!hub.is_busy().await);
    }

    #[tokio::test]
    async fn rejects_start_while_pulling() {
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        workspaces.list().await.unwrap();
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        workspaces.db().begin_swap();

        let hub = Arc::new(AgentHub::new());
        let err = hub
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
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
        let hub = Arc::new(AgentHub::new());
        hub.cancel("missing", 1).await.unwrap();
        hub.cancel_all().await;
    }

    #[tokio::test]
    async fn failed_start_releases_running_slot() {
        let hub = Arc::new(AgentHub::new());
        let err = hub
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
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

        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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
        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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

        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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

        let hub = Arc::new(AgentHub::new());
        let first = hub
            .start_with_mode_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "s-plan-failed".into(),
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

        hub.start_with_mode_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s-plan-failed".into(),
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

        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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

        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let err = hub
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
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

        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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

        let hub = Arc::new(AgentHub::new());
        let err = hub
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "s1".into(),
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

        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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
                .start_and_wait(
                    &Client::new(),
                    AgentStartRequestDto {
                        mode: RunMode::Execute,
                        session_id: "s1".into(),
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

        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { turn_id: 1, .. }))
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("应先登记本轮");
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

        let hub = Arc::new(AgentHub::new());
        // 轮次由后端分配；尚未开始的取消会被忽略，前端在命令返回后再取消新轮次
        hub.cancel("s1", 1).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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
                |event| matches!(event, AgentEventDto::TurnFinished { cancelled, .. } if !*cancelled)
            ));
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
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

        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "s1".into(),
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
        async fn start_with_mode_and_wait(
            self: &Arc<Self>,
            http: &Client,
            mut request: AgentStartRequestDto,
            mode: RunMode,
            api_key: Option<&str>,
            workspaces: &WorkspaceService,
            emit: Arc<dyn Fn(AgentEventDto) + Send + Sync>,
        ) -> AppResult<()> {
            request.mode = mode;
            self.start_and_wait(http, request, api_key, workspaces, emit)
                .await
        }
    }

    fn start_request(session: &str, _turn: u32, input: &str, base: &str) -> AgentStartRequestDto {
        AgentStartRequestDto {
            mode: RunMode::Execute,
            session_id: session.into(),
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
        test_workspace().user_dir.join("workspaces").join("chat")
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

        let hub = Arc::new(AgentHub::new());
        let mut first = start_request("workspace-change", 1, "当前在哪个目录", &server.uri());
        first.workspace_id = project.id.clone();
        hub.start_and_wait(
            &Client::new(),
            first,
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
        let mut second = start_request("workspace-change", 2, "当前在哪个目录", &server.uri());
        second.workspace_id = project.id.clone();
        hub.start_and_wait(
            &Client::new(),
            second,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let mut third = start_request("workspace-change", 3, "还在哪个目录", &server.uri());
        third.workspace_id = project.id.clone();
        hub.start_and_wait(
            &Client::new(),
            third,
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 3);
        let first_messages = request_messages(&requests[0]);
        let second_messages = request_messages(&requests[1]);
        let third_messages = request_messages(&requests[2]);
        assert_eq!(
            &second_messages[..first_messages.len()],
            first_messages.as_slice()
        );
        assert_eq!(
            &third_messages[..second_messages.len()],
            second_messages.as_slice()
        );

        let contexts: Vec<usize> = second_messages
            .iter()
            .enumerate()
            .filter(|(_, message)| {
                message["content"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("<workspace-context>"))
            })
            .map(|(index, _)| index)
            .collect();
        assert_eq!(contexts.len(), 2);
        let context_index = *contexts.last().unwrap();
        let context = second_messages[context_index]["content"].as_str().unwrap();
        assert!(context.contains("moved-project"));
        let user_index = second_messages
            .iter()
            .rposition(|message| message["role"] == "user")
            .unwrap();
        assert!(context_index < user_index);
        assert_eq!(second_messages[user_index - 1]["role"], "system");
        assert!(second_messages[user_index - 1]["content"]
            .as_str()
            .unwrap()
            .starts_with("<current-mode>"));
        assert_eq!(second_messages[user_index]["role"], "user");
        assert_eq!(second_messages[user_index]["content"], "当前在哪个目录");
        assert_eq!(user_index + 1, second_messages.len());
        assert!(second_messages[contexts[0]]["content"]
            .as_str()
            .unwrap()
            .contains("zero-one"));

        let system = second_messages[0]["content"].as_str().unwrap();
        assert!(!system.contains("moved-project"));
        assert!(!system.contains("zero-one"));

        let third_contexts = third_messages
            .iter()
            .filter(|message| {
                message["content"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("<workspace-context>"))
            })
            .count();
        assert_eq!(third_contexts, 2);
        let _ = default_id;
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

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_and_wait(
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
        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.start_and_wait(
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
                .start_and_wait(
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
            .steer_and_wait(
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
        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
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
            .steer_and_wait(
                &Client::new(),
                AgentSteerRequestDto {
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
        hub.start_and_wait(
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
                .steer_and_wait(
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
                .start_and_wait(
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
        hub.steer_and_wait(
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

        hub.start_and_wait(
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
                .start_and_wait(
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
            .steer_and_wait(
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
        assert_eq!(outcome, AgentSteerOutcome::Discarded);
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
                .start_and_wait(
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
                .start_and_wait(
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
            .steer_and_wait(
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
        assert_eq!(outcome, AgentSteerOutcome::Discarded);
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

        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
            &Client::new(),
            start_request("stale-steer", 1, "第一问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.start_and_wait(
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
            .steer_and_wait(
                &Client::new(),
                steer_request("stale-steer", "st-stale", 1, "不要带入", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Discarded);
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-stale".to_string())
        )));

        hub.start_and_wait(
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
        hub.start_and_wait(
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
                .start_and_wait(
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
            hub.steer_and_wait(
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
        assert_eq!(outcome, AgentSteerOutcome::Discarded);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-wait".to_string())
        )));
        second.await.unwrap().unwrap();
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn idle_steer_starts_a_new_turn() {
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
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        let outcome = hub
            .steer_and_wait(
                &Client::new(),
                steer_request("before-start", "st-early", 0, "先补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Started);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::TurnStarted {
                steer_id: Some(id),
                ..
            } if id == "st-early"
        )));
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 1);
        assert!(request_body(&requests[0]).contains("先补充"));
    }

    #[tokio::test]
    async fn late_steer_after_failed_start_before_register_is_discarded() {
        let hub = Arc::new(AgentHub::new());
        let mut request = start_request("fail-before", 1, "问", "http://127.0.0.1:1");
        request.workspace_id = "missing".into();
        hub.start_and_wait(
            &Client::new(),
            request,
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
        let outcome = hub
            .steer_and_wait(
                &Client::new(),
                steer_request("fail-before", "st-late", 1, "迟到补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Started);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn late_steer_after_failed_start_after_register_is_discarded() {
        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: "fail-after".into(),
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
            .steer_and_wait(
                &Client::new(),
                steer_request("fail-after", "st-late", 1, "迟到补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Started);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        let sessions = hub.sessions.lock().await;
        assert_eq!(main_slot(&sessions, "fail-after").unwrap().last_turn, 2);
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

        let hub = Arc::new(AgentHub::new());
        hub.start_and_wait(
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
            .steer_and_wait(
                &Client::new(),
                steer_request("fail-loop", "st-late", 1, "迟到补充", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
                Arc::new(move |event| events_clone.lock().unwrap().push(event)),
            )
            .await
            .unwrap();
        assert_eq!(outcome, AgentSteerOutcome::Discarded);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert!(events.lock().unwrap().iter().any(|event| matches!(
            event,
            AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.contains(&"st-late".to_string())
        )));
        let sessions = hub.sessions.lock().await;
        assert_eq!(main_slot(&sessions, "fail-loop").unwrap().last_turn, 1);
        assert_eq!(
            main_slot(&sessions, "fail-loop").unwrap().last_failed_turn,
            1
        );
    }

    #[tokio::test]
    async fn unavailable_or_unknown_workspace_rejects_start() {
        let hub = Arc::new(AgentHub::new());
        let mut request = start_request("ws", 1, "先问一句", "http://127.0.0.1:1");
        request.workspace_id = "missing".into();
        let err = hub
            .start_and_wait(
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

        hub.start_and_wait(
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
    async fn failed_prepare_releases_running_slot_without_starting() {
        let hub = Arc::new(AgentHub::new());
        hub.subscribe("fail-order", Arc::new(|_| true))
            .await
            .unwrap();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: "fail-order".into(),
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
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("暂不支持供应商"));
        let sessions = hub.sessions.lock().await;
        let agent = main_slot(&sessions, "fail-order").unwrap();
        assert!(agent.cancel.is_none());
        assert!(!agent.starting);
        assert_eq!(agent.last_turn, 1);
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
                .start_and_wait(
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
                .steer_and_wait(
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
                .start_and_wait(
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
        hub.start_and_wait(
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
                .start_and_wait(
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
                .steer_and_wait(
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

    #[tokio::test]
    async fn rejects_start_before_subscribe() {
        let hub = Arc::new(AgentHub::new());
        let err = hub
            .start(
                &Client::new(),
                start_request("no-sub", 1, "问", "http://127.0.0.1:1"),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("请先订阅会话事件"));
    }

    #[tokio::test]
    async fn resubscribe_replaces_previous_listener() {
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
        let first = Arc::new(std::sync::Mutex::new(Vec::new()));
        let second = Arc::new(std::sync::Mutex::new(Vec::new()));
        let first_clone = first.clone();
        hub.subscribe(
            "resub",
            Arc::new(move |event| {
                first_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        let second_clone = second.clone();
        hub.subscribe(
            "resub",
            Arc::new(move |event| {
                second_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                start_request("resub", 1, "问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        wait_turn_finished(&second, accepted.turn_id).await;
        assert!(first.lock().unwrap().is_empty());
        assert!(second
            .lock()
            .unwrap()
            .iter()
            .any(|event| matches!(event, AgentEventDto::TurnFinished { .. })));
    }

    #[tokio::test]
    async fn resubscribe_during_turn_moves_later_events_to_new_listener() {
        default_workspace_file("resub-live.txt", "内容\n");
        let server = MockServer::start().await;
        mount_once(
            &server,
            tool_calls_sse(&[("read-live", "read_file", r#"{"path":"resub-live.txt"}"#)]),
            400,
        )
        .await;
        mount_once(&server, sse_hello(), 200).await;

        let hub = Arc::new(AgentHub::new());
        let first = Arc::new(std::sync::Mutex::new(Vec::new()));
        let second = Arc::new(std::sync::Mutex::new(Vec::new()));
        let first_clone = first.clone();
        hub.subscribe(
            "resub-live",
            Arc::new(move |event| {
                first_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                start_request("resub-live", 1, "问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if first
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { .. }))
                {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("等待本轮开始超时");

        let first_count = first.lock().unwrap().len();
        let second_clone = second.clone();
        hub.subscribe(
            "resub-live",
            Arc::new(move |event| {
                second_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        wait_turn_finished(&second, accepted.turn_id).await;

        assert_eq!(first.lock().unwrap().len(), first_count);
        let got = second.lock().unwrap();
        let tool_started = got.iter().position(|event| {
            matches!(event, AgentEventDto::ToolStarted { call_id, .. } if call_id == "read-live")
        });
        let tool_finished = got.iter().position(|event| {
            matches!(event, AgentEventDto::ToolFinished { call_id, .. } if call_id == "read-live")
        });
        let text = got.iter().position(
            |event| matches!(event, AgentEventDto::TextDelta { text, .. } if text == "你好"),
        );
        let finished = got.iter().position(|event| {
            matches!(event, AgentEventDto::TurnFinished { turn_id, .. } if *turn_id == accepted.turn_id)
        });
        let tool_started = tool_started.expect("新接收端应收到工具开始");
        let tool_finished = tool_finished.expect("新接收端应收到工具结束");
        let text = text.expect("新接收端应收到后续文本");
        let finished = finished.expect("新接收端应收到本轮结束");
        assert!(tool_started < tool_finished && tool_finished < text && text < finished);
    }

    #[tokio::test]
    async fn history_seq_covers_persisted_events_and_resubscribe_replays_the_rest() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let first = Arc::new(std::sync::Mutex::new(Vec::new()));
        let first_clone = first.clone();
        let subscribed = hub
            .subscribe(
                &session.id,
                Arc::new(move |event| {
                    first_clone.lock().unwrap().push(event);
                    true
                }),
            )
            .await
            .unwrap();
        assert_eq!(subscribed, 0);
        let accepted = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: session.id.clone(),
                    input: "在吗".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: workspace_id.clone(),
                },
                Some("sk-test"),
                &workspaces,
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if first
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { .. }))
                {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("等待本轮开始超时");
        let page = hub.list_items(&session.id, None).await.unwrap();
        let live_seq = first
            .lock()
            .unwrap()
            .iter()
            .map(AgentEventDto::seq)
            .max()
            .unwrap_or(0);
        assert!(live_seq > page.history_seq);

        let replayed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let replayed_clone = replayed.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                replayed_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        assert!(replayed
            .lock()
            .unwrap()
            .iter()
            .any(|event| event.seq() > page.history_seq));
        wait_turn_finished(&replayed, accepted.turn_id).await;
        let finished = hub.list_items(&session.id, None).await.unwrap();
        assert!(finished.history_seq > page.history_seq);
        assert!(finished.history_seq >= live_seq);
    }

    #[tokio::test]
    async fn list_items_waits_until_history_seq_matches_written_items() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let reached = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *hub.persist_hold.lock().await = Some(PersistHold {
            reached: reached.clone(),
            release: release.clone(),
        });
        let start_hub = hub.clone();
        let start_session = session.id.clone();
        let start_workspace = workspace_id.clone();
        let start_uri = server.uri();
        let start = tokio::spawn(async move {
            start_hub
                .start(
                    &Client::new(),
                    AgentStartRequestDto {
                        mode: RunMode::Execute,
                        session_id: start_session,
                        input: "在吗".into(),
                        model_params: AgentModelParamsDto {
                            provider_id: "deepseek".into(),
                            model: "deepseek-flash".into(),
                            base_url: Some(start_uri),
                            reasoning_enabled: false,
                            reasoning_effort: None,
                            max_output_tokens: None,
                        },
                        workspace_id: start_workspace,
                    },
                    Some("sk-test"),
                    &workspaces,
                )
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(3), reached.notified())
            .await
            .expect("落库应停在水位推进之前");
        let list_hub = hub.clone();
        let list_session = session.id.clone();
        let listing = tokio::spawn(async move { list_hub.list_items(&list_session, None).await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!listing.is_finished());
        release.notify_one();
        let page = listing.await.unwrap().unwrap();
        assert!(page
            .items
            .iter()
            .any(|item| item.kind == "user" && item.text.as_deref() == Some("在吗")));
        assert_eq!(page.active_turn, Some(1));
        start.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn list_items_active_turn_matches_persisted_history() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: session.id.clone(),
                    input: "在吗".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: workspace_id.clone(),
                },
                Some("sk-test"),
                &workspaces,
            )
            .await
            .unwrap();
        wait_for_event(
            &events,
            |event| matches!(event, AgentEventDto::TurnStarted { .. }),
            "等待本轮开始超时",
        )
        .await;
        let running = hub.list_items(&session.id, None).await.unwrap();
        assert_eq!(running.active_turn, Some(accepted.turn_id));
        assert!(running
            .items
            .iter()
            .any(|item| item.kind == "user" && item.text.as_deref() == Some("在吗")));
        wait_turn_finished(&events, accepted.turn_id).await;
        let finished = hub.list_items(&session.id, None).await.unwrap();
        assert_eq!(finished.active_turn, None);
        assert!(finished
            .items
            .iter()
            .any(|item| item.kind == "assistantText" && item.text.as_deref() == Some("你好")));
    }

    #[tokio::test]
    async fn queued_steers_stay_on_history_page_after_persist_covers_them() {
        let server = MockServer::start().await;
        let command = if cfg!(windows) {
            "Write-Output approved"
        } else {
            "printf approved"
        };
        let args = serde_json::json!({ "command": command, "timeout_seconds": 30 }).to_string();
        mount_once(&server, tool_calls_sse(&[("c1", "run_shell", &args)]), 0).await;
        mount_once(&server, sse_hello(), 0).await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "看一下路径".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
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
        for (id, text) in [("st1", "先停一下"), ("st2", "再补一句")] {
            let outcome = hub
                .steer(
                    &Client::new(),
                    AgentSteerRequestDto {
                        workspace_id: workspace_id.clone(),
                        session_id: session.id.clone(),
                        ..steer_request(&session.id, id, 1, text, &server.uri())
                    },
                    Some("sk-test"),
                    &workspaces,
                )
                .await
                .unwrap();
            assert_eq!(outcome.outcome, AgentSteerOutcome::Queued);
        }
        let queued_seq = events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                AgentEventDto::SteerQueued { seq, .. } => Some(*seq),
                _ => None,
            })
            .max()
            .expect("应发出排队事件");
        let reached = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *hub.persist_hold.lock().await = Some(PersistHold {
            reached: reached.clone(),
            release: release.clone(),
        });
        hub.approve(&session.id, &call_id, ApprovalDecision::Allow)
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(8), reached.notified())
            .await
            .expect("工具结束后应落库");
        let list_hub = hub.clone();
        let list_session = session.id.clone();
        let listing = tokio::spawn(async move { list_hub.list_items(&list_session, None).await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!listing.is_finished());
        release.notify_one();
        let page = listing.await.unwrap().unwrap();
        assert!(page.history_seq >= queued_seq);
        assert_eq!(
            page.queued_steers
                .iter()
                .map(|steer| (steer.steer_id.as_str(), steer.text.as_str()))
                .collect::<Vec<_>>(),
            vec![("st1", "先停一下"), ("st2", "再补一句")]
        );
        assert!(page
            .queued_steers
            .iter()
            .all(|steer| steer.waiting_approval));
        let older = hub
            .list_items(&session.id, page.items.first().map(|item| item.seq))
            .await
            .unwrap();
        assert!(older.queued_steers.is_empty());
        wait_turn_finished(&events, 1).await;
        let finished = hub.list_items(&session.id, None).await.unwrap();
        assert!(finished.queued_steers.is_empty());
        assert_eq!(
            finished
                .items
                .iter()
                .filter(|item| item.steer_id.as_deref() == Some("st1"))
                .count(),
            1
        );
        assert_eq!(
            finished
                .items
                .iter()
                .filter(|item| item.steer_id.as_deref() == Some("st2"))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn reset_after_pull_clears_queued_steers_on_history_page() {
        let server = MockServer::start().await;
        let command = if cfg!(windows) {
            "Start-Sleep -Seconds 2; Write-Output approved"
        } else {
            "sleep 2; printf approved"
        };
        let args = serde_json::json!({ "command": command, "timeout_seconds": 30 }).to_string();
        mount_once(&server, tool_calls_sse(&[("c1", "run_shell", &args)]), 0).await;
        mount_once(&server, sse_hello(), 0).await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "看一下路径".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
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
        hub.steer(
            &Client::new(),
            AgentSteerRequestDto {
                workspace_id: workspace_id.clone(),
                session_id: session.id.clone(),
                ..steer_request(&session.id, "st-reset", 1, "换库前插话", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        let reached = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        *hub.persist_hold.lock().await = Some(PersistHold {
            reached: reached.clone(),
            release: release.clone(),
        });
        hub.approve(&session.id, &call_id, ApprovalDecision::Allow)
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(8), reached.notified())
            .await
            .expect("工具结束后应落库");
        let list_hub = hub.clone();
        let list_session = session.id.clone();
        let listing = tokio::spawn(async move { list_hub.list_items(&list_session, None).await });
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(!listing.is_finished());
        release.notify_one();
        let page = listing.await.unwrap().unwrap();
        assert_eq!(
            page.queued_steers
                .iter()
                .map(|steer| steer.steer_id.as_str())
                .collect::<Vec<_>>(),
            vec!["st-reset"]
        );
        hub.reset_after_pull().await;
        let cleared = hub.list_items(&session.id, None).await.unwrap();
        assert!(cleared.queued_steers.is_empty());
    }

    #[tokio::test]
    async fn limit_reached_marker_survives_reload() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        hub.set_max_turns(1);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "一直查", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        let page = hub.list_items(&session.id, None).await.unwrap();
        assert_eq!(
            page.items
                .iter()
                .filter(|item| item.limit_reached == Some(true))
                .count(),
            1
        );
        let reloaded = AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(workspaces.plans_dir().to_path_buf()),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        );
        let again = reloaded.list_items(&session.id, None).await.unwrap();
        assert_eq!(
            again
                .items
                .iter()
                .filter(|item| item.limit_reached == Some(true))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn approval_allow_emits_resolved_and_resubscribe_replays_both() {
        let server = MockServer::start().await;
        let command = if cfg!(windows) {
            "Start-Sleep -Seconds 2; Write-Output approved"
        } else {
            "sleep 2; printf approved"
        };
        let args = serde_json::json!({ "command": command, "timeout_seconds": 30 }).to_string();
        mount_once(&server, tool_calls_sse(&[("c1", "run_shell", &args)]), 0).await;
        mount_once(&server, sse_hello(), 0).await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "跑一下".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_for_event(
            &events,
            |event| matches!(event, AgentEventDto::ApprovalRequired { call_id, .. } if call_id == "c1"),
            "应进入审批等待",
        )
        .await;
        hub.approve(&session.id, "c1", ApprovalDecision::Allow)
            .await
            .unwrap();
        wait_for_event(
            &events,
            |event| {
                matches!(
                    event,
                    AgentEventDto::ApprovalResolved {
                        call_id,
                        status: ApprovalStatusDto::Allowed,
                        ..
                    } if call_id == "c1"
                )
            },
            "批准后应发出已处理事件",
        )
        .await;
        let replayed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let replayed_clone = replayed.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                replayed_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        {
            let replayed = replayed.lock().unwrap();
            let required = replayed.iter().position(|event| {
                matches!(event, AgentEventDto::ApprovalRequired { call_id, .. } if call_id == "c1")
            });
            let resolved = replayed.iter().position(|event| {
                matches!(
                    event,
                    AgentEventDto::ApprovalResolved {
                        call_id,
                        status: ApprovalStatusDto::Allowed,
                        ..
                    } if call_id == "c1"
                )
            });
            let required = required.expect("重订应补发需要审批");
            let resolved = resolved.expect("重订应补发已处理");
            assert!(required < resolved);
        }
        hub.cancel(&session.id, 1).await.ok();
    }

    #[tokio::test]
    async fn approval_deny_and_cancel_emit_resolved() {
        let server = MockServer::start().await;
        let command = if cfg!(windows) {
            "Write-Output approved"
        } else {
            "printf approved"
        };
        let args = serde_json::json!({ "command": command, "timeout_seconds": 30 }).to_string();
        mount_once(&server, tool_calls_sse(&[("c1", "run_shell", &args)]), 0).await;
        mount_once(&server, sse_hello(), 0).await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "跑一下".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_for_event(
            &events,
            |event| matches!(event, AgentEventDto::ApprovalRequired { call_id, .. } if call_id == "c1"),
            "应进入审批等待",
        )
        .await;
        hub.approve(&session.id, "c1", ApprovalDecision::Deny)
            .await
            .unwrap();
        wait_for_event(
            &events,
            |event| {
                matches!(
                    event,
                    AgentEventDto::ApprovalResolved {
                        call_id,
                        status: ApprovalStatusDto::Denied,
                        ..
                    } if call_id == "c1"
                )
            },
            "拒绝后应发出已处理事件",
        )
        .await;
        wait_turn_finished(&events, 1).await;

        let cancel_server = MockServer::start().await;
        mount_once(
            &cancel_server,
            tool_calls_sse(&[("c2", "run_shell", &args)]),
            0,
        )
        .await;
        let cancel_events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let cancel_collected = cancel_events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                cancel_collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "再跑一下".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(cancel_server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_for_event(
            &cancel_events,
            |event| matches!(event, AgentEventDto::ApprovalRequired { call_id, .. } if call_id == "c2"),
            "取消前应进入审批等待",
        )
        .await;
        hub.cancel(&session.id, 2).await.unwrap();
        wait_for_event(
            &cancel_events,
            |event| {
                matches!(
                    event,
                    AgentEventDto::ApprovalResolved {
                        call_id,
                        status: ApprovalStatusDto::Cancelled,
                        ..
                    } if call_id == "c2"
                )
            },
            "取消后应发出已处理事件",
        )
        .await;
    }

    #[tokio::test]
    async fn reset_after_pull_drops_pending_events_and_keeps_seq() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "拉取前".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_turn_finished(&events, 1).await;
        let last_seq = events
            .lock()
            .unwrap()
            .iter()
            .map(AgentEventDto::seq)
            .max()
            .unwrap_or(0);
        assert!(last_seq > 0);
        hub.reset_after_pull().await;
        let replayed = Arc::new(std::sync::Mutex::new(Vec::new()));
        let replayed_clone = replayed.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                replayed_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        assert!(replayed.lock().unwrap().is_empty());
        let again = hub.get_session(&workspace_id).await.unwrap();
        let next = Arc::new(std::sync::Mutex::new(Vec::new()));
        let next_clone = next.clone();
        hub.subscribe(
            &again.id,
            Arc::new(move |event| {
                next_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: again.id.clone(),
                input: "拉取后".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_turn_finished(&next, 2).await;
        let next_seq = next
            .lock()
            .unwrap()
            .iter()
            .map(AgentEventDto::seq)
            .min()
            .unwrap_or(0);
        assert!(next_seq > last_seq);
    }

    #[tokio::test]
    async fn send_failure_after_resubscribe_cancels_the_turn() {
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
        let first = Arc::new(std::sync::Mutex::new(Vec::new()));
        let first_clone = first.clone();
        hub.subscribe(
            "resub-fail",
            Arc::new(move |event| {
                first_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            start_request("resub-fail", 1, "问", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
        )
        .await
        .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                if first
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { .. }))
                {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("等待本轮开始超时");

        hub.subscribe("resub-fail", Arc::new(|_| false))
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let sessions = hub.sessions.lock().await;
                if main_slot(&sessions, "resub-fail")
                    .is_some_and(|agent| agent.active_turn.is_none())
                {
                    break;
                }
                drop(sessions);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("重订后发送失败应结束本轮");
    }

    #[tokio::test]
    async fn send_failure_cancels_the_turn() {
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
        hub.subscribe("send-fail", Arc::new(|_| false))
            .await
            .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                start_request("send-fail", 1, "问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let sessions = hub.sessions.lock().await;
                if main_slot(&sessions, "send-fail")
                    .is_some_and(|agent| agent.active_turn.is_none())
                {
                    break;
                }
                drop(sessions);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("发送失败后本轮应结束");
        assert_eq!(accepted.turn_id, 1);
    }

    #[tokio::test]
    async fn stale_finish_does_not_clear_next_turn_cancel() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(sse_hello()),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_delay(std::time::Duration::from_millis(800))
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;

        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let fail_send = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let events_clone = events.clone();
        let fail_clone = fail_send.clone();
        hub.subscribe(
            "stale-finish",
            Arc::new(move |event| {
                events_clone.lock().unwrap().push(event);
                !fail_clone.load(std::sync::atomic::Ordering::SeqCst)
            }),
        )
        .await
        .unwrap();

        let first = hub
            .start(
                &Client::new(),
                start_request("stale-finish", 1, "问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        wait_turn_finished(&events, first.turn_id).await;

        let second = hub
            .start(
                &Client::new(),
                start_request("stale-finish", 2, "再问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let sessions = hub.sessions.lock().await;
                if main_slot(&sessions, "stale-finish")
                    .is_some_and(|agent| agent.active_turn == Some(second.turn_id))
                {
                    break;
                }
                drop(sessions);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("第二轮应已登记");

        let (steer, interaction, outside) = {
            let sessions = hub.sessions.lock().await;
            let agent = main_slot(&sessions, "stale-finish").expect("会话应存在");
            (
                agent.steer.clone(),
                agent.interaction.clone(),
                agent
                    .outside
                    .clone()
                    .unwrap_or_else(|| Arc::new(OutsideAccess::new())),
            )
        };
        let emit = hub.session_emit("stale-finish").await.unwrap();
        let sink = EventSink::main("stale-finish", emit_fn(&emit)).with_turn(first.turn_id);
        hub.finish_turn(FinishTurn {
            session_id: "stale-finish",
            turn_id: first.turn_id,
            steer: &steer,
            events: &sink,
            interaction: &interaction,
            outside: &outside,
            plan_update: None,
            result: Ok(runner::RunOutcome {
                items: Vec::new(),
                flags: Vec::new(),
                turns: Vec::new(),
                cancelled: false,
                hit_max_turns: false,
            }),
        })
        .await;

        {
            let subscriptions = hub.subscriptions.lock().await;
            let slot = subscriptions
                .get("stale-finish")
                .expect("订阅应存在")
                .active_cancel
                .lock()
                .expect("取消锁 poisoned");
            assert_eq!(
                slot.as_ref().map(|(turn_id, _)| *turn_id),
                Some(second.turn_id)
            );
        }

        fail_send.store(true, std::sync::atomic::Ordering::SeqCst);
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let sessions = hub.sessions.lock().await;
                if main_slot(&sessions, "stale-finish").is_some_and(|agent| {
                    agent.active_turn.is_none() && agent.last_cancelled_turn == second.turn_id
                }) {
                    break;
                }
                drop(sessions);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("旧轮收尾后，第二轮发送失败仍应能取消");
    }

    #[tokio::test]
    async fn turn_events_keep_start_content_and_finish_order() {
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
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.subscribe(
            "order",
            Arc::new(move |event| {
                events_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        let first = hub
            .start(
                &Client::new(),
                start_request("order", 1, "第一问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        wait_turn_finished(&events, first.turn_id).await;
        let second = hub
            .start(
                &Client::new(),
                start_request("order", 2, "第二问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        wait_turn_finished(&events, second.turn_id).await;
        let got = events.lock().unwrap();
        let started: Vec<_> = got
            .iter()
            .filter_map(|event| match event {
                AgentEventDto::TurnStarted { turn_id, .. } => Some(*turn_id),
                _ => None,
            })
            .collect();
        assert_eq!(started, vec![1, 2]);
        let first_finish = got
            .iter()
            .position(|event| matches!(event, AgentEventDto::TurnFinished { turn_id: 1, .. }))
            .unwrap();
        let second_start = got
            .iter()
            .position(|event| matches!(event, AgentEventDto::TurnStarted { turn_id: 2, .. }))
            .unwrap();
        assert!(first_finish < second_start);
        let text = got
            .iter()
            .position(|event| matches!(event, AgentEventDto::TextDelta { turn_id: 1, .. }))
            .unwrap();
        let first_start = got
            .iter()
            .position(|event| matches!(event, AgentEventDto::TurnStarted { turn_id: 1, .. }))
            .unwrap();
        assert!(first_start < text && text < first_finish);
    }

    #[tokio::test]
    async fn steer_queued_arrives_before_injected() {
        let server = MockServer::start().await;
        mount_once(
            &server,
            "data: {\"choices\":[{\"delta\":{\"content\":\"先答\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n".into(),
            400,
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
                .start_and_wait(
                    &Client::new(),
                    start_request("steer-order", 1, "问", &uri),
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
        hub.steer_and_wait(
            &Client::new(),
            steer_request("steer-order", "st-order", 1, "补充", &server.uri()),
            Some("sk-test"),
            test_workspaces(),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        start.await.unwrap().unwrap();
        let got = events.lock().unwrap();
        let queued = got
            .iter()
            .position(|event| matches!(event, AgentEventDto::SteerQueued { steer_id, .. } if steer_id == "st-order"))
            .unwrap();
        let injected = got
            .iter()
            .position(|event| matches!(event, AgentEventDto::SteerInjected { steer_ids, .. } if steer_ids.iter().any(|id| id == "st-order")))
            .unwrap();
        assert!(queued < injected);
    }

    #[tokio::test]
    async fn crashed_turn_emits_error_and_finish() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_delay(std::time::Duration::from_millis(800))
                    .set_body_string(sse_hello()),
            )
            .mount(&server)
            .await;
        let hub = Arc::new(AgentHub::new());
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_clone = events.clone();
        hub.subscribe(
            "crash",
            Arc::new(move |event| {
                events_clone.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                start_request("crash", 1, "问", &server.uri()),
                Some("sk-test"),
                test_workspaces(),
            )
            .await
            .unwrap();
        hub.finish_crashed("crash", accepted.turn_id).await;
        let (error_at, finish_at) = {
            let got = events.lock().unwrap();
            let error_at = got
                .iter()
                .position(|event| matches!(event, AgentEventDto::Error { .. }))
                .unwrap();
            let finish_at = got
                .iter()
                .position(|event| matches!(event, AgentEventDto::TurnFinished { turn_id: 1, .. }))
                .unwrap();
            (error_at, finish_at)
        };
        assert!(error_at < finish_at);
        let sessions = hub.sessions.lock().await;
        assert!(main_slot(&sessions, "crash").is_some_and(|agent| agent.active_turn.is_none()));
    }

    fn persisted_hub() -> Arc<AgentHub> {
        Arc::new(
            AgentHub::new()
                .with_db(test_workspaces().db().clone())
                .with_paths(crate::services::agent::paths::AgentPaths {
                    plans_dir: Some(test_workspaces().plans_dir().to_path_buf()),
                    ..crate::services::agent::paths::AgentPaths::isolated()
                }),
        )
    }

    async fn isolated_persisted() -> (tempfile::TempDir, WorkspaceService, Arc<AgentHub>, String) {
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        let workspace_id = workspaces.list().await.unwrap()[0].id.clone();
        let hub = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(workspaces.plans_dir().to_path_buf()),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        (dir, workspaces, hub, workspace_id)
    }

    #[tokio::test]
    async fn get_session_reuses_the_same_workspace_conversation() {
        let hub = persisted_hub();
        let first = hub.get_session(&test_workspace_id()).await.unwrap();
        let second = hub.get_session(&test_workspace_id()).await.unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(first.workspace_id, test_workspace_id());
    }

    #[tokio::test]
    async fn get_session_returns_running_turn_snapshot() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let http = Client::new();
        let start = hub.start(
            &http,
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "在吗".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        );
        let opened = async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            hub.get_session(&workspace_id).await.unwrap()
        };
        let (accepted, snapshot) = tokio::join!(start, opened);
        accepted.unwrap();
        assert_eq!(snapshot.active_turn, Some(1));
        assert_eq!(snapshot.last_turn, 1);
    }

    #[tokio::test]
    async fn persisted_history_survives_a_new_hub_and_pages_by_turn() {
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

        let hub = persisted_hub();
        let session = hub.get_session(&test_workspace_id()).await.unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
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
        .unwrap();

        let page = hub.list_items(&session.id, None).await.unwrap();
        assert!(page.items.iter().any(|item| item.kind == "user"));
        assert!(page
            .items
            .iter()
            .filter(|item| item.turn_id > 0)
            .all(|item| item.turn_id == 1));

        let restored = persisted_hub();
        let again = restored.get_session(&test_workspace_id()).await.unwrap();
        assert_eq!(again.id, session.id);
        let loaded = restored.list_items(&again.id, None).await.unwrap();
        assert!(loaded
            .items
            .iter()
            .any(|item| item.kind == "user" && item.text.as_deref() == Some("在吗")));
        assert_eq!(
            loaded.items.first().map(|item| item.kind.as_str()),
            Some("system")
        );
        assert_eq!(loaded.items.first().map(|item| item.turn_id), Some(0));
    }

    #[tokio::test]
    async fn persisted_items_keep_order_kind_and_turn_across_two_turns() {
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

        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        for input in ["第一轮", "第二轮"] {
            hub.start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: session.id.clone(),
                    input: input.into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: workspace_id.clone(),
                },
                Some("sk-test"),
                &workspaces,
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        }

        let page = hub.list_items(&session.id, None).await.unwrap();
        assert_eq!(
            page.items.first().map(|item| item.kind.as_str()),
            Some("system")
        );
        assert_eq!(page.items.first().map(|item| item.turn_id), Some(0));
        let users: Vec<_> = page
            .items
            .iter()
            .filter(|item| item.kind == "user")
            .map(|item| (item.turn_id, item.text.clone()))
            .collect();
        assert_eq!(
            users,
            vec![(1, Some("第一轮".into())), (2, Some("第二轮".into()))]
        );
        assert!(page.items.windows(2).all(|pair| pair[0].seq < pair[1].seq));
    }

    #[tokio::test]
    async fn hidden_tool_results_are_persisted_with_flag() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(
                tool_calls_sse(&[("c-unknown", "not_a_real_tool", "{}")]),
                "text/event-stream",
            ))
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

        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "调用未知工具".into(),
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
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        let page = hub.list_items(&session.id, None).await.unwrap();
        assert!(page.items.iter().any(|item| {
            item.kind == "toolResult" && item.hidden && item.call_id.as_deref() == Some("c-unknown")
        }));
    }

    #[tokio::test]
    async fn reset_after_pull_reloads_session_from_db() {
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

        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "拉取前".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();

        hub.reset_after_pull().await;
        let again = hub.get_session(&workspace_id).await.unwrap();
        assert_eq!(again.id, session.id);
        let loaded = hub.list_items(&again.id, None).await.unwrap();
        assert!(loaded
            .items
            .iter()
            .any(|item| item.kind == "user" && item.text.as_deref() == Some("拉取前")));
    }

    #[tokio::test]
    async fn remove_workspace_deletes_session_rows() {
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let hub = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(dir.path().join("plans")),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        let session = hub.get_session(&added.id).await.unwrap();
        hub.remove_workspace(&workspaces, &added.id, &dir.path().join("plans"))
            .await
            .unwrap();
        assert!(
            super::session_db::load_session_row(workspaces.db(), &session.id)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn archive_workspace_keeps_session_rows() {
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let hub = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(dir.path().join("plans")),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        let session = hub.get_session(&added.id).await.unwrap();
        hub.archive_workspace(&workspaces, &added.id).await.unwrap();
        assert!(workspaces
            .list()
            .await
            .unwrap()
            .iter()
            .all(|workspace| workspace.id != added.id));
        assert!(
            super::session_db::load_session_row(workspaces.db(), &session.id)
                .await
                .unwrap()
                .is_some()
        );
        let restored = workspaces.add(&project.to_string_lossy()).await.unwrap();
        assert_eq!(restored.id, added.id);
        let again = hub.get_session(&added.id).await.unwrap();
        assert_eq!(again.id, session.id);
    }

    #[tokio::test]
    async fn open_workspace_remembers_current_and_falls_back_when_missing() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let project = _dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let opened = hub
            .open_workspace(&workspaces, Some(&added.id))
            .await
            .unwrap();
        assert_eq!(opened.workspace_id, added.id);
        let restored = hub.open_workspace(&workspaces, None).await.unwrap();
        assert_eq!(restored.workspace_id, added.id);
        hub.remove_workspace(&workspaces, &added.id, workspaces.plans_dir())
            .await
            .unwrap();
        let fallback = hub.open_workspace(&workspaces, None).await.unwrap();
        assert_eq!(fallback.workspace_id, workspace_id);
    }

    #[tokio::test]
    async fn start_rejects_workspace_that_does_not_match_session() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: session.id,
                    input: "hi".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some("http://127.0.0.1:1".into()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: "other".into(),
                },
                Some("sk-test"),
                &workspaces,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("工作区与当前会话不匹配"));
    }

    #[tokio::test]
    async fn unstarted_user_message_is_listed_after_reload() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let err = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: session.id.clone(),
                    input: "没发出去".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "unknown".into(),
                        model: "deepseek-flash".into(),
                        base_url: None,
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: workspace_id.clone(),
                },
                Some("sk-test"),
                &workspaces,
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("暂不支持供应商"));
        let page = hub.list_items(&session.id, None).await.unwrap();
        assert!(page
            .items
            .iter()
            .any(|item| item.kind == "user" && item.text.as_deref() == Some("没发出去")));
        let restored = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(workspaces.plans_dir().to_path_buf()),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        let again = restored.get_session(&workspace_id).await.unwrap();
        let loaded = restored.list_items(&again.id, None).await.unwrap();
        assert!(loaded
            .items
            .iter()
            .any(|item| item.kind == "user" && item.text.as_deref() == Some("没发出去")));
    }

    #[tokio::test]
    async fn open_running_session_does_not_revert_running_plan() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let pool = workspaces.db().get_pool_or_connect().await.unwrap();
        crate::db::plans::upsert_plan(
            &pool,
            &crate::db::plans::PlanRow {
                id: "plan-running".into(),
                session_id: session.id.clone(),
                agent_id: MAIN_AGENT_ID.into(),
                workspace_id: workspace_id.clone(),
                title: "执行中".into(),
                summary: "摘要".into(),
                status: "running".into(),
                submitted: 1,
                submitted_hash: None,
                created_at: 1,
                updated_at: 1,
            },
        )
        .await
        .unwrap();
        let http = Client::new();
        let start = hub.start(
            &http,
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "在吗".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        );
        let opened = async {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
            hub.open_workspace(&workspaces, Some(&workspace_id))
                .await
                .unwrap()
        };
        let (accepted, snapshot) = tokio::join!(start, opened);
        accepted.unwrap();
        assert_eq!(snapshot.active_turn, Some(1));
        let row = crate::db::plans::get_plan(&pool, "plan-running")
            .await
            .unwrap()
            .unwrap();
        assert_eq!(row.status, "running");
    }

    #[tokio::test]
    async fn remove_workspace_waits_for_turn_and_does_not_restore_items() {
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
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let project = _dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let session = hub.get_session(&added.id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let http = Client::new();
        hub.start(
            &http,
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "移除前".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: added.id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        hub.remove_workspace(&workspaces, &added.id, workspaces.plans_dir())
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        assert!(
            super::session_db::load_session_row(workspaces.db(), &session.id)
                .await
                .unwrap()
                .is_none()
        );
        let restored = hub.open_workspace(&workspaces, None).await.unwrap();
        assert_eq!(restored.workspace_id, workspace_id);
        let leftover = crate::db::items::list_items(
            &workspaces.db().get_pool_or_connect().await.unwrap(),
            &session.id,
            MAIN_AGENT_ID,
        )
        .await
        .unwrap();
        assert!(leftover.is_empty());
    }

    fn restored_hub(workspaces: &WorkspaceService) -> Arc<AgentHub> {
        Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(workspaces.plans_dir().to_path_buf()),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ))
    }

    async fn wait_for_event(
        events: &Arc<std::sync::Mutex<Vec<AgentEventDto>>>,
        pred: impl Fn(&AgentEventDto) -> bool,
        message: &'static str,
    ) {
        tokio::time::timeout(std::time::Duration::from_secs(8), async {
            loop {
                if events.lock().unwrap().iter().any(&pred) {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect(message);
    }

    #[tokio::test]
    async fn submitted_plan_survives_reload_and_can_execute() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let submitted = hub
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&submitted.path, "## 待办\n- [ ] 步骤\n").unwrap();
        {
            let mut record = submitted.record.lock().await;
            record.title = "已提交计划".into();
            record.summary = "摘要".into();
            record.mark_submitted(std::fs::read(&submitted.path).unwrap());
        }
        hub.persist_current_plan(&session.id).await.unwrap();

        let restored = restored_hub(&workspaces);
        let snapshot = restored.get_session(&workspace_id).await.unwrap();
        assert!(snapshot.current_plan.is_some());
        let (execute_plan, _) = restored
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Execute,
                workspaces.plans_dir(),
            )
            .await
            .unwrap();
        let execute_plan = execute_plan.expect("已提交计划应能挂到执行模式");
        let mut record = execute_plan.record.lock().await;
        assert!(record.submitted);
        assert!(record.submitted_body.is_some());
        plan::begin_execution(&mut record).unwrap();
        assert!(!record.refresh_required);
    }

    #[tokio::test]
    async fn unsubmitted_draft_cannot_execute_after_reload() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let draft = hub
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&draft.path, "## 待办\n- [ ] 草稿\n").unwrap();
        hub.persist_current_plan(&session.id).await.unwrap();
        let plan_id = draft.record.lock().await.id.clone();

        let restored = restored_hub(&workspaces);
        restored.get_session(&workspace_id).await.unwrap();
        let (unsubmitted, _) = restored
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Execute,
                workspaces.plans_dir(),
            )
            .await
            .unwrap();
        assert!(unsubmitted.is_none());
        restored
            .subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let err = restored
            .execute_plan(
                &Client::new(),
                AgentExecutePlanRequestDto {
                    session_id: session.id.clone(),
                    plan_id,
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
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("尚未提交"));
    }

    #[tokio::test]
    async fn reloaded_plan_requires_refresh_when_body_hash_changed() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let plan = hub
            .prepare_turn_plan(
                &session.id,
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
            record.title = "计划".into();
            record.summary = "摘要".into();
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        hub.persist_current_plan(&session.id).await.unwrap();
        std::fs::write(&plan.path, "## 待办\n- [ ] 外部改过\n").unwrap();

        let restored = restored_hub(&workspaces);
        restored.get_session(&workspace_id).await.unwrap();
        let (execute_plan, _) = restored
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Execute,
                workspaces.plans_dir(),
            )
            .await
            .unwrap();
        let execute_plan = execute_plan.expect("哈希变化后仍应挂上已提交计划");
        let mut record = execute_plan.record.lock().await;
        assert!(record.submitted);
        assert!(record.submitted_body.is_none());
        plan::begin_execution(&mut record).unwrap();
        assert!(record.refresh_required);
    }

    #[tokio::test]
    async fn concurrent_first_open_reuses_the_same_session() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let other = restored_hub(&workspaces);
        let first = hub.get_session(&workspace_id);
        let second = other.get_session(&workspace_id);
        let (left, right) = tokio::join!(first, second);
        assert_eq!(left.unwrap().id, right.unwrap().id);
    }

    #[tokio::test]
    async fn open_session_snapshot_includes_pending_approval() {
        let server = MockServer::start().await;
        let command = if cfg!(windows) {
            "Write-Output approved"
        } else {
            "printf approved"
        };
        let args = serde_json::json!({ "command": command, "timeout_seconds": 30 }).to_string();
        mount_once(&server, tool_calls_sse(&[("c1", "run_shell", &args)]), 0).await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "跑一下".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_for_event(
            &events,
            |event| matches!(event, AgentEventDto::ApprovalRequired { .. }),
            "应进入审批等待",
        )
        .await;
        let snapshot = hub.get_session(&workspace_id).await.unwrap();
        let pending = snapshot.pending_approval.expect("打开快照应带回挂起审批");
        assert_eq!(pending.call_id, "c1");
        assert_eq!(pending.turn_id, 1);
        hub.cancel(&session.id, 1).await.ok();
    }

    #[tokio::test]
    async fn open_session_snapshot_includes_pending_question() {
        let server = MockServer::start().await;
        let args = serde_json::json!({
            "questions": [{
                "question": "选哪个",
                "options": [
                    { "label": "甲", "recommended": true },
                    { "label": "乙", "recommended": false }
                ],
                "multi_select": false
            }]
        })
        .to_string();
        mount_once(&server, tool_calls_sse(&[("q1", "ask_question", &args)]), 0).await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Ask,
                session_id: session.id.clone(),
                input: "问问".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_for_event(
            &events,
            |event| matches!(event, AgentEventDto::QuestionRequired { .. }),
            "应进入提问等待",
        )
        .await;
        let snapshot = hub.get_session(&workspace_id).await.unwrap();
        let pending = snapshot.pending_question.expect("打开快照应带回挂起提问");
        assert_eq!(pending.call_id, "q1");
        assert_eq!(pending.turn_id, 1);
        assert_eq!(pending.questions[0].question, "选哪个");
        hub.cancel(&session.id, 1).await.ok();
    }

    #[tokio::test]
    async fn usage_event_is_emitted_after_the_row_is_persisted() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"你好\"}}]}\n\ndata: {\"choices\":[{\"delta\":{},\"finish_reason\":\"stop\"}],\"usage\":{\"prompt_tokens\":3,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n",
                    ),
            )
            .mount(&server)
            .await;
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let collected = events.clone();
        hub.subscribe(
            &session.id,
            Arc::new(move |event| {
                collected.lock().unwrap().push(event);
                true
            }),
        )
        .await
        .unwrap();
        hub.start(
            &Client::new(),
            AgentStartRequestDto {
                mode: RunMode::Execute,
                session_id: session.id.clone(),
                input: "你好".into(),
                model_params: AgentModelParamsDto {
                    provider_id: "deepseek".into(),
                    model: "deepseek-flash".into(),
                    base_url: Some(server.uri()),
                    reasoning_enabled: false,
                    reasoning_effort: None,
                    max_output_tokens: None,
                },
                workspace_id: workspace_id.clone(),
            },
            Some("sk-test"),
            &workspaces,
        )
        .await
        .unwrap();
        wait_for_event(
            &events,
            |event| matches!(event, AgentEventDto::Usage { .. }),
            "应收到用量事件",
        )
        .await;
        let usage = hub.get_usage(&session.id, None).await.unwrap();
        assert_eq!(usage.input_tokens, Some(3));
        assert_eq!(usage.totals.input_tokens, 3);
        let event_usage = events.lock().unwrap().iter().find_map(|event| match event {
            AgentEventDto::Usage { usage, .. } => Some(usage.clone()),
            _ => None,
        });
        let event_usage = event_usage.expect("用量事件应携带快照");
        assert_eq!(event_usage.input_tokens, Some(3));
        assert_eq!(event_usage.totals.input_tokens, 3);
        wait_turn_finished(&events, 1).await;
    }

    #[tokio::test]
    async fn remove_workspace_keeps_session_when_paths_cannot_be_saved() {
        let (_dir, workspaces, hub, _) = isolated_persisted().await;
        let project = _dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let session = hub.get_session(&added.id).await.unwrap();
        let tmp = _dir.path().join("app").join("workspaces.json.tmp");
        std::fs::create_dir(&tmp).unwrap();
        let err = hub
            .remove_workspace(&workspaces, &added.id, workspaces.plans_dir())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("workspaces.json") || err.to_string().contains("写入"));
        assert!(session_db::load_session_row(workspaces.db(), &session.id)
            .await
            .unwrap()
            .is_some());
        assert!(workspaces
            .list()
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == added.id));
        std::fs::remove_dir(&tmp).unwrap();
    }

    fn unpaired_history() -> (Vec<Item>, Vec<StoredItem>, Vec<u32>) {
        let items = vec![
            Item::User {
                text: "读文件".into(),
            },
            Item::ToolCall {
                id: "c-crash".into(),
                name: "read_file".into(),
                arguments: r#"{"path":"a.rs"}"#.into(),
            },
        ];
        let flags = items.iter().cloned().map(StoredItem::from_item).collect();
        (items, flags, vec![1, 1])
    }

    fn assert_history_pairs_tool(items: &[crate::dto::agent::AgentItemDto], call_id: &str) {
        assert!(items.iter().any(|item| {
            item.kind == "toolResult"
                && item.call_id.as_deref() == Some(call_id)
                && item.is_error == Some(true)
                && item.output.as_deref() == Some("本轮已中断，未执行该工具")
        }));
    }

    #[tokio::test]
    async fn reload_closes_unpaired_tool_calls_and_next_request_stays_paired() {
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

        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let (items, flags, turns) = unpaired_history();
        session_db::sync_items(workspaces.db(), &session.id, &items, &flags, &turns)
            .await
            .unwrap();

        let restored = restored_hub(&workspaces);
        restored.get_session(&workspace_id).await.unwrap();
        let page = restored.list_items(&session.id, None).await.unwrap();
        assert_history_pairs_tool(&page.items, "c-crash");

        restored
            .subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        restored
            .start_and_wait(
                &Client::new(),
                AgentStartRequestDto {
                    mode: RunMode::Execute,
                    session_id: session.id.clone(),
                    input: "继续".into(),
                    model_params: AgentModelParamsDto {
                        provider_id: "deepseek".into(),
                        model: "deepseek-flash".into(),
                        base_url: Some(server.uri()),
                        reasoning_enabled: false,
                        reasoning_effort: None,
                        max_output_tokens: None,
                    },
                    workspace_id: workspace_id.clone(),
                },
                Some("sk-test"),
                &workspaces,
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        let requests = server.received_requests().await.unwrap();
        let body: serde_json::Value = serde_json::from_slice(&requests[0].body).unwrap();
        let messages = body["messages"].as_array().unwrap();
        let assistant = messages
            .iter()
            .find(|message| message["role"] == "assistant" && message.get("tool_calls").is_some())
            .unwrap();
        assert_eq!(assistant["tool_calls"][0]["id"], "c-crash");
        let tool = messages
            .iter()
            .find(|message| message["role"] == "tool")
            .unwrap();
        assert_eq!(tool["tool_call_id"], "c-crash");
    }

    #[tokio::test]
    async fn finish_crashed_closes_unpaired_tool_calls() {
        let (_dir, _workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let (items, flags, turns) = unpaired_history();
        {
            let mut sessions = hub.sessions.lock().await;
            let agent = main_slot_mut(&mut sessions, &session.id).unwrap();
            agent.items = items;
            agent.item_flags = flags;
            agent.item_turns = turns;
            agent.last_turn = 1;
            agent.active_turn = Some(1);
        }
        hub.finish_crashed(&session.id, 1).await;
        let page = hub.list_items(&session.id, None).await.unwrap();
        assert_history_pairs_tool(&page.items, "c-crash");
        let sessions = hub.sessions.lock().await;
        let agent = main_slot(&sessions, &session.id).unwrap();
        assert!(agent.items.iter().any(|item| matches!(
            item,
            Item::ToolResult { call_id, output, is_error: true }
                if call_id == "c-crash" && output == "本轮已中断，未执行该工具"
        )));
    }

    #[tokio::test]
    async fn rewrite_keeps_item_created_at() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let (items, flags, turns) = unpaired_history();
        session_db::sync_items(workspaces.db(), &session.id, &items, &flags, &turns)
            .await
            .unwrap();
        let first = hub.list_items(&session.id, None).await.unwrap();
        let stamps: Vec<i64> = first.items.iter().map(|item| item.created_at).collect();
        assert!(stamps.iter().all(|stamp| *stamp > 0));
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        session_db::sync_items(workspaces.db(), &session.id, &items, &flags, &turns)
            .await
            .unwrap();
        let second = hub.list_items(&session.id, None).await.unwrap();
        let again: Vec<i64> = second.items.iter().map(|item| item.created_at).collect();
        assert_eq!(stamps, again);
    }

    #[tokio::test]
    async fn insert_before_user_keeps_user_created_at() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let user = Item::User {
            text: "你好".into(),
        };
        let user_flag = StoredItem::from_item(user.clone());
        session_db::sync_items(
            workspaces.db(),
            &session.id,
            std::slice::from_ref(&user),
            std::slice::from_ref(&user_flag),
            &[1],
        )
        .await
        .unwrap();
        let first = hub.list_items(&session.id, None).await.unwrap();
        let user_stamp = first.items[0].created_at;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let items = vec![
            Item::System {
                text: "<current-mode>execute</current-mode>".into(),
            },
            user,
        ];
        let flags = vec![StoredItem::from_item(items[0].clone()), user_flag];
        session_db::sync_items(workspaces.db(), &session.id, &items, &flags, &[1, 1])
            .await
            .unwrap();
        let second = hub.list_items(&session.id, None).await.unwrap();
        let restored = second
            .items
            .iter()
            .find(|item| item.kind == "user")
            .expect("用户消息仍在");
        assert_eq!(restored.created_at, user_stamp);
        assert_ne!(second.items[0].created_at, user_stamp);
    }

    #[tokio::test]
    async fn insert_system_prompt_keeps_first_user_created_at() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let user = Item::User {
            text: "第一句".into(),
        };
        let user_flag = StoredItem::from_item(user.clone());
        session_db::sync_items(
            workspaces.db(),
            &session.id,
            std::slice::from_ref(&user),
            std::slice::from_ref(&user_flag),
            &[1],
        )
        .await
        .unwrap();
        let first = hub.list_items(&session.id, None).await.unwrap();
        let user_stamp = first.items[0].created_at;
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let items = vec![
            Item::System {
                text: "基础提示".into(),
            },
            user,
        ];
        let flags = vec![StoredItem::from_item(items[0].clone()), user_flag];
        session_db::sync_items(workspaces.db(), &session.id, &items, &flags, &[0, 1])
            .await
            .unwrap();
        let second = hub.list_items(&session.id, None).await.unwrap();
        assert_eq!(second.items[0].kind, "system");
        assert_eq!(second.items[1].kind, "user");
        assert_eq!(second.items[1].created_at, user_stamp);
    }

    #[tokio::test]
    async fn reset_after_pull_bumps_store_generation() {
        let hub = AgentHub::new();
        assert_eq!(hub.store_generation(), 0);
        hub.reset_after_pull().await;
        assert_eq!(hub.store_generation(), 1);
    }

    #[tokio::test]
    async fn failed_plan_restore_does_not_stick_incomplete_session() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let submitted = hub
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&submitted.path, "## 待办\n- [ ] 步骤\n").unwrap();
        {
            let mut record = submitted.record.lock().await;
            record.title = "已提交计划".into();
            record.summary = "摘要".into();
            record.mark_submitted(std::fs::read(&submitted.path).unwrap());
        }
        hub.persist_current_plan(&session.id).await.unwrap();

        let blocked = _dir.path().join("blocked-plans");
        std::fs::write(&blocked, "not-a-dir").unwrap();
        let broken = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(blocked),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        assert!(broken.get_session(&workspace_id).await.is_err());
        assert!(!broken.sessions.lock().await.contains_key(&session.id));

        let restored = restored_hub(&workspaces);
        let snapshot = restored.get_session(&workspace_id).await.unwrap();
        assert!(snapshot.current_plan.is_some());
        restored
            .get_plan(&session.id, &submitted.record.lock().await.id)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn concurrent_open_on_same_hub_loads_complete_session() {
        let (_dir, workspaces, hub, workspace_id) = isolated_persisted().await;
        let session = hub.get_session(&workspace_id).await.unwrap();
        let submitted = hub
            .prepare_turn_plan(
                &session.id,
                &workspace_id,
                RunMode::Plan,
                workspaces.plans_dir(),
            )
            .await
            .unwrap()
            .0
            .unwrap();
        std::fs::write(&submitted.path, "## 待办\n- [ ] 步骤\n").unwrap();
        {
            let mut record = submitted.record.lock().await;
            record.title = "已提交计划".into();
            record.summary = "摘要".into();
            record.mark_submitted(std::fs::read(&submitted.path).unwrap());
        }
        hub.persist_current_plan(&session.id).await.unwrap();

        let restored = restored_hub(&workspaces);
        let first = restored.get_session(&workspace_id);
        let second = restored.get_session(&workspace_id);
        let (left, right) = tokio::join!(first, second);
        let left = left.unwrap();
        let right = right.unwrap();
        assert_eq!(left.id, right.id);
        assert!(left.current_plan.is_some());
        assert!(right.current_plan.is_some());
    }

    fn title_json(title: &str) -> serde_json::Value {
        serde_json::json!({
            "choices": [{ "message": { "content": format!("{{\"title\":\"{title}\"}}") } }]
        })
    }

    async fn mount_stream(server: &MockServer, delay_ms: u64) {
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": true })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_delay(std::time::Duration::from_millis(delay_ms))
                    .set_body_string(sse_hello()),
            )
            .mount(server)
            .await;
    }

    async fn mount_title(server: &MockServer, body: serde_json::Value, delay_ms: u64) {
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(delay_ms))
                    .set_body_json(body),
            )
            .mount(server)
            .await;
    }

    async fn wait_session_title(hub: &AgentHub, workspace_id: &str, expected: Option<&str>) {
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            loop {
                let title = hub.get_session(workspace_id).await.unwrap().title;
                if title.as_deref() == expected {
                    return;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("等待会话标题超时");
    }

    fn title_hub(workspaces: &WorkspaceService) -> Arc<AgentHub> {
        let hub = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(workspaces.plans_dir().to_path_buf()),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        hub.enable_title_generation();
        hub
    }

    #[tokio::test]
    async fn first_user_message_saves_generated_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        mount_title(&server, title_json("整理标题"), 0).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        assert!(session.title.is_none());
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "帮我整理页头标题", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        wait_session_title(&hub, &workspace_id, Some("整理标题")).await;
        let requests = server.received_requests().await.unwrap();
        let title_req = requests
            .iter()
            .map(|item| serde_json::from_slice::<serde_json::Value>(&item.body).unwrap())
            .find(|body| body["stream"] == false)
            .expect("应发出标题请求");
        assert_eq!(title_req["thinking"]["type"], "disabled");
        assert_eq!(title_req["reasoning_effort"], "none");
    }

    #[tokio::test]
    async fn opening_existing_session_does_not_generate_title() {
        let server = MockServer::start().await;
        mount_title(&server, title_json("不该出现"), 0).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        session_db::sync_items(
            workspaces.db(),
            &session.id,
            &[Item::User {
                text: "旧消息".into(),
            }],
            &[StoredItem::from_item(Item::User {
                text: "旧消息".into(),
            })],
            &[1],
        )
        .await
        .unwrap();
        let opened = hub
            .open_workspace(&workspaces, Some(&workspace_id))
            .await
            .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert!(opened.title.is_none());
        assert!(hub
            .get_session(&workspace_id)
            .await
            .unwrap()
            .title
            .is_none());
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn keep_decision_leaves_previous_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("整理标题")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{ "message": { "content": "{\"keep\":true}" } }]
            })))
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let http = Client::new();
        hub.start_and_wait(
            &http,
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "整理标题", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        wait_session_title(&hub, &workspace_id, Some("整理标题")).await;
        hub.start_and_wait(
            &http,
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 2, "继续", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("整理标题")
        );
    }

    #[tokio::test]
    async fn later_user_message_overrides_unfinished_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("先问一件事"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(250))
                    .set_body_json(title_json("旧标题")),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("改做另一件事"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("新标题")))
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let http = Client::new();
        hub.start_and_wait(
            &http,
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "先问一件事", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.start_and_wait(
            &http,
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 2, "改做另一件事", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        wait_session_title(&hub, &workspace_id, Some("新标题")).await;
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("新标题")
        );
    }

    #[tokio::test]
    async fn discarded_steer_does_not_generate_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 80).await;
        mount_title(&server, title_json("整理标题"), 0).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        hub.subscribe(
            &session.id,
            Arc::new({
                let events = events.clone();
                move |event| {
                    events.lock().unwrap().push(event);
                    true
                }
            }),
        )
        .await
        .unwrap();
        let start = {
            let hub = hub.clone();
            let session_id = session.id.clone();
            let workspace_id = workspace_id.clone();
            let uri = server.uri();
            tokio::spawn(async move {
                hub.start(
                    &Client::new(),
                    AgentStartRequestDto {
                        workspace_id,
                        ..start_request(&session_id, 1, "先跑一轮", &uri)
                    },
                    Some("sk-test"),
                    workspaces,
                )
                .await
            })
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { .. }))
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        hub.cancel(&session.id, 1).await.unwrap();
        start.await.unwrap().unwrap();
        wait_turn_finished(&events, 1).await;
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        let before = server.received_requests().await.unwrap().len();
        let outcome = hub
            .steer(
                &Client::new(),
                AgentSteerRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..steer_request(&session.id, "st-late", 1, "取消后才到", &server.uri())
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        assert_eq!(outcome.outcome, AgentSteerOutcome::Discarded);
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert_eq!(server.received_requests().await.unwrap().len(), before);
    }

    #[tokio::test]
    async fn queued_steer_generates_title_from_steer_text() {
        let server = MockServer::start().await;
        mount_stream(&server, 200).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("先跑一轮"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("先跑一轮")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("再补充一点"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("补充说明")))
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..start_request(&session.id, 1, "先跑一轮", &server.uri())
                },
                Some("sk-test"),
                &workspaces,
            )
            .await
            .unwrap();
        let outcome = hub
            .steer(
                &Client::new(),
                AgentSteerRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..steer_request(
                        &session.id,
                        "st-title",
                        accepted.turn_id,
                        "再补充一点",
                        &server.uri(),
                    )
                },
                Some("sk-test"),
                &workspaces,
            )
            .await
            .unwrap();
        assert_eq!(outcome.outcome, AgentSteerOutcome::Queued);
        wait_session_title(&hub, &workspace_id, Some("补充说明")).await;
    }

    #[tokio::test]
    async fn execute_plan_does_not_generate_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        mount_title(&server, title_json("不该出现"), 0).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        let plan = hub
            .prepare_turn_plan(
                &session.id,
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
            record.mark_submitted(std::fs::read(&plan.path).unwrap());
        }
        let plan_id = plan.record.lock().await.id.clone();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        hub.execute_plan_and_wait(
            &Client::new(),
            AgentExecutePlanRequestDto {
                session_id: session.id.clone(),
                plan_id,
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
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert!(hub
            .get_session(&workspace_id)
            .await
            .unwrap()
            .title
            .is_none());
        let title_calls = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|item| {
                serde_json::from_slice::<serde_json::Value>(&item.body)
                    .ok()
                    .is_some_and(|body| body["stream"] == false)
            })
            .count();
        assert_eq!(title_calls, 0);
    }

    #[tokio::test]
    async fn later_message_sees_unfinished_previous_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("先问一件事"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(250))
                    .set_body_json(title_json("旧标题")),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("当前标题：旧标题"))
            .and(body_string_contains("继续"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "choices": [{ "message": { "content": "{\"keep\":true}" } }]
            })))
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let http = Client::new();
        hub.start_and_wait(
            &http,
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "先问一件事", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.start_and_wait(
            &http,
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 2, "继续", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        wait_session_title(&hub, &workspace_id, Some("旧标题")).await;
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("旧标题")
        );
    }

    #[tokio::test]
    async fn cancel_drops_unfinished_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 400).await;
        mount_title(&server, title_json("不该出现"), 300).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        hub.subscribe(
            &session.id,
            Arc::new({
                let events = events.clone();
                move |event| {
                    events.lock().unwrap().push(event);
                    true
                }
            }),
        )
        .await
        .unwrap();
        let start = {
            let hub = hub.clone();
            let session_id = session.id.clone();
            let workspace_id = workspace_id.clone();
            let uri = server.uri();
            tokio::spawn(async move {
                hub.start(
                    &Client::new(),
                    AgentStartRequestDto {
                        workspace_id,
                        ..start_request(&session_id, 1, "先跑一轮", &uri)
                    },
                    Some("sk-test"),
                    workspaces,
                )
                .await
            })
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { .. }))
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        hub.cancel(&session.id, 1).await.unwrap();
        start.await.unwrap().unwrap();
        wait_turn_finished(&events, 1).await;
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert!(hub
            .get_session(&workspace_id)
            .await
            .unwrap()
            .title
            .is_none());
    }

    #[tokio::test]
    async fn cancel_keeps_title_already_saved() {
        let server = MockServer::start().await;
        mount_stream(&server, 400).await;
        mount_title(&server, title_json("整理标题"), 0).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        hub.subscribe(
            &session.id,
            Arc::new({
                let events = events.clone();
                move |event| {
                    events.lock().unwrap().push(event);
                    true
                }
            }),
        )
        .await
        .unwrap();
        let start = {
            let hub = hub.clone();
            let session_id = session.id.clone();
            let workspace_id = workspace_id.clone();
            let uri = server.uri();
            tokio::spawn(async move {
                hub.start(
                    &Client::new(),
                    AgentStartRequestDto {
                        workspace_id,
                        ..start_request(&session_id, 1, "先跑一轮", &uri)
                    },
                    Some("sk-test"),
                    workspaces,
                )
                .await
            })
        };
        wait_session_title(&hub, &workspace_id, Some("整理标题")).await;
        hub.cancel(&session.id, 1).await.unwrap();
        start.await.unwrap().unwrap();
        wait_turn_finished(&events, 1).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("整理标题")
        );
    }

    #[tokio::test]
    async fn cancel_drops_unfinished_steer_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 500).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("先跑一轮"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("先跑一轮")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("再补充一点"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(300))
                    .set_body_json(title_json("补充说明")),
            )
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..start_request(&session.id, 1, "先跑一轮", &server.uri())
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        wait_session_title(&hub, &workspace_id, Some("先跑一轮")).await;
        let outcome = hub
            .steer(
                &Client::new(),
                AgentSteerRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..steer_request(
                        &session.id,
                        "st-title",
                        accepted.turn_id,
                        "再补充一点",
                        &server.uri(),
                    )
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        assert_eq!(outcome.outcome, AgentSteerOutcome::Queued);
        hub.cancel(&session.id, accepted.turn_id).await.unwrap();
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("先跑一轮")
        );
    }

    #[tokio::test]
    async fn cancel_keeps_steer_title_already_saved() {
        let server = MockServer::start().await;
        mount_stream(&server, 500).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("先跑一轮"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("先跑一轮")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("再补充一点"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("补充说明")))
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..start_request(&session.id, 1, "先跑一轮", &server.uri())
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        wait_session_title(&hub, &workspace_id, Some("先跑一轮")).await;
        let outcome = hub
            .steer(
                &Client::new(),
                AgentSteerRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..steer_request(
                        &session.id,
                        "st-title",
                        accepted.turn_id,
                        "再补充一点",
                        &server.uri(),
                    )
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        assert_eq!(outcome.outcome, AgentSteerOutcome::Queued);
        wait_session_title(&hub, &workspace_id, Some("补充说明")).await;
        hub.cancel(&session.id, accepted.turn_id).await.unwrap();
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("补充说明")
        );
    }

    #[tokio::test]
    async fn loop_failure_still_saves_title() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": true })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_body_string(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"半截\"}}]}\n\ndata: not-json\n\n",
                    ),
            )
            .mount(&server)
            .await;
        mount_title(&server, title_json("失败后标题"), 200).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "会失败的一轮", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap_err();
        wait_session_title(&hub, &workspace_id, Some("失败后标题")).await;
    }

    #[tokio::test]
    async fn failed_turn_discards_steer_title() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": true })))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("content-type", "text/event-stream")
                    .set_delay(std::time::Duration::from_millis(800))
                    .set_body_string(
                        "data: {\"choices\":[{\"delta\":{\"content\":\"半截\"}}]}\n\ndata: not-json\n\n",
                    ),
            )
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("先跑一轮"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("先跑一轮")))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("再补充一点"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(2500))
                    .set_body_json(title_json("补充说明")),
            )
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        hub.set_max_turns(1);
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        hub.subscribe(
            &session.id,
            Arc::new({
                let events = events.clone();
                move |event| {
                    events.lock().unwrap().push(event);
                    true
                }
            }),
        )
        .await
        .unwrap();
        let accepted = hub
            .start(
                &Client::new(),
                AgentStartRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..start_request(&session.id, 1, "先跑一轮", &server.uri())
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        wait_session_title(&hub, &workspace_id, Some("先跑一轮")).await;
        let outcome = hub
            .steer(
                &Client::new(),
                AgentSteerRequestDto {
                    workspace_id: workspace_id.clone(),
                    ..steer_request(
                        &session.id,
                        "st-fail",
                        accepted.turn_id,
                        "再补充一点",
                        &server.uri(),
                    )
                },
                Some("sk-test"),
                workspaces,
            )
            .await
            .unwrap();
        assert_eq!(outcome.outcome, AgentSteerOutcome::Queued);
        wait_turn_finished(&events, accepted.turn_id).await;
        tokio::time::sleep(std::time::Duration::from_millis(2600)).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("先跑一轮")
        );
        assert!(events.lock().unwrap().iter().any(|event| {
            matches!(event, AgentEventDto::SteerDiscarded { steer_ids, .. } if steer_ids.iter().any(|id| id == "st-fail"))
        }));
    }

    #[tokio::test]
    async fn cancel_on_turn_started_drops_title_before_start_returns() {
        let server = MockServer::start().await;
        mount_stream(&server, 400).await;
        mount_title(&server, title_json("不该出现"), 300).await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let workspaces: &'static WorkspaceService = Box::leak(Box::new(workspaces));
        let hub = title_hub(workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        hub.subscribe(
            &session.id,
            Arc::new({
                let events = events.clone();
                move |event| {
                    events.lock().unwrap().push(event);
                    true
                }
            }),
        )
        .await
        .unwrap();
        let start = {
            let hub = hub.clone();
            let session_id = session.id.clone();
            let workspace_id = workspace_id.clone();
            let uri = server.uri();
            tokio::spawn(async move {
                hub.start(
                    &Client::new(),
                    AgentStartRequestDto {
                        workspace_id,
                        ..start_request(&session_id, 1, "启动后立刻取消", &uri)
                    },
                    Some("sk-test"),
                    workspaces,
                )
                .await
            })
        };
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            loop {
                if events
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|event| matches!(event, AgentEventDto::TurnStarted { .. }))
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        hub.cancel(&session.id, 1).await.unwrap();
        start.await.unwrap().unwrap();
        wait_turn_finished(&events, 1).await;
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert!(hub
            .get_session(&workspace_id)
            .await
            .unwrap()
            .title
            .is_none());
    }

    #[tokio::test]
    async fn archive_waits_for_unfinished_title() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        mount_title(&server, title_json("归档标题"), 300).await;
        let dir = tempfile::tempdir().unwrap();
        let workspaces = open_test_workspaces(dir.path());
        let project = dir.path().join("project");
        std::fs::create_dir_all(&project).unwrap();
        let added = workspaces.add(&project.to_string_lossy()).await.unwrap();
        let hub = Arc::new(AgentHub::new().with_db(workspaces.db().clone()).with_paths(
            crate::services::agent::paths::AgentPaths {
                plans_dir: Some(dir.path().join("plans")),
                ..crate::services::agent::paths::AgentPaths::isolated()
            },
        ));
        hub.enable_title_generation();
        let session = hub.get_session(&added.id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                workspace_id: added.id.clone(),
                ..start_request(&session.id, 1, "归档前生成标题", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.archive_workspace(&workspaces, &added.id).await.unwrap();
        assert_eq!(
            super::session_db::load_session_row(workspaces.db(), &session.id)
                .await
                .unwrap()
                .and_then(|row| row.title)
                .as_deref(),
            Some("归档标题")
        );
        let restored = workspaces.add(&project.to_string_lossy()).await.unwrap();
        assert_eq!(restored.id, added.id);
        assert_eq!(
            hub.get_session(&added.id).await.unwrap().title.as_deref(),
            Some("归档标题")
        );
    }

    #[tokio::test]
    async fn reset_after_pull_keeps_settled_title_and_ignores_stale_worker() {
        let server = MockServer::start().await;
        mount_stream(&server, 0).await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("换库前"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_delay(std::time::Duration::from_millis(300))
                    .set_body_json(title_json("换库前标题")),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chat/completions"))
            .and(body_partial_json(serde_json::json!({ "stream": false })))
            .and(body_string_contains("换库后"))
            .respond_with(ResponseTemplate::new(200).set_body_json(title_json("换库后标题")))
            .mount(&server)
            .await;
        let (_dir, workspaces, _hub, workspace_id) = isolated_persisted().await;
        let hub = title_hub(&workspaces);
        let session = hub.get_session(&workspace_id).await.unwrap();
        hub.subscribe(&session.id, Arc::new(|_| true))
            .await
            .unwrap();
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 1, "换库前", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        hub.reset_after_pull().await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("换库前标题")
        );
        hub.start_and_wait(
            &Client::new(),
            AgentStartRequestDto {
                workspace_id: workspace_id.clone(),
                ..start_request(&session.id, 2, "换库后", &server.uri())
            },
            Some("sk-test"),
            &workspaces,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        wait_session_title(&hub, &workspace_id, Some("换库后标题")).await;
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        assert_eq!(
            hub.get_session(&workspace_id)
                .await
                .unwrap()
                .title
                .as_deref(),
            Some("换库后标题")
        );
    }
}
