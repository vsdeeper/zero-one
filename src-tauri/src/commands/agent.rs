use std::sync::Arc;

use tauri::ipc::Channel;
use tauri::State;

use crate::dto::agent::{AgentEventDto, AgentStartRequestDto};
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
        .start(&state.llm_http, request, None, emit)
        .await
}

/// 取消指定会话正在进行的循环
#[tauri::command]
pub async fn agent_cancel(state: State<'_, AppState>, session_id: String) -> AppResult<()> {
    state.agent.cancel(&session_id).await
}
