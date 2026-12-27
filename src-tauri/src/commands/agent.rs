use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use crate::dto::agent::{
    AgentEventDto, AgentExecutePlanRequestDto, AgentStartRequestDto, AgentSteerOutcome,
    AgentSteerRequestDto, PlanDetailDto, RunMode,
};
use crate::error::AppResult;
use crate::state::AppState;

/// 启动一轮流式对话，事件经 Channel 推送；同一会话已有循环时拒绝
#[tauri::command]
pub async fn agent_start(
    state: State<'_, AppState>,
    request: AgentStartRequestDto,
    mode: Option<RunMode>,
    channel: Channel<AgentEventDto>,
) -> AppResult<()> {
    let emit = Arc::new(move |event| {
        let _ = channel.send(event);
    });
    state
        .agent
        .start_with_mode(
            &state.llm_http,
            request,
            mode.unwrap_or_default(),
            None,
            &state.workspaces,
            emit,
        )
        .await
}

/// 执行中插话；本轮已经结束时作为下一条普通用户消息开始新的一轮，事件经 Channel 推送
#[tauri::command]
pub async fn agent_steer(
    state: State<'_, AppState>,
    request: AgentSteerRequestDto,
    mode: Option<RunMode>,
    channel: Channel<AgentEventDto>,
) -> AppResult<AgentSteerOutcome> {
    let emit = Arc::new(move |event| {
        let _ = channel.send(event);
    });
    state
        .agent
        .steer_with_mode(
            &state.llm_http,
            request,
            mode.unwrap_or_default(),
            None,
            &state.workspaces,
            emit,
        )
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
    channel: Channel<AgentEventDto>,
) -> AppResult<()> {
    let emit = Arc::new(move |event| {
        let _ = channel.send(event);
    });
    state
        .agent
        .execute_plan(&state.llm_http, request, None, &state.workspaces, emit)
        .await
}

/// 取消指定会话的指定轮次；启动尚未登记时记下，对上后再停
#[tauri::command]
pub async fn agent_cancel(
    state: State<'_, AppState>,
    session_id: String,
    turn_id: u32,
) -> AppResult<()> {
    state.agent.cancel(&session_id, turn_id).await
}
