use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use crate::dto::agent::{
    AgentEventDto, AgentExecutePlanRequestDto, AgentStartRequestDto, AgentSteerRequestDto,
    AgentSteerResultDto, AgentTurnAcceptedDto, ApprovalDecision, PlanDetailDto, QuestionAnswerDto,
};
use crate::error::AppResult;
use crate::state::AppState;

/// 订阅会话事件流；重复订阅时替换旧的 Channel
#[tauri::command]
pub async fn agent_subscribe(
    state: State<'_, AppState>,
    session_id: String,
    channel: Channel<AgentEventDto>,
) -> AppResult<()> {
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

/// 取消指定会话的指定轮次；本轮尚未登记或已经结束时忽略
#[tauri::command]
pub async fn agent_cancel(
    state: State<'_, AppState>,
    session_id: String,
    turn_id: u32,
) -> AppResult<()> {
    state.agent.cancel(&session_id, turn_id).await
}
