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
    let plans_dir = state.resolved.plans_dir.clone();
    let known_plan = state.agent.knows_plan_path(&path).await;
    let root = state
        .workspaces
        .require_available_root(&workspace_root)
        .await;
    tauri::async_runtime::spawn_blocking(move || match root {
        Ok(root) => match path_open::open_path(&path, &root) {
            Ok(()) => Ok(()),
            Err(_) if known_plan => path_open::open_plan_path(&path, &plans_dir),
            Err(workspace_error) => Err(workspace_error),
        },
        Err(_) if known_plan => path_open::open_plan_path(&path, &plans_dir),
        Err(error) => Err(error),
    })
    .await
    .map_err(|err| crate::error::AppError::InvalidArgument(format!("打开路径失败: {err}")))?
}
