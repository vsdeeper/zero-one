use std::path::Path;

use crate::db::paths::ResolvedPaths;
use crate::error::{AppError, AppResult};
use crate::services::agent::paths::AgentPaths;
use crate::services::agent::{plan, AgentHub};
use crate::services::workspace::{is_same_or_within, normalize_for_compare, WorkspaceService};

/// 打开界面上的路径：工作区内直接打开；计划文件按本机计划目录打开；
/// 普通区外路径也可打开，涉密位置与磁盘根除外。用户点开自己看到的路径，不依赖 agent 是否已获批。
pub async fn open_requested(
    agent: &AgentHub,
    workspaces: &WorkspaceService,
    resolved: &ResolvedPaths,
    path: String,
    workspace_root: &str,
) -> AppResult<()> {
    let known_plan = agent.knows_plan_path(&path).await;
    let outside = Path::new(path.trim()).is_absolute();
    let root = workspaces.require_available_root(workspace_root).await;
    let plans_dir = resolved.plans_dir.clone();
    let agent_paths = AgentPaths::from_resolved(resolved);
    tokio::task::spawn_blocking(move || match root {
        Ok(root) => match open_path(&path, &root) {
            Ok(()) => Ok(()),
            Err(_) if known_plan => open_plan_path(&path, &plans_dir),
            Err(_) if outside => open_outside_path(&path, &agent_paths),
            Err(workspace_error) => Err(workspace_error),
        },
        Err(_) if known_plan => open_plan_path(&path, &plans_dir),
        Err(_) if outside => open_outside_path(&path, &agent_paths),
        Err(error) => Err(error),
    })
    .await
    .map_err(|err| AppError::InvalidArgument(format!("打开路径失败: {err}")))?
}

fn open_outside_path(path: &str, paths: &AgentPaths) -> AppResult<()> {
    let target = validate_absolute_existing(path)?;
    if crate::services::agent::tools::sensitive::check_path(
        target,
        target,
        crate::services::agent::tools::sensitive::Intent::Read,
        paths,
    )
    .is_err()
        || crate::services::agent::tools::sensitive::check_protected_location(target).is_err()
    {
        return Err(AppError::InvalidArgument(format!(
            "路径 {path} 受保护，已拒绝打开"
        )));
    }
    open_existing(target)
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
    fn outside_open_rejects_sensitive_and_disk_root() {
        let home = tempfile::tempdir().unwrap();
        let ssh = home.path().join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        let key = ssh.join("id_rsa");
        std::fs::write(&key, "secret").unwrap();
        let paths = AgentPaths {
            home_dir: Some(home.path().to_path_buf()),
            ..AgentPaths::isolated()
        };
        let error = open_outside_path(&key.to_string_lossy(), &paths).unwrap_err();
        assert!(error.to_string().contains("受保护"));

        let root = if cfg!(windows) { r"C:\" } else { "/" };
        let error = open_outside_path(root, &paths).unwrap_err();
        assert!(error.to_string().contains("受保护"));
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
