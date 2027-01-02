use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 一轮对话的运行模式；默认执行。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/RunMode.ts")]
pub enum RunMode {
    #[default]
    Execute,
    Ask,
    Plan,
}

/// 用户对一次审批的决定；区外修改每次都需要重新审批。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ApprovalDecision.ts")]
pub enum ApprovalDecision {
    Allow,
    Deny,
}

/// 区外读取审批覆盖的范围。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ApprovalScope.ts")]
pub enum ApprovalScope {
    File,
    Directory,
}

/// 审批卡附带的脚本内容；超长时只给开头并标记已截断。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ApprovalScriptDto.ts")]
pub struct ApprovalScriptDto {
    pub path: String,
    pub content: String,
    pub truncated: bool,
}

/// 区外写入要展示的改动。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ApprovalChangeDto.ts")]
pub struct ApprovalChangeDto {
    pub path: String,
    pub old_text: Option<String>,
    pub new_text: String,
}

/// 一次审批的处理结果；完成态历史靠它还原审批卡和是否计时。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ApprovalStatusDto.ts")]
pub enum ApprovalStatusDto {
    Pending,
    Allowed,
    Denied,
    Cancelled,
}

/// 审批卡内容：shell 与区外读取/修改共用同一种展示入口。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ApprovalDto.ts")]
pub enum ApprovalDto {
    #[serde(rename_all = "camelCase")]
    Shell {
        command: String,
        timeout_seconds: u32,
        scripts: Vec<ApprovalScriptDto>,
        risks: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    OutsideRead {
        path: String,
        scope: ApprovalScope,
        validity: String,
        risks: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    OutsideWrite {
        path: String,
        change: ApprovalChangeDto,
        validity: String,
        risks: Vec<String>,
    },
}

/// 提问卡上的一个选项；推荐项由后端移到第一位。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/QuestionOptionDto.ts")]
pub struct QuestionOptionDto {
    pub label: String,
    pub recommended: bool,
}

/// 提问卡的一道题。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/QuestionDto.ts")]
pub struct QuestionDto {
    pub question: String,
    pub options: Vec<QuestionOptionDto>,
    pub multi_select: bool,
}

/// 用户对一道题的作答；跳过也算作答。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/QuestionAnswerDto.ts")]
pub struct QuestionAnswerDto {
    pub question_index: u32,
    #[serde(default)]
    pub selected: Vec<u32>,
    #[serde(default)]
    pub other: Option<String>,
    #[serde(default)]
    pub skipped: bool,
}

/// 工具结果的结构化展示信息；不把状态混进给模型的文本。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ToolResultMetaDto.ts")]
pub enum ToolResultMetaDto {
    #[serde(rename_all = "camelCase")]
    Shell {
        exit_code: Option<i32>,
        timed_out: bool,
        cancelled: bool,
    },
    #[serde(rename_all = "camelCase")]
    Question {
        answered: bool,
        ended_by_message: bool,
    },
}

/// 计划记录的生命周期状态。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanStatus.ts")]
pub enum PlanStatus {
    Pending,
    Running,
    Completed,
    Discarded,
}

/// 计划卡需要的元数据；正文只在计划详情命令里返回。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanDto.ts")]
pub struct PlanDto {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub summary: String,
    pub status: PlanStatus,
    pub body_available: bool,
    pub body_path: Option<String>,
    /// 「待办」小节的进度；正文缺失或格式不符时为空
    pub progress: Option<PlanProgressDto>,
}

/// 已处理（完成或跳过）的待办数与待办总数。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanProgressDto.ts")]
pub struct PlanProgressDto {
    pub done: u32,
    pub total: u32,
}

/// agent_get_plan 的返回值；正文缺失时 body 为空。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PlanDetailDto.ts")]
pub struct PlanDetailDto {
    pub plan: PlanDto,
    pub body: Option<String>,
}

/// 开始一轮时使用的模型与推理参数；供应商元数据由前端传入，密钥仍由 Rust 读凭据库。
/// 各请求平铺嵌入，序列化后仍是同一层字段。
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentModelParamsDto.ts"
)]
pub struct AgentModelParamsDto {
    pub provider_id: String,
    pub model: String,
    /// 只供测试指向本地 mock；IPC 不接收，避免把凭据库里的密钥发到前端给的任意地址
    #[serde(skip_deserializing)]
    #[ts(skip)]
    pub base_url: Option<String>,
    pub reasoning_enabled: bool,
    #[serde(default)]
    pub reasoning_effort: Option<String>,
    /// 当前模型配置的最大输出 token；空则不向上游发送
    #[serde(default)]
    #[ts(type = "number | null")]
    pub max_output_tokens: Option<u64>,
}

/// 启动一轮对话的入参
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentStartRequestDto.ts"
)]
pub struct AgentStartRequestDto {
    pub session_id: String,
    pub input: String,
    #[serde(flatten)]
    #[ts(flatten)]
    pub model_params: AgentModelParamsDto,
    /// 本轮使用的工作区；会话绑定该工作区
    pub workspace_id: String,
    #[serde(default)]
    pub mode: RunMode,
}

/// 执行中插话的入参。本轮已结束时，用其中的模型与工作区参数开始新的一轮
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentSteerRequestDto.ts"
)]
pub struct AgentSteerRequestDto {
    pub session_id: String,
    /// 前端生成的插话标识，事件用它对应界面上的插话
    pub steer_id: String,
    /// 插话针对的轮次；该轮已取消或失败时标为未生效，已正常结束时另开一轮
    pub turn_id: u32,
    pub input: String,
    #[serde(flatten)]
    #[ts(flatten)]
    pub model_params: AgentModelParamsDto,
    pub workspace_id: String,
    /// 只作用于另开的新一轮；进入当前循环的插话沿用原轮次的模式
    #[serde(default)]
    pub mode: RunMode,
}

/// 用户显式执行计划；模型与推理参数沿用当前输入区设置。
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentExecutePlanRequestDto.ts"
)]
pub struct AgentExecutePlanRequestDto {
    pub session_id: String,
    pub plan_id: String,
    #[serde(flatten)]
    #[ts(flatten)]
    pub model_params: AgentModelParamsDto,
}

/// 打开会话时仍在等待的审批
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PendingApprovalDto.ts")]
pub struct PendingApprovalDto {
    pub call_id: String,
    pub turn_id: u32,
    pub approval: ApprovalDto,
}

/// 打开会话时仍在等待的提问
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/PendingQuestionDto.ts")]
pub struct PendingQuestionDto {
    pub call_id: String,
    pub turn_id: u32,
    pub questions: Vec<QuestionDto>,
}

/// 会话偏好与当前计划，供打开工作区时恢复界面
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentSessionDto.ts")]
pub struct AgentSessionDto {
    pub id: String,
    pub workspace_id: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub mode: RunMode,
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<String>,
    /// 页头标题；尚未生成时为空，界面回落聊天或工作区名
    pub title: Option<String>,
    pub current_plan: Option<PlanDto>,
    /// 当前正在跑的轮次；空闲为 null
    pub active_turn: Option<u32>,
    /// 已登记过的最大轮次
    pub last_turn: u32,
    /// 本轮仍在等待的审批；空闲或重启后为空
    pub pending_approval: Option<PendingApprovalDto>,
    /// 本轮仍在等待的提问；空闲或重启后为空
    pub pending_question: Option<PendingQuestionDto>,
}

/// 历史分页中的一条可见或隐藏条目
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentItemDto.ts")]
pub struct AgentItemDto {
    #[ts(type = "number")]
    pub seq: i64,
    pub turn_id: u32,
    pub kind: String,
    pub text: Option<String>,
    pub call_id: Option<String>,
    pub name: Option<String>,
    pub arguments: Option<String>,
    pub output: Option<String>,
    pub is_error: Option<bool>,
    pub hidden: bool,
    pub ends_question: bool,
    pub waiting_approval: bool,
    pub steer_id: Option<String>,
    /// 条目写入时间，用来还原历史轮次用时
    #[ts(type = "number")]
    pub created_at: i64,
    /// 该段开始时间；缺省时前端回落到写入时间。工具条目上表示执行开始
    #[serde(default)]
    #[ts(optional, type = "number")]
    pub started_at: Option<i64>,
    /// 该段结束时间；工具条目上表示执行结束
    #[serde(default)]
    #[ts(optional, type = "number")]
    pub ended_at: Option<i64>,
    /// 后端解析后的提问，历史还原用它而不是原始参数
    #[serde(default)]
    #[ts(optional)]
    pub questions: Option<Vec<QuestionDto>>,
    /// 提问卡结构化作答
    #[serde(default)]
    #[ts(optional)]
    pub question_answers: Option<Vec<QuestionAnswerDto>>,
    #[serde(default)]
    #[ts(optional)]
    pub question_ended_by_message: Option<bool>,
    /// 完成态审批卡内容
    #[serde(default)]
    #[ts(optional)]
    pub approval: Option<ApprovalDto>,
    /// 完成态审批结果
    #[serde(default)]
    #[ts(optional)]
    pub approval_status: Option<ApprovalStatusDto>,
    /// 本轮达到轮数上限时标在该轮最后一条可见条目上
    #[serde(default)]
    #[ts(optional)]
    pub limit_reached: Option<bool>,
}

/// 仍在排队、尚未写入历史的插话
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/QueuedSteerDto.ts")]
pub struct QueuedSteerDto {
    pub steer_id: String,
    pub text: String,
    pub waiting_approval: bool,
    pub ends_question: bool,
}

/// 一页历史；没有更早内容时 has_more 为 false
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentItemPageDto.ts")]
pub struct AgentItemPageDto {
    pub items: Vec<AgentItemDto>,
    pub has_more: bool,
    /// 这页历史已经覆盖到的事件序号；更大的事件还没写进历史
    #[ts(type = "number")]
    pub history_seq: u64,
    /// 写出这页历史时正在进行的轮次；空闲为 null
    pub active_turn: Option<u32>,
    /// 写出这页历史时仍在排队的插话；加载更早历史时为空
    pub queued_steers: Vec<QueuedSteerDto>,
}

/// 更新会话的模型、模式与推理
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentUpdateSessionDto.ts"
)]
pub struct AgentUpdateSessionDto {
    pub session_id: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub mode: RunMode,
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<String>,
}

/// 最近一次请求的占用分类，各类之和等于该次 input_tokens
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/OccupancyDto.ts")]
pub struct OccupancyDto {
    #[ts(type = "number")]
    pub system: u64,
    #[ts(type = "number")]
    pub runtime: u64,
    #[ts(type = "number")]
    pub conversation: u64,
    #[ts(type = "number")]
    pub reasoning: u64,
    #[ts(type = "number")]
    pub tool: u64,
    #[ts(type = "number")]
    pub summary: u64,
    #[ts(type = "number")]
    pub task_list: u64,
}

/// 累计用量；缓存字段一次都没有时为空
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/UsageTotalsDto.ts")]
pub struct UsageTotalsDto {
    #[ts(type = "number")]
    pub input_tokens: u64,
    #[ts(type = "number")]
    pub output_tokens: u64,
    #[ts(type = "number | null")]
    pub cache_hit_tokens: Option<u64>,
    #[ts(type = "number | null")]
    pub cache_miss_tokens: Option<u64>,
}

/// 当前占用与本会话累计
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentUsageDto.ts")]
pub struct AgentUsageDto {
    #[ts(type = "number | null")]
    pub input_tokens: Option<u64>,
    #[ts(type = "number | null")]
    pub context_window: Option<u64>,
    pub occupancy: Option<OccupancyDto>,
    pub totals: UsageTotalsDto,
}

/// 开始一轮后的受理结果；轮次由后端分配
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentTurnAcceptedDto.ts"
)]
pub struct AgentTurnAcceptedDto {
    pub turn_id: u32,
}

/// 插话的处理结果
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentSteerOutcome.ts")]
pub enum AgentSteerOutcome {
    /// 已进入当前循环的插话队列
    Queued,
    /// 本轮已经结束，作为普通用户消息开始了新的一轮
    Started,
    /// 针对已取消或已失败的轮次，未进入队列也未开新一轮
    Discarded,
}

/// 插话命令的返回值
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/AgentSteerResultDto.ts"
)]
pub struct AgentSteerResultDto {
    pub outcome: AgentSteerOutcome,
    /// 入队时为针对的轮次；开新一轮时为新轮次；未生效时为请求中的轮次
    pub turn_id: u32,
}

/// 经 Channel 推给前端的运行事件；M1 不会发工具相关变体，但先占好字段
#[derive(Debug, Clone, Serialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/AgentEventDto.ts")]
pub enum AgentEventDto {
    #[serde(rename_all = "camelCase")]
    PlanUpdated {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        plan: PlanDto,
    },
    #[serde(rename_all = "camelCase")]
    TitleUpdated {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        title: String,
    },
    #[serde(rename_all = "camelCase")]
    TextDelta {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    ReasoningDelta {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        text: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolStarted {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        call_id: String,
        name: String,
        arguments: String,
        /// 这次工具调用执行时使用的工作区根路径
        workspace_root: String,
    },
    #[serde(rename_all = "camelCase")]
    ToolFinished {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        call_id: String,
        output: String,
        is_error: bool,
        meta: Option<ToolResultMetaDto>,
    },
    #[serde(rename_all = "camelCase")]
    ToolOutputDelta {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        call_id: String,
        delta: String,
    },
    #[serde(rename_all = "camelCase")]
    ApprovalRequired {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        call_id: String,
        approval: ApprovalDto,
    },
    /// 用户已处理或本轮取消了这次审批；重放时用来收掉仍显示待审批的卡片
    #[serde(rename_all = "camelCase")]
    ApprovalResolved {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        call_id: String,
        status: ApprovalStatusDto,
    },
    #[serde(rename_all = "camelCase")]
    QuestionRequired {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        call_id: String,
        questions: Vec<QuestionDto>,
    },
    #[serde(rename_all = "camelCase")]
    Usage {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        /// 落库后的占用与累计；contextWindow 由前端按该会话模型补上
        usage: AgentUsageDto,
    },
    #[serde(rename_all = "camelCase")]
    TurnFinished {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        cancelled: bool,
    },
    /// 一轮已登记并即将在后台运行；由插话开启时带上该插话 id
    #[serde(rename_all = "camelCase")]
    TurnStarted {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        steer_id: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SteerQueued {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        steer_id: String,
        text: String,
        waiting_approval: bool,
        ends_question: bool,
    },
    #[serde(rename_all = "camelCase")]
    SteerInjected {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        steer_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    SteerDiscarded {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        steer_ids: Vec<String>,
    },
    #[serde(rename_all = "camelCase")]
    LimitReached {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
    },
    #[serde(rename_all = "camelCase")]
    Error {
        session_id: String,
        agent_id: String,
        parent_agent_id: Option<String>,
        #[ts(type = "number")]
        seq: u64,
        turn_id: u32,
        message: String,
    },
}

impl AgentEventDto {
    /// 会话内递增序号；尚未发出时为 0
    pub fn seq(&self) -> u64 {
        match self {
            Self::PlanUpdated { seq, .. }
            | Self::TitleUpdated { seq, .. }
            | Self::TextDelta { seq, .. }
            | Self::ReasoningDelta { seq, .. }
            | Self::ToolStarted { seq, .. }
            | Self::ToolFinished { seq, .. }
            | Self::ToolOutputDelta { seq, .. }
            | Self::ApprovalRequired { seq, .. }
            | Self::ApprovalResolved { seq, .. }
            | Self::QuestionRequired { seq, .. }
            | Self::Usage { seq, .. }
            | Self::TurnFinished { seq, .. }
            | Self::TurnStarted { seq, .. }
            | Self::SteerQueued { seq, .. }
            | Self::SteerInjected { seq, .. }
            | Self::SteerDiscarded { seq, .. }
            | Self::LimitReached { seq, .. }
            | Self::Error { seq, .. } => *seq,
        }
    }

    /// 发送前写入会话序号
    pub fn set_seq(&mut self, next: u64) {
        match self {
            Self::PlanUpdated { seq, .. }
            | Self::TitleUpdated { seq, .. }
            | Self::TextDelta { seq, .. }
            | Self::ReasoningDelta { seq, .. }
            | Self::ToolStarted { seq, .. }
            | Self::ToolFinished { seq, .. }
            | Self::ToolOutputDelta { seq, .. }
            | Self::ApprovalRequired { seq, .. }
            | Self::ApprovalResolved { seq, .. }
            | Self::QuestionRequired { seq, .. }
            | Self::Usage { seq, .. }
            | Self::TurnFinished { seq, .. }
            | Self::TurnStarted { seq, .. }
            | Self::SteerQueued { seq, .. }
            | Self::SteerInjected { seq, .. }
            | Self::SteerDiscarded { seq, .. }
            | Self::LimitReached { seq, .. }
            | Self::Error { seq, .. } => *seq = next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_read_flat_model_params_and_default_to_execute() {
        let start: AgentStartRequestDto = serde_json::from_value(serde_json::json!({
            "sessionId": "s",
            "input": "hi",
            "providerId": "deepseek",
            "model": "deepseek-flash",
            "reasoningEnabled": true,
            "reasoningEffort": "high",
            "maxOutputTokens": 8192,
            "workspaceId": "w",
        }))
        .unwrap();
        assert_eq!(start.model_params.provider_id, "deepseek");
        assert_eq!(start.model_params.model, "deepseek-flash");
        assert_eq!(start.model_params.base_url, None);
        assert_eq!(start.model_params.max_output_tokens, Some(8192));
        assert_eq!(start.mode, RunMode::Execute);

        let steer: AgentSteerRequestDto = serde_json::from_value(serde_json::json!({
            "sessionId": "s",
            "steerId": "st",
            "turnId": 1,
            "input": "hi",
            "providerId": "deepseek",
            "model": "deepseek-flash",
            "reasoningEnabled": false,
            "workspaceId": "w",
            "mode": "plan",
        }))
        .unwrap();
        assert_eq!(steer.mode, RunMode::Plan);

        let execute: AgentExecutePlanRequestDto = serde_json::from_value(serde_json::json!({
            "sessionId": "s",
            "planId": "p",
            "providerId": "deepseek",
            "model": "deepseek-flash",
            "baseUrl": "http://127.0.0.1:1",
            "reasoningEnabled": false,
        }))
        .unwrap();
        assert_eq!(execute.model_params.base_url, None);
    }

    #[test]
    fn export_agent_dtos() {
        let event = AgentEventDto::TextDelta {
            session_id: "s".into(),
            agent_id: "main".into(),
            parent_agent_id: None,
            seq: 1,
            turn_id: 1,
            text: "你好".into(),
        };
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["kind"], "textDelta");
        assert_eq!(value["agentId"], "main");
        assert_eq!(value["text"], "你好");
    }
}
