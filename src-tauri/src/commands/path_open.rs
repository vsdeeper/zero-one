use tauri::State;

use crate::error::AppResult;
use crate::services::path_open;
use crate::state::AppState;

/// 用系统默认程序打开工作区内路径、本机计划文件或普通区外路径
#[tauri::command]
pub async fn open_path(
    state: State<'_, AppState>,
    path: String,
    workspace_root: String,
) -> AppResult<()> {
    path_open::open_requested(
        state.agent.as_ref(),
        &state.workspaces,
        &state.resolved,
        path,
        &workspace_root,
    )
    .await
}
