use tauri::State;

use crate::dto::sync::{SyncDataDto, SyncPreviewDto};
use crate::error::AppResult;
use crate::services::sync;
use crate::state::AppState;

/// 读取同步数据（纯读，初始化与迁移在启动阶段完成）
#[tauri::command]
pub async fn get_sync_data(state: State<'_, AppState>) -> AppResult<SyncDataDto> {
    sync::get_data(&state.resolved).await
}

/// 更新云盘同步目录，校验通过后落盘
#[tauri::command]
pub async fn set_sync_config(
    remote_data_dir: String,
    state: State<'_, AppState>,
) -> AppResult<SyncDataDto> {
    sync::set_remote_dir(&state.resolved, remote_data_dir).await
}

/// 推送本机数据到云盘
#[tauri::command]
pub async fn sync_push(state: State<'_, AppState>) -> AppResult<SyncDataDto> {
    state
        .sync_guard
        .run(sync::push(&state.db, &state.resolved))
        .await
}

/// 从云盘拉取最新快照覆盖本机
#[tauri::command]
pub async fn sync_pull(state: State<'_, AppState>) -> AppResult<SyncDataDto> {
    state
        .sync_guard
        .run(sync::pull(
            &state.db,
            &state.resolved,
            &state.workspaces,
            state.agent.as_ref(),
        ))
        .await
}

/// 读取同步预览（云盘快照实况 + 本次操作影响），只读不写
#[tauri::command]
pub async fn sync_preview(state: State<'_, AppState>) -> AppResult<SyncPreviewDto> {
    sync::preview(&state.resolved).await
}
