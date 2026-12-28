use tauri::State;

use crate::error::AppResult;
use crate::services::path_open;
use crate::state::AppState;

/// 用系统默认程序打开工作区内已存在的本地文件或目录
#[tauri::command]
pub async fn open_path(
    state: State<'_, AppState>,
    path: String,
    workspace_root: String,
) -> AppResult<()> {
    path_open::open_requested(
        &state.agent,
        &state.workspaces,
        &state.resolved.plans_dir,
        path,
        &workspace_root,
    )
    .await
}
