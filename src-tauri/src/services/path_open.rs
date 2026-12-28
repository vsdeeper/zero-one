use std::path::Path;

use crate::error::{AppError, AppResult};
use crate::services::agent::{plan, AgentHub};
use crate::services::workspace::{is_same_or_within, normalize_for_compare, WorkspaceService};

/// 打开界面上的路径：先按当前工作区内的路径校验；工作区不可用或路径不在工作区内时，
/// 只有当前进程登记过的计划文件才改按本机计划目录打开。
pub async fn open_requested(
    agent: &AgentHub,
    workspaces: &WorkspaceService,
    plans_dir: &Path,
    path: String,
    workspace_root: &str,
) -> AppResult<()> {
    let known_plan = agent.knows_plan_path(&path).await;
    let root = workspaces.require_available_root(workspace_root).await;
    let plans_dir = plans_dir.to_path_buf();
    tokio::task::spawn_blocking(move || match root {
        Ok(root) => match open_path(&path, &root) {
            Ok(()) => Ok(()),
            Err(_) if known_plan => open_plan_path(&path, &plans_dir),
            Err(workspace_error) => Err(workspace_error),
        },
        Err(_) if known_plan => open_plan_path(&path, &plans_dir),
        Err(error) => Err(error),
    })
    .await
    .map_err(|err| AppError::InvalidArgument(format!("打开路径失败: {err}")))?
}

/// 用系统默认程序打开已存在的本地文件或目录。
///
/// 只接受绝对路径，避免把相对路径或网址交给系统打开；解析后必须落在给定工作区内。
pub fn open_path(path: &str, workspace_root: &Path) -> AppResult<()> {
    validate_workspace_path(path, workspace_root)?;
    open_existing(Path::new(path.trim()))
}

/// 打开应用本机计划目录中的 Markdown；计划卡只传入后端返回的路径。
pub fn open_plan_path(path: &str, plans_dir: &Path) -> AppResult<()> {
    let target = plan::validate_managed_plan_path(plans_dir, Path::new(path.trim()), false)
        .map_err(AppError::InvalidArgument)?;
    if target.extension().and_then(|value| value.to_str()) != Some("md") {
        return Err(AppError::InvalidArgument(format!(
            "路径 {path} 不是本机计划文件，已拒绝打开"
        )));
    }
    open_existing(&target)
}

fn validate_workspace_path(path: &str, workspace_root: &Path) -> AppResult<()> {
    let target = validate_absolute_existing(path)?;
    let root = normalize_for_compare(workspace_root);
    let resolved = normalize_for_compare(target);
    if !is_same_or_within(&resolved, &root) {
        return Err(AppError::InvalidArgument(format!(
            "路径 {path} 位于当前工作区之外，已拒绝打开"
        )));
    }
    Ok(())
}

fn validate_absolute_existing(path: &str) -> AppResult<&Path> {
    let path = path.trim();
    if path.is_empty() {
        return Err(AppError::InvalidArgument("路径不能为空".to_string()));
    }
    let target = Path::new(path);
    if !target.is_absolute() {
        return Err(AppError::InvalidArgument(format!(
            "路径必须是绝对路径: {path}"
        )));
    }
    if !target.exists() {
        return Err(AppError::InvalidArgument(format!("路径不存在: {path}")));
    }
    Ok(target)
}

fn open_existing(target: &Path) -> AppResult<()> {
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        opener::open(target).map_err(|err| {
            AppError::InvalidArgument(format!("无法打开 {}: {err}", target.display()))
        })
    }
    #[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
    {
        Err(AppError::InvalidArgument(
            "当前平台不支持打开本地路径".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_relative_and_missing_paths() {
        let root = std::env::temp_dir();
        assert!(open_path("  ", &root).is_err());
        assert!(open_path("src/main.rs", &root).is_err());
        let missing = std::env::temp_dir().join("zero-one-missing-path-for-open");
        let error = open_path(&missing.to_string_lossy(), &root).unwrap_err();
        assert!(error.to_string().contains("路径不存在"));
    }

    #[test]
    fn rejects_path_outside_workspace() {
        let workspace = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("secret.txt");
        std::fs::write(&secret, "outside").unwrap();
        let error = open_path(&secret.to_string_lossy(), workspace.path()).unwrap_err();
        assert!(error.to_string().contains("工作区之外"));
    }

    #[test]
    fn plan_opening_only_accepts_markdown_inside_plans_dir() {
        let dir = tempfile::tempdir().unwrap();
        let plans = dir.path().join("plans");
        std::fs::create_dir_all(&plans).unwrap();
        let outside = dir.path().join("other.md");
        std::fs::write(&outside, "x").unwrap();
        assert!(open_plan_path(&outside.to_string_lossy(), &plans).is_err());

        let text = plans.join("note.txt");
        std::fs::write(&text, "x").unwrap();
        assert!(open_plan_path(&text.to_string_lossy(), &plans).is_err());
    }
}
