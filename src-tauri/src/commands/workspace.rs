use tauri::State;

use crate::dto::workspace::WorkspaceDto;
use crate::error::AppResult;
use crate::state::AppState;

/// 列出已登记工作区，包含可用性
#[tauri::command]
pub async fn workspace_list(state: State<'_, AppState>) -> AppResult<Vec<WorkspaceDto>> {
    state.workspaces.list().await
}

/// 登记项目目录
#[tauri::command]
pub async fn workspace_add(
    state: State<'_, AppState>,
    root_path: String,
) -> AppResult<WorkspaceDto> {
    state.workspaces.add(&root_path).await
}

/// 移除工作区登记，不删除项目文件夹
#[tauri::command]
pub async fn workspace_remove(state: State<'_, AppState>, id: String) -> AppResult<()> {
    let target = state
        .agent
        .workspace_plan_cleanup_target(&id, &state.resolved.plans_dir)?;
    state.workspaces.remove(&id).await?;
    if let Err(err) = state.agent.remove_workspace_plans(&id, target).await {
        tracing::warn!("工作区 {id} 已移除，但清理本机计划目录失败: {err}");
    }
    Ok(())
}

/// 为不可用或需要更换目录的工作区重新指定路径
#[tauri::command]
pub async fn workspace_relocate(
    state: State<'_, AppState>,
    id: String,
    root_path: String,
) -> AppResult<WorkspaceDto> {
    state.workspaces.relocate(&id, &root_path).await
}
