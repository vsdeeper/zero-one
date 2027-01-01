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

/// 归档工作区：从列表隐藏，保留登记、对话与计划
#[tauri::command]
pub async fn workspace_archive(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state.agent.archive_workspace(&state.workspaces, &id).await
}

/// 删除工作区登记、对话与本机计划，不删除项目文件夹
#[tauri::command]
pub async fn workspace_remove(state: State<'_, AppState>, id: String) -> AppResult<()> {
    state
        .agent
        .remove_workspace(&state.workspaces, &id, &state.resolved.plans_dir)
        .await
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

/// 读取工作区当前 git 分支；没有仓库或没有分支时返回空
#[tauri::command]
pub async fn workspace_git_branch(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<Option<String>> {
    let Some(root) = state.workspaces.available_root(&id).await? else {
        return Ok(None);
    };
    Ok(crate::services::git::current_branch(&root))
}
