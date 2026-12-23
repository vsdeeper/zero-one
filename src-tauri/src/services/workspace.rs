//! 工作区登记：路径规范化、去重、包含关系校验、可用性与默认工作区。

use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::db::agent::{
    delete_workspace, get_workspace, insert_workspace, list_workspaces, touch_workspace,
    update_workspace_path, AgentDb, WorkspaceRow,
};
use crate::db::paths::ResolvedPaths;
use crate::dto::workspace::{WorkspaceDto, WorkspaceKind};
use crate::error::{AppError, AppResult};

pub const DEFAULT_WORKSPACE_NAME: &str = "默认工作区";
const KIND_DEFAULT: &str = "default";
const KIND_USER: &str = "user";

/// 工作区服务：登记写入 agent.db，变更串行执行以免并发登记绕过包含关系校验
pub struct WorkspaceService {
    db: AgentDb,
    paths: ResolvedPaths,
    guard: Mutex<()>,
    default_ready: Mutex<bool>,
}

impl WorkspaceService {
    pub fn new(paths: ResolvedPaths) -> Self {
        let target = crate::db::paths::DbTarget::File(paths.agent_db_path.clone());
        Self {
            db: AgentDb::new(target),
            paths,
            guard: Mutex::new(()),
            default_ready: Mutex::new(false),
        }
    }

    #[cfg(test)]
    pub fn db(&self) -> &AgentDb {
        &self.db
    }

    async fn pool(&self) -> AppResult<crate::db::DbPool> {
        let pool = self.db.get_pool().await?;
        let mut ready = self.default_ready.lock().await;
        if !*ready {
            self.ensure_default(&pool).await?;
            *ready = true;
        }
        Ok(pool)
    }

    /// 默认工作区目录由应用托管；登记在而目录丢失时重建空目录
    fn restore_default_dir(&self) -> AppResult<()> {
        if self.paths.default_workspace_dir.is_dir() {
            return Ok(());
        }
        fs::create_dir_all(&self.paths.default_workspace_dir).map_err(|err| {
            AppError::Config(format!(
                "创建默认工作区目录 {} 失败: {err}",
                self.paths.default_workspace_dir.display()
            ))
        })?;
        Ok(())
    }

    /// 首次启动创建默认工作区登记及其目录；登记已存在时若目录丢失则重建
    async fn ensure_default(&self, pool: &crate::db::DbPool) -> AppResult<()> {
        let rows = list_workspaces(pool).await?;
        if rows.iter().any(|row| row.kind == KIND_DEFAULT) {
            self.restore_default_dir()?;
            return Ok(());
        }
        self.restore_default_dir()?;
        let root = normalize_existing_dir(&self.paths.default_workspace_dir)?;
        let now = now_string();
        insert_workspace(
            pool,
            &WorkspaceRow {
                id: Uuid::new_v4().to_string(),
                name: DEFAULT_WORKSPACE_NAME.to_string(),
                root_path: path_to_string(&root),
                kind: KIND_DEFAULT.to_string(),
                settings: "{}".to_string(),
                created_at: now.clone(),
                last_opened_at: now,
            },
        )
        .await?;
        Ok(())
    }

    /// 列出工作区，并按根目录当前是否存在标记可用性
    pub async fn list(&self) -> AppResult<Vec<WorkspaceDto>> {
        let _guard = self.guard.lock().await;
        let pool = self.pool().await?;
        self.restore_default_dir()?;
        let rows = list_workspaces(&pool).await?;
        Ok(rows.iter().map(to_dto).collect())
    }

    /// 登记项目目录
    pub async fn add(&self, root_path: &str) -> AppResult<WorkspaceDto> {
        let _guard = self.guard.lock().await;
        let pool = self.pool().await?;
        let root = self.validate_candidate(root_path)?;
        let rows = list_workspaces(&pool).await?;
        check_conflicts(&root, &rows, None)?;
        let now = now_string();
        let row = WorkspaceRow {
            id: Uuid::new_v4().to_string(),
            name: directory_name(&root),
            root_path: path_to_string(&root),
            kind: KIND_USER.to_string(),
            settings: "{}".to_string(),
            created_at: now.clone(),
            last_opened_at: now,
        };
        insert_workspace(&pool, &row).await?;
        Ok(to_dto(&row))
    }

    /// 移除登记，不删除项目文件夹
    pub async fn remove(&self, id: &str) -> AppResult<()> {
        let _guard = self.guard.lock().await;
        let pool = self.pool().await?;
        let row = get_workspace(&pool, id.trim())
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if row.kind == KIND_DEFAULT {
            return Err(AppError::InvalidArgument("默认工作区不可移除".into()));
        }
        delete_workspace(&pool, &row.id).await?;
        Ok(())
    }

    /// 重新指定路径，登记 id 保留
    pub async fn relocate(&self, id: &str, root_path: &str) -> AppResult<WorkspaceDto> {
        let _guard = self.guard.lock().await;
        let pool = self.pool().await?;
        let row = get_workspace(&pool, id.trim())
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if row.kind == KIND_DEFAULT {
            return Err(AppError::InvalidArgument(
                "默认工作区不可重新指定路径".into(),
            ));
        }
        let root = self.validate_candidate(root_path)?;
        let rows = list_workspaces(&pool).await?;
        check_conflicts(&root, &rows, Some(&row.id))?;
        let name = directory_name(&root);
        let stored = path_to_string(&root);
        update_workspace_path(&pool, &row.id, &name, &stored).await?;
        let updated = get_workspace(&pool, &row.id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        Ok(to_dto(&updated))
    }

    /// 启动 agent 前确认工作区存在且根目录可用，返回规范化根目录
    pub async fn require_available(&self, id: &str) -> AppResult<PathBuf> {
        let pool = self.pool().await?;
        let id = id.trim();
        if id.is_empty() {
            return Err(AppError::InvalidArgument("工作区 id 不能为空".into()));
        }
        let row = get_workspace(&pool, id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if row.kind == KIND_DEFAULT {
            self.restore_default_dir()?;
        }
        let root = PathBuf::from(&row.root_path);
        if !root.is_dir() {
            return Err(AppError::InvalidArgument(format!(
                "工作区 {} 不可用，目录已被移动或删除，请重新指定路径",
                row.name
            )));
        }
        touch_workspace(&pool, &row.id, &now_string()).await?;
        normalize_existing_dir(&root)
    }

    /// 按根目录确认工作区已登记且可用，返回规范化根目录
    pub async fn require_available_root(&self, root_path: &str) -> AppResult<PathBuf> {
        let trimmed = root_path.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidArgument("工作区路径不能为空".into()));
        }
        let requested = PathBuf::from(trimmed);
        if !requested.is_absolute() {
            return Err(AppError::InvalidArgument("工作区路径必须是绝对路径".into()));
        }
        let pool = self.pool().await?;
        self.restore_default_dir()?;
        let rows = list_workspaces(&pool).await?;
        let requested = normalize_for_compare(&requested);
        let Some(row) = rows.iter().find(|row| {
            paths_equal(
                &requested,
                &normalize_for_compare(Path::new(&row.root_path)),
            )
        }) else {
            return Err(AppError::InvalidArgument("工作区不存在".into()));
        };
        if row.kind == KIND_DEFAULT {
            self.restore_default_dir()?;
        }
        let root = PathBuf::from(&row.root_path);
        if !root.is_dir() {
            return Err(AppError::InvalidArgument(format!(
                "工作区 {} 不可用，目录已被移动或删除，请重新指定路径",
                row.name
            )));
        }
        normalize_existing_dir(&root)
    }

    fn validate_candidate(&self, raw: &str) -> AppResult<PathBuf> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(AppError::InvalidArgument("请选择工作区目录".into()));
        }
        let path = PathBuf::from(trimmed);
        if !path.is_absolute() {
            return Err(AppError::InvalidArgument("请选择绝对路径".into()));
        }
        if !path.exists() {
            return Err(AppError::InvalidArgument("所选路径不存在".into()));
        }
        if !path.is_dir() {
            return Err(AppError::InvalidArgument("所选路径不是目录".into()));
        }
        let root = normalize_existing_dir(&path)?;
        if is_disk_root(&root) {
            return Err(AppError::InvalidArgument(
                "不能把磁盘根目录登记为工作区".into(),
            ));
        }
        let app_dir = normalize_for_compare(&self.paths.app_dir);
        if is_same_or_within(&root, &app_dir) {
            return Err(AppError::InvalidArgument(
                "不能登记应用数据目录本身或其子目录".into(),
            ));
        }
        Ok(root)
    }
}

fn now_string() -> String {
    Utc::now().to_rfc3339()
}

fn directory_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path_to_string(path))
}

fn to_dto(row: &WorkspaceRow) -> WorkspaceDto {
    WorkspaceDto {
        id: row.id.clone(),
        name: row.name.clone(),
        root_path: row.root_path.clone(),
        kind: if row.kind == KIND_DEFAULT {
            WorkspaceKind::Default
        } else {
            WorkspaceKind::User
        },
        available: Path::new(&row.root_path).is_dir(),
        created_at: row.created_at.clone(),
        last_opened_at: row.last_opened_at.clone(),
    }
}

fn check_conflicts(root: &Path, rows: &[WorkspaceRow], exclude_id: Option<&str>) -> AppResult<()> {
    for row in rows {
        if exclude_id == Some(row.id.as_str()) {
            continue;
        }
        let existing = normalize_for_compare(Path::new(&row.root_path));
        if paths_equal(root, &existing) {
            return Err(AppError::InvalidArgument(format!(
                "该目录已登记为工作区 {}",
                row.name
            )));
        }
        if is_same_or_within(root, &existing) || is_same_or_within(&existing, root) {
            return Err(AppError::InvalidArgument(format!(
                "该目录与已登记工作区 {} 存在包含关系",
                row.name
            )));
        }
    }
    Ok(())
}

/// 已存在路径的规范化：解析符号链接、去掉 Windows 扩展前缀、统一分隔符与盘符大小写
pub fn normalize_existing_dir(path: &Path) -> AppResult<PathBuf> {
    let canonical = fs::canonicalize(path).map_err(|err| {
        AppError::InvalidArgument(format!("无法解析路径 {}: {err}", path.display()))
    })?;
    Ok(clean_path(&canonical))
}

/// 路径可能已不存在时的比较形式：存在则解析符号链接，否则按字面路径清理
pub fn normalize_for_compare(path: &Path) -> PathBuf {
    match fs::canonicalize(path) {
        Ok(canonical) => clean_path(&canonical),
        Err(_) => clean_path(path),
    }
}

/// 去掉扩展长度前缀，并把 Windows 盘符改为大写；分隔符交给 Path 组件比较
pub fn clean_path(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    let stripped = if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = text.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        text.into_owned()
    };
    let mut chars: Vec<char> = stripped.chars().collect();
    if cfg!(windows) && chars.len() >= 2 && chars[1] == ':' && chars[0].is_ascii_alphabetic() {
        chars[0] = chars[0].to_ascii_uppercase();
    }
    let cleaned: String = chars.into_iter().collect();
    let mut result = PathBuf::new();
    for component in Path::new(&cleaned).components() {
        match component {
            Component::CurDir => {}
            other => result.push(other.as_os_str()),
        }
    }
    result
}

pub fn path_to_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn component_key(component: Component<'_>) -> String {
    let text = component.as_os_str().to_string_lossy().into_owned();
    if cfg!(windows) {
        text.to_lowercase()
    } else {
        text
    }
}

pub fn paths_equal(a: &Path, b: &Path) -> bool {
    let left: Vec<_> = a.components().map(component_key).collect();
    let right: Vec<_> = b.components().map(component_key).collect();
    left == right
}

/// child 是否等于 parent 或位于 parent 之内；按路径组件比较，避免前缀字符串误判
pub fn is_same_or_within(child: &Path, parent: &Path) -> bool {
    let child_parts: Vec<_> = child.components().map(component_key).collect();
    let parent_parts: Vec<_> = parent.components().map(component_key).collect();
    child_parts.len() >= parent_parts.len()
        && child_parts
            .iter()
            .zip(parent_parts.iter())
            .all(|(left, right)| left == right)
}

pub fn is_disk_root(path: &Path) -> bool {
    let mut components = path.components();
    match components.next() {
        Some(Component::Prefix(_)) => {
            matches!(components.next(), Some(Component::RootDir) | None)
                && components.next().is_none()
        }
        Some(Component::RootDir) => components.next().is_none(),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    struct Fixture {
        _app: TempDir,
        _projects: TempDir,
        app_dir: PathBuf,
        projects: PathBuf,
        service: WorkspaceService,
    }

    fn fixture() -> Fixture {
        let app = tempfile::tempdir().unwrap();
        let projects = tempfile::tempdir().unwrap();
        let paths = crate::db::paths::resolve_paths(app.path()).unwrap();
        let service = WorkspaceService::new(paths);
        Fixture {
            app_dir: app.path().to_path_buf(),
            projects: projects.path().to_path_buf(),
            _app: app,
            _projects: projects,
            service,
        }
    }

    fn mkdir(parent: &Path, name: &str) -> PathBuf {
        let path = parent.join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn creates_default_workspace_and_rejects_removal_and_relocation() {
        let fx = fixture();
        let list = fx.service.list().await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].kind, WorkspaceKind::Default);
        assert_eq!(list[0].name, DEFAULT_WORKSPACE_NAME);
        assert!(list[0].available);
        assert!(fx.app_dir.join("workspaces").join("default").is_dir());
        assert!(fx.app_dir.join("agent.db").is_file());
        assert!(!fx.app_dir.join("data").join("agent.db").exists());

        let err = fx.service.remove(&list[0].id).await.unwrap_err();
        assert!(err.to_string().contains("不可移除"));

        let other = mkdir(&fx.projects, "other");
        let err = fx
            .service
            .relocate(&list[0].id, &other.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("不可重新指定路径"));
    }

    #[tokio::test]
    async fn missing_default_workspace_dir_is_recreated() {
        let fx = fixture();
        let list = fx.service.list().await.unwrap();
        let default_id = list[0].id.clone();
        let dir = fx.app_dir.join("workspaces").join("default");
        fs::remove_dir_all(&dir).unwrap();
        assert!(!dir.is_dir());

        let restored = fx.service.list().await.unwrap();
        assert!(dir.is_dir());
        assert!(restored[0].available);
        assert!(fx.service.require_available(&default_id).await.is_ok());

        fs::remove_dir_all(&dir).unwrap();
        assert!(fx.service.require_available(&default_id).await.is_ok());
        assert!(dir.is_dir());
    }

    #[tokio::test]
    async fn rejects_missing_file_disk_root_and_app_data_paths() {
        let fx = fixture();
        let missing = fx.projects.join("missing");
        let err = fx
            .service
            .add(&missing.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("不存在"));

        let file = fx.projects.join("file.txt");
        fs::write(&file, "x").unwrap();
        let err = fx.service.add(&file.to_string_lossy()).await.unwrap_err();
        assert!(err.to_string().contains("不是目录"));

        let root = if cfg!(windows) {
            let prefix = fx.projects.to_string_lossy();
            format!("{}\\", &prefix[..2])
        } else {
            "/".to_string()
        };
        let err = fx.service.add(&root).await.unwrap_err();
        assert!(err.to_string().contains("磁盘根目录"));

        let err = fx
            .service
            .add(&fx.app_dir.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("应用数据目录"));

        let inside = mkdir(&fx.app_dir, "data-child");
        let err = fx.service.add(&inside.to_string_lossy()).await.unwrap_err();
        assert!(err.to_string().contains("应用数据目录"));

        let err = fx.service.add("relative/path").await.unwrap_err();
        assert!(err.to_string().contains("绝对路径"));
    }

    #[tokio::test]
    async fn rejects_duplicate_and_nested_registrations() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "project");
        let child = mkdir(&project, "child");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        assert_eq!(added.name, "project");

        let mut duplicate = project.to_string_lossy().replace('\\', "/");
        duplicate.push('/');
        if cfg!(windows) {
            duplicate = duplicate.to_lowercase();
        }
        let err = fx.service.add(&duplicate).await.unwrap_err();
        assert!(err.to_string().contains("已登记"));

        let err = fx.service.add(&child.to_string_lossy()).await.unwrap_err();
        assert!(err.to_string().contains("包含关系"));

        let err = fx
            .service
            .add(&fx.projects.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("包含关系"));

        let sibling = mkdir(&fx.projects, "project2");
        fx.service
            .add(&sibling.to_string_lossy())
            .await
            .expect("名称前缀相同的兄弟目录不应视为包含");

        // 默认工作区的上级目录包含默认工作区
        let err = fx
            .service
            .add(&fx.app_dir.parent().unwrap().to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("包含关系") || err.to_string().contains("磁盘根目录"));
    }

    #[tokio::test]
    async fn unavailable_after_delete_and_relocate_keeps_id() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "moved");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        fs::remove_dir_all(&project).unwrap();

        let list = fx.service.list().await.unwrap();
        let found = list.iter().find(|item| item.id == added.id).unwrap();
        assert!(!found.available);
        let err = fx.service.require_available(&added.id).await.unwrap_err();
        assert!(err.to_string().contains("不可用"));

        let replacement = mkdir(&fx.projects, "replacement");
        let relocated = fx
            .service
            .relocate(&added.id, &replacement.to_string_lossy())
            .await
            .unwrap();
        assert_eq!(relocated.id, added.id);
        assert_eq!(relocated.name, "replacement");
        assert!(relocated.available);
        assert!(fx.service.require_available(&added.id).await.is_ok());

        let other = mkdir(&fx.projects, "taken");
        fx.service.add(&other.to_string_lossy()).await.unwrap();
        let err = fx
            .service
            .relocate(&added.id, &other.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("已登记"));

        // 重新指定为自身当前路径允许
        fx.service
            .relocate(&added.id, &replacement.to_string_lossy())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn remove_keeps_project_folder_and_reopen_reads_registration() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "keep");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();

        fx.service.db().close().await;
        let reopened = WorkspaceService::new(crate::db::paths::resolve_paths(&fx.app_dir).unwrap());
        let list = reopened.list().await.unwrap();
        assert!(list
            .iter()
            .any(|item| item.id == added.id && item.name == "keep"));
        assert_eq!(
            list.iter()
                .filter(|item| item.kind == WorkspaceKind::Default)
                .count(),
            1
        );

        reopened.remove(&added.id).await.unwrap();
        assert!(project.is_dir());
        assert!(!reopened
            .list()
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == added.id));
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_drive_letter_case_is_normalized() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "CaseDir");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        let drive = &added.root_path[..1];
        assert_eq!(drive, drive.to_uppercase());
        assert!(!added.root_path.starts_with(r"\\?\"));

        let lower = added.root_path.to_lowercase();
        let err = fx.service.add(&lower).await.unwrap_err();
        assert!(err.to_string().contains("已登记"));
    }
}
