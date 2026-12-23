use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{AppError, AppResult};

/// 主库文件名
pub const DB_FILE_NAME: &str = "app.db";
/// pull 换库前的本地库备份，回滚用
pub const DB_BACKUP_FILE_NAME: &str = "app.db.bak";
/// pull 换库时的临时文件
pub const DB_PARTIAL_FILE_NAME: &str = "app.db.partial";
/// push 时用 VACUUM INTO 在本地生成的一致性快照，复制到云盘后删除
pub const DB_SNAPSHOT_TMP_FILE_NAME: &str = "app.db.snapshot";
/// 同步数据文件名（云盘目录配置 + 最近同步状态），放在应用数据根，不参与镜像
pub const SYNC_FILE_NAME: &str = "sync.json";
/// 前端设置文件名（plugin-store），属于本机偏好，放在应用数据根
pub const SETTINGS_FILE_NAME: &str = "settings.json";
/// 云盘同步目录标记：只有带标记的目录才允许镜像，防止误选目录后被镜像删除
pub const SYNC_MARKER_FILE_NAME: &str = ".app-sync";
/// 可同步工作区目录名：库与使用中产生的资源放这里，镜像只针对该目录
pub const SYNCABLE_DIR_NAME: &str = "data";
/// 本机 agent 库文件名，放在应用数据根，不参与同步
pub const AGENT_DB_FILE_NAME: &str = "agent.db";
/// 默认工作区所在的目录名，位于应用数据根下
pub const WORKSPACES_DIR_NAME: &str = "workspaces";
/// 默认工作区目录名
pub const DEFAULT_WORKSPACE_DIR_NAME: &str = "default";

/// 数据库目标：文件库；测试额外提供内存库
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbTarget {
    File(PathBuf),
    #[cfg(test)]
    Memory,
}

impl DbTarget {
    pub fn file_path(&self) -> Option<&Path> {
        match self {
            DbTarget::File(path) => Some(path),
            #[cfg(test)]
            DbTarget::Memory => None,
        }
    }
}

/// 解析后的路径集合
#[derive(Debug, Clone)]
pub struct ResolvedPaths {
    /// 应用数据根：settings.json、sync.json、窗口状态等本机私有文件
    pub app_dir: PathBuf,
    /// 可同步工作区（`app_dir/data`）：主库与资源文件
    pub data_dir: PathBuf,
    pub target: DbTarget,
    /// 同步状态文件，固定在应用数据根
    pub sync_path: PathBuf,
    /// 本机 agent 库，与 settings.json 同级
    pub agent_db_path: PathBuf,
    /// 默认工作区根目录：`<应用数据根>/workspaces/default/`
    pub default_workspace_dir: PathBuf,
}

/// 解析路径：库在 `<应用数据根>/data/app.db`，本机设置与 sync.json 在应用数据根。
pub fn resolve_paths(base_dir: &Path) -> AppResult<ResolvedPaths> {
    let app_dir = base_dir.to_path_buf();
    let data_dir = app_dir.join(SYNCABLE_DIR_NAME);
    fs::create_dir_all(&data_dir).map_err(|err| {
        AppError::Config(format!(
            "创建可同步数据目录 {} 失败: {err}",
            data_dir.display()
        ))
    })?;
    Ok(ResolvedPaths {
        target: DbTarget::File(data_dir.join(DB_FILE_NAME)),
        sync_path: app_dir.join(SYNC_FILE_NAME),
        agent_db_path: app_dir.join(AGENT_DB_FILE_NAME),
        default_workspace_dir: app_dir
            .join(WORKSPACES_DIR_NAME)
            .join(DEFAULT_WORKSPACE_DIR_NAME),
        app_dir,
        data_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_under_syncable_subdir() {
        let base = std::env::temp_dir().join(format!("paths-test-{}", std::process::id()));
        let paths = resolve_paths(&base).unwrap();

        assert_eq!(paths.app_dir, base);
        assert_eq!(paths.data_dir, base.join(SYNCABLE_DIR_NAME));
        assert!(paths.data_dir.is_dir());
        assert_eq!(
            paths.target,
            DbTarget::File(base.join(SYNCABLE_DIR_NAME).join(DB_FILE_NAME))
        );
        assert_eq!(paths.sync_path, base.join(SYNC_FILE_NAME));
        assert_eq!(paths.agent_db_path, base.join(AGENT_DB_FILE_NAME));
        assert_eq!(
            paths.default_workspace_dir,
            base.join(WORKSPACES_DIR_NAME)
                .join(DEFAULT_WORKSPACE_DIR_NAME)
        );
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn file_path_only_exists_for_file_target() {
        let path = PathBuf::from("app.db");
        assert_eq!(
            DbTarget::File(path.clone()).file_path(),
            Some(path.as_path())
        );
        assert_eq!(DbTarget::Memory.file_path(), None);
    }

    /// 应用数据根路径被同名文件占用时无法建 data/，应返回配置错误而不是 panic
    #[test]
    fn resolve_fails_when_base_is_a_file() {
        let base = std::env::temp_dir().join(format!("paths-file-base-{}", std::process::id()));
        fs::write(&base, b"not a dir").unwrap();

        let err = resolve_paths(&base).unwrap_err();

        assert!(matches!(err, AppError::Config(_)));
        assert!(err.to_string().contains("创建可同步数据目录"));
        let _ = fs::remove_file(&base);
    }
}
