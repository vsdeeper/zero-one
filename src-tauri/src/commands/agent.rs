use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use crate::dto::agent::{
    AgentEventDto, AgentStartRequestDto, AgentSteerOutcome, AgentSteerRequestDto,
};
use crate::error::AppResult;
use crate::state::AppState;

/// 启动一轮流式对话，事件经 Channel 推送；同一会话已有循环时拒绝
#[tauri::command]
pub async fn agent_start(
    state: State<'_, AppState>,
    request: AgentStartRequestDto,
    channel: Channel<AgentEventDto>,
) -> AppResult<()> {
    let emit = Arc::new(move |event| {
        let _ = channel.send(event);
    });
    state
        .agent
        .start(&state.llm_http, request, None, &state.workspaces, emit)
        .await
}

/// 执行中插话；本轮已经结束时作为下一条普通用户消息开始新的一轮，事件经 Channel 推送
#[tauri::command]
pub async fn agent_steer(
    state: State<'_, AppState>,
    request: AgentSteerRequestDto,
    channel: Channel<AgentEventDto>,
) -> AppResult<AgentSteerOutcome> {
    let emit = Arc::new(move |event| {
        let _ = channel.send(event);
    });
    state
        .agent
        .steer(&state.llm_http, request, None, &state.workspaces, emit)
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
