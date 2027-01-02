use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use crate::dto::agent::{
    AgentEventDto, AgentExecutePlanRequestDto, AgentItemPageDto, AgentSessionDto,
    AgentStartRequestDto, AgentSteerRequestDto, AgentSteerResultDto, AgentTurnAcceptedDto,
    AgentUpdateSessionDto, AgentUsageDto, ApprovalDecision, PlanDetailDto, QuestionAnswerDto,
};
use crate::error::AppResult;
use crate::state::AppState;

/// 订阅会话事件流；重复订阅时只替换接收端，进行中的轮次随后续事件改走新 Channel
#[tauri::command]
pub async fn agent_subscribe(
    state: State<'_, AppState>,
    session_id: String,
    channel: Channel<AgentEventDto>,
) -> AppResult<u64> {
    let emit = Arc::new(move |event| channel.send(event).is_ok());
    state.agent.subscribe(&session_id, emit).await
}

/// 启动一轮对话；准备成功后立即返回轮次，事件走会话订阅
#[tauri::command]
pub async fn agent_start(
    state: State<'_, AppState>,
    request: AgentStartRequestDto,
) -> AppResult<AgentTurnAcceptedDto> {
    state
        .agent
        .start(&state.llm_http, request, None, &state.workspaces)
        .await
}

/// 执行中插话；本轮已经结束时作为下一条普通用户消息开始新的一轮
#[tauri::command]
pub async fn agent_steer(
    state: State<'_, AppState>,
    request: AgentSteerRequestDto,
) -> AppResult<AgentSteerResultDto> {
    state
        .agent
        .steer(&state.llm_http, request, None, &state.workspaces)
        .await
}

/// 读取当前会话的一份计划；正文缺失时仍返回记录和摘要。
#[tauri::command]
pub async fn agent_get_plan(
    state: State<'_, AppState>,
    session_id: String,
    plan_id: String,
) -> AppResult<PlanDetailDto> {
    state.agent.get_plan(&session_id, &plan_id).await
}

/// 用户点击计划卡上的执行；由同一主 agent 继续，不接受模型自行触发。
#[tauri::command]
pub async fn agent_execute_plan(
    state: State<'_, AppState>,
    request: AgentExecutePlanRequestDto,
) -> AppResult<AgentTurnAcceptedDto> {
    state
        .agent
        .execute_plan(&state.llm_http, request, None, &state.workspaces)
        .await
}

/// 用户对挂起的审批作出决定
#[tauri::command]
pub async fn agent_approve(
    state: State<'_, AppState>,
    session_id: String,
    call_id: String,
    decision: ApprovalDecision,
) -> AppResult<()> {
    state.agent.approve(&session_id, &call_id, decision).await
}

/// 用户在提问卡上点「继续」提交回答
#[tauri::command]
pub async fn agent_answer(
    state: State<'_, AppState>,
    session_id: String,
    call_id: String,
    answers: Vec<QuestionAnswerDto>,
) -> AppResult<()> {
    state.agent.answer(&session_id, &call_id, answers).await
}

/// 打开工作区：写入当前选择并返回该工作区会话。`workspace_id` 为空时按库中记录恢复。
#[tauri::command]
pub async fn agent_open_workspace(
    state: State<'_, AppState>,
    workspace_id: Option<String>,
) -> AppResult<AgentSessionDto> {
    state
        .agent
        .open_workspace(&state.workspaces, workspace_id.as_deref())
        .await
}

/// 读取该工作区会话的当前状态；不改当前工作区，也不记打开时间
#[tauri::command]
pub async fn agent_get_session(
    state: State<'_, AppState>,
    workspace_id: String,
) -> AppResult<AgentSessionDto> {
    state.agent.get_session(&workspace_id).await
}

/// 按轮分页加载历史
#[tauri::command]
pub async fn agent_list_items(
    state: State<'_, AppState>,
    session_id: String,
    before_seq: Option<i64>,
) -> AppResult<AgentItemPageDto> {
    state.agent.list_items(&session_id, before_seq).await
}

/// 保存会话的模型、模式与推理
#[tauri::command]
pub async fn agent_update_session(
    state: State<'_, AppState>,
    request: AgentUpdateSessionDto,
) -> AppResult<AgentSessionDto> {
    state.agent.update_session(request).await
}

/// 读取占用与本会话累计用量
#[tauri::command]
pub async fn agent_get_usage(
    state: State<'_, AppState>,
    session_id: String,
    context_window: Option<u64>,
) -> AppResult<AgentUsageDto> {
    state.agent.get_usage(&session_id, context_window).await
}

/// 取消指定会话的指定轮次；本轮尚未登记或已经结束时忽略
#[tauri::command]
pub async fn agent_cancel(
    state: State<'_, AppState>,
    session_id: String,
    turn_id: u32,
) -> AppResult<()> {
    state.agent.cancel(&session_id, turn_id).await
}

/// 读取内存会话作废世代号；拉取换库并丢掉内存会话后递增
#[tauri::command]
pub fn agent_store_generation(state: State<'_, AppState>) -> u64 {
    state.agent.store_generation()
}
