use std::path::Path;

use crate::error::{AppError, AppResult};
use crate::services::workspace::{is_same_or_within, normalize_for_compare};

/// 用系统默认程序打开已存在的本地文件或目录。
///
/// 只接受绝对路径，避免把相对路径或网址交给系统打开；解析后必须落在给定工作区内。
pub fn open_path(path: &str, workspace_root: &Path) -> AppResult<()> {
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
    let root = normalize_for_compare(workspace_root);
    let resolved = normalize_for_compare(target);
    if !is_same_or_within(&resolved, &root) {
        return Err(AppError::InvalidArgument(format!(
            "路径 {path} 位于当前工作区之外，已拒绝打开"
        )));
    }

    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    {
        opener::open(target)
            .map_err(|err| AppError::InvalidArgument(format!("无法打开 {path}: {err}")))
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
}
