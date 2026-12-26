use std::fs;
use std::path::{Path, PathBuf};

use crate::db::paths::{ResolvedPaths, SYNC_MARKER_FILE_NAME};
use crate::dto::sync::SyncDataDto;
use crate::error::{AppError, AppResult};

use super::data::SyncData;
use super::snapshot;

/// 标记文件内容：给在云盘里看到它的用户一个说明
const MARKER_CONTENT: &str = "此文件标记该目录为 zero-one 的云盘同步目录，请勿删除。\n";

/// 读取同步数据（纯读，不写文件）
pub(super) fn get_data(paths: &ResolvedPaths) -> AppResult<SyncDataDto> {
    Ok(SyncData::load(&paths.sync_path).to_dto())
}

/// 更新云盘同步目录：校验通过并确保目录带同步标记后落盘
pub(super) fn set_remote_dir(paths: &ResolvedPaths, raw: &str) -> AppResult<SyncDataDto> {
    let dir = validate_remote_dir(raw, &paths.app_dir, &paths.user_dir)?;
    ensure_marker(&dir)?;
    let mut data = SyncData::load(&paths.sync_path);
    data.set_remote_dir(raw.trim().to_string());
    data.save(&paths.sync_path)?;
    Ok(data.to_dto())
}

/// 目录是否带同步标记；push/pull 只对带标记的目录做镜像
pub(super) fn has_marker(dir: &Path) -> bool {
    fs::symlink_metadata(dir.join(SYNC_MARKER_FILE_NAME)).is_ok()
}

/// 校验云盘目录：必填、绝对路径、非磁盘根目录、与应用数据根及用户数据根互不包含、目录必须真实存在。
/// 镜像会删除目标侧多余条目，任一方向的包含关系都会误删数据。
fn validate_remote_dir(raw: &str, app_dir: &Path, user_dir: &Path) -> AppResult<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidArgument("请选择云盘同步地址".to_string()));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(AppError::InvalidArgument(
            "请选择绝对路径，例如 D:\\华为云盘".to_string(),
        ));
    }
    if path.parent().is_none() {
        return Err(AppError::InvalidArgument(
            "不能选择磁盘根目录，请在云盘中新建一个专用文件夹".to_string(),
        ));
    }
    reject_overlap(&path, app_dir, "应用数据目录")?;
    reject_overlap(&path, user_dir, "用户数据目录")?;
    if !path.is_dir() {
        return Err(AppError::InvalidArgument(
            "云盘目录不存在，请重新选择".to_string(),
        ));
    }
    Ok(path)
}

fn reject_overlap(remote: &Path, data_root: &Path, label: &str) -> AppResult<()> {
    if is_within(remote, data_root) {
        return Err(AppError::InvalidArgument(format!(
            "同步地址不能放在{label}内"
        )));
    }
    if is_within(data_root, remote) {
        return Err(AppError::InvalidArgument(format!(
            "同步地址不能是{label}的上级目录"
        )));
    }
    Ok(())
}

/// 已带标记的目录直接复用（换电脑后指向已有同步目录）；未带标记时，
/// 空目录或含本应用快照的目录（之前同步过、尚无标记）补写标记，其余一律拒绝
fn ensure_marker(dir: &Path) -> AppResult<()> {
    if has_marker(dir) {
        return Ok(());
    }
    let names: Vec<String> = fs::read_dir(dir)
        .map_err(|err| AppError::InvalidArgument(format!("无法读取云盘目录: {err}")))?
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    let used_for_sync = names
        .iter()
        .any(|name| snapshot::snapshot_sort_key(name).is_some());
    if !names.is_empty() && !used_for_sync {
        return Err(AppError::InvalidArgument(
            "请选择空文件夹，或之前已用于本应用同步的文件夹".to_string(),
        ));
    }
    fs::write(dir.join(SYNC_MARKER_FILE_NAME), MARKER_CONTENT)
        .map_err(|err| AppError::Sync(format!("写入同步标记失败: {err}")))
}

/// 能 canonicalize 就用真实路径，尚未创建时退回字面路径
fn normalized(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn is_within(child: &Path, parent: &Path) -> bool {
    normalized(child).starts_with(normalized(parent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::paths::resolve_paths;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sync-config-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn paths_for(root: &Path) -> ResolvedPaths {
        let app_dir = root.join("app");
        let user_dir = root.join("user");
        fs::create_dir_all(&app_dir).unwrap();
        resolve_paths(&app_dir, &user_dir).unwrap()
    }

    #[test]
    fn rejects_empty_remote_dir() {
        let dir = std::env::temp_dir();
        let user = dir.join("user-data-placeholder");
        let err = validate_remote_dir("   ", &dir, &user).unwrap_err();
        assert!(matches!(err, AppError::InvalidArgument(_)));
    }

    #[test]
    fn rejects_relative_remote_dir() {
        let dir = std::env::temp_dir();
        let user = dir.join("user-data-placeholder");
        assert!(validate_remote_dir("remote", &dir, &user).is_err());
    }

    #[test]
    fn rejects_root_dir() {
        let data = temp_dir("root-data");
        let user = temp_dir("root-user");
        let root = data.ancestors().last().unwrap().to_path_buf();
        let err = validate_remote_dir(&root.to_string_lossy(), &data, &user).unwrap_err();
        assert!(err.to_string().contains("根目录"));
        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&user).unwrap();
    }

    #[test]
    fn rejects_remote_dir_inside_app_dir() {
        let base = temp_dir("inside");
        let user = temp_dir("inside-user");
        let nested = base.join("remote");
        fs::create_dir_all(&nested).unwrap();
        assert!(validate_remote_dir(&nested.to_string_lossy(), &base, &user).is_err());
        fs::remove_dir_all(&base).unwrap();
        fs::remove_dir_all(&user).unwrap();
    }

    #[test]
    fn rejects_ancestor_of_app_dir() {
        let base = temp_dir("ancestor");
        let app = base.join("app");
        let user = temp_dir("ancestor-user");
        fs::create_dir_all(&app).unwrap();
        let err = validate_remote_dir(&base.to_string_lossy(), &app, &user).unwrap_err();
        assert!(err.to_string().contains("上级目录"));
        fs::remove_dir_all(&base).unwrap();
        fs::remove_dir_all(&user).unwrap();
    }

    #[test]
    fn rejects_remote_dir_inside_user_dir() {
        let app = temp_dir("user-inside-app");
        let user = temp_dir("user-inside");
        let nested = user.join("remote");
        fs::create_dir_all(&nested).unwrap();
        let err = validate_remote_dir(&nested.to_string_lossy(), &app, &user).unwrap_err();
        assert!(err.to_string().contains("用户数据目录"));
        fs::remove_dir_all(&app).unwrap();
        fs::remove_dir_all(&user).unwrap();
    }

    #[test]
    fn writes_marker_into_empty_dir() {
        let data = temp_dir("marker-data");
        let remote = temp_dir("marker-remote");

        let dto = set_remote_dir(&paths_for(&data), &remote.to_string_lossy()).unwrap();

        assert_eq!(dto.remote_data_dir, remote.to_string_lossy());
        assert!(has_marker(&remote));
        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn rejects_non_empty_dir_without_marker() {
        let data = temp_dir("nonempty-data");
        let remote = temp_dir("nonempty-remote");
        fs::write(remote.join("photo.jpg"), b"x").unwrap();

        let err = set_remote_dir(&paths_for(&data), &remote.to_string_lossy()).unwrap_err();

        assert!(err.to_string().contains("空文件夹"));
        assert!(!has_marker(&remote));
        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn adopts_dir_with_snapshots_but_no_marker() {
        let data = temp_dir("adopt-data");
        let remote = temp_dir("adopt-remote");
        fs::write(remote.join("app-20261207-181600+0800.db"), b"x").unwrap();
        fs::write(remote.join("settings.json"), b"{}").unwrap();

        assert!(set_remote_dir(&paths_for(&data), &remote.to_string_lossy()).is_ok());
        assert!(has_marker(&remote));
        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&remote).unwrap();
    }

    #[test]
    fn accepts_existing_sync_dir_with_marker() {
        let data = temp_dir("reuse-data");
        let remote = temp_dir("reuse-remote");
        fs::write(remote.join(SYNC_MARKER_FILE_NAME), b"").unwrap();
        fs::write(remote.join("app-20261201-100000+0800.db"), b"x").unwrap();

        assert!(set_remote_dir(&paths_for(&data), &remote.to_string_lossy()).is_ok());
        fs::remove_dir_all(&data).unwrap();
        fs::remove_dir_all(&remote).unwrap();
    }
}
