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
/// 对话资源目录名，位于可同步的 data/ 下
pub const ASSETS_DIR_NAME: &str = "assets";
/// 用户数据根目录名，位于家目录下
pub const USER_DATA_DIR_NAME: &str = ".zeroone";
/// 默认工作区所在的目录名，位于用户数据根下
pub const WORKSPACES_DIR_NAME: &str = "workspaces";
/// 本机计划正文目录，不参与同步。
pub const PLANS_DIR_NAME: &str = "plans";
/// 默认工作区目录名
pub const DEFAULT_WORKSPACE_DIR_NAME: &str = "default";
/// 用户工作区本机路径映射，放在应用数据根，不参与同步
pub const WORKSPACES_FILE_NAME: &str = "workspaces.json";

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
    /// 应用数据根：settings.json、sync.json、workspaces.json、窗口状态等本机私有文件
    pub app_dir: PathBuf,
    /// 用户数据根：家目录下的 `.zeroone`
    pub user_dir: PathBuf,
    /// 可同步工作区（`user_dir/data`）：主库与资源文件
    pub data_dir: PathBuf,
    /// 对话资源目录：`user_dir/data/assets`
    pub assets_dir: PathBuf,
    pub target: DbTarget,
    /// 同步状态文件，固定在应用数据根
    pub sync_path: PathBuf,
    /// 用户工作区本机路径映射，固定在应用数据根
    pub workspaces_path: PathBuf,
    /// 默认工作区根目录：`<用户数据根>/workspaces/default/`
    pub default_workspace_dir: PathBuf,
    /// 本机计划正文：`<用户数据根>/plans/`
    pub plans_dir: PathBuf,
}

fn create_dir(path: &Path, label: &str) -> AppResult<()> {
    fs::create_dir_all(path)
        .map_err(|err| AppError::Config(format!("创建{label} {} 失败: {err}", path.display())))
}

/// 解析路径：库在 `<用户数据根>/data/app.db`，本机设置、sync.json 与 workspaces.json 在应用数据根。
pub fn resolve_paths(app_dir: &Path, user_dir: &Path) -> AppResult<ResolvedPaths> {
    let app_dir = app_dir.to_path_buf();
    let user_dir = user_dir.to_path_buf();
    create_dir(&app_dir, "应用数据目录")?;
    create_dir(&user_dir, "用户数据目录")?;
    let data_dir = user_dir.join(SYNCABLE_DIR_NAME);
    create_dir(&data_dir, "可同步数据目录")?;
    let assets_dir = data_dir.join(ASSETS_DIR_NAME);
    create_dir(&assets_dir, "对话资源目录")?;
    let default_workspace_dir = user_dir
        .join(WORKSPACES_DIR_NAME)
        .join(DEFAULT_WORKSPACE_DIR_NAME);
    create_dir(&default_workspace_dir, "默认工作区目录")?;
    let plans_dir = user_dir.join(PLANS_DIR_NAME);
    Ok(ResolvedPaths {
        target: DbTarget::File(data_dir.join(DB_FILE_NAME)),
        sync_path: app_dir.join(SYNC_FILE_NAME),
        workspaces_path: app_dir.join(WORKSPACES_FILE_NAME),
        assets_dir,
        default_workspace_dir,
        plans_dir,
        data_dir,
        app_dir,
        user_dir,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_pair(tag: &str) -> (PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!("paths-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        (root.join("app"), root.join("user"))
    }

    #[test]
    fn resolves_user_data_under_user_dir() {
        let (app_dir, user_dir) = temp_pair("ok");
        let paths = resolve_paths(&app_dir, &user_dir).unwrap();

        assert_eq!(paths.app_dir, app_dir);
        assert_eq!(paths.user_dir, user_dir);
        assert_eq!(paths.data_dir, user_dir.join(SYNCABLE_DIR_NAME));
        assert_eq!(
            paths.assets_dir,
            user_dir.join(SYNCABLE_DIR_NAME).join(ASSETS_DIR_NAME)
        );
        assert!(paths.data_dir.is_dir());
        assert!(paths.assets_dir.is_dir());
        assert_eq!(paths.plans_dir, user_dir.join(PLANS_DIR_NAME));
        assert!(!paths.data_dir.join(PLANS_DIR_NAME).exists());
        assert!(!app_dir.join(SYNCABLE_DIR_NAME).join(DB_FILE_NAME).exists());
        assert_eq!(
            paths.target,
            DbTarget::File(user_dir.join(SYNCABLE_DIR_NAME).join(DB_FILE_NAME))
        );
        assert_eq!(paths.sync_path, app_dir.join(SYNC_FILE_NAME));
        assert_eq!(paths.workspaces_path, app_dir.join(WORKSPACES_FILE_NAME));
        assert_eq!(
            paths.default_workspace_dir,
            user_dir
                .join(WORKSPACES_DIR_NAME)
                .join(DEFAULT_WORKSPACE_DIR_NAME)
        );
        assert!(paths.default_workspace_dir.is_dir());
        let _ = fs::remove_dir_all(app_dir.parent().unwrap());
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

    /// 用户数据根路径被同名文件占用时无法建 data/，应返回配置错误而不是 panic
    #[test]
    fn resolve_fails_when_user_dir_is_a_file() {
        let (app_dir, user_dir) = temp_pair("file-user");
        fs::create_dir_all(&app_dir).unwrap();
        fs::write(&user_dir, b"not a dir").unwrap();

        let err = resolve_paths(&app_dir, &user_dir).unwrap_err();

        assert!(matches!(err, AppError::Config(_)));
        assert!(
            err.to_string().contains("创建用户数据目录")
                || err.to_string().contains("创建可同步数据目录")
        );
        let _ = fs::remove_dir_all(app_dir.parent().unwrap());
        let _ = fs::remove_file(&user_dir);
    }
}
