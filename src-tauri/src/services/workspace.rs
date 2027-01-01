//! 工作区登记：路径规范化、去重、包含关系校验、可用性与默认工作区。

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::db::manager::DbManager;
use crate::db::paths::ResolvedPaths;
use crate::db::workspaces::{
    delete_workspace, delete_workspace_on, get_workspace, insert_workspace, list_workspaces,
    set_workspace_archived, touch_workspace, update_workspace_name, WorkspaceRow,
};
use crate::dto::workspace::{WorkspaceDto, WorkspaceKind};
use crate::error::{AppError, AppResult};

pub const CHAT_WORKSPACE_NAME: &str = "聊天";
pub const CHAT_WORKSPACE_ID: &str = "chat";
const KIND_CHAT: &str = "chat";
const KIND_USER: &str = "user";

/// 用户工作区 id 到本机路径的映射，只由本服务写入
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct WorkspacePathMap {
    #[serde(default)]
    paths: HashMap<String, String>,
}

/// 移除工作区前准备好的登记与路径映射，供会话删除与登记删除放进同一事务
pub(crate) struct WorkspaceRemovePrep {
    pub row: WorkspaceRow,
    original: WorkspacePathMap,
    next: WorkspacePathMap,
    had_path: bool,
}

/// 工作区服务：登记写入主库，本机路径写入 workspaces.json，变更串行执行以免并发登记绕过包含关系校验
pub struct WorkspaceService {
    db: DbManager,
    paths: ResolvedPaths,
    guard: Mutex<()>,
    default_ready: Mutex<bool>,
}

impl WorkspaceService {
    pub fn new(db: DbManager, paths: ResolvedPaths) -> Self {
        Self {
            db,
            paths,
            guard: Mutex::new(()),
            default_ready: Mutex::new(false),
        }
    }

    /// 计划正文与工作区记录共用用户数据根，但位于不同目录。
    pub fn plans_dir(&self) -> &Path {
        &self.paths.plans_dir
    }

    #[cfg(test)]
    pub fn db(&self) -> &DbManager {
        &self.db
    }

    async fn pool(&self) -> AppResult<crate::db::DbPool> {
        let pool = self.db.get_pool_or_connect().await?;
        let mut ready = self.default_ready.lock().await;
        if !*ready {
            self.ensure_default(&pool).await?;
            *ready = true;
        }
        Ok(pool)
    }

    /// 拉取换库期间拒绝会碰库的工作区操作
    fn reject_if_swapping(&self) -> AppResult<()> {
        if self.db.is_swapping() {
            return Err(AppError::Sync(
                crate::db::manager::SWAP_IN_PROGRESS_MESSAGE.to_string(),
            ));
        }
        Ok(())
    }

    /// 是否正在拉取换库；对话启动用来拒绝新的一轮
    pub fn is_replacing(&self) -> bool {
        self.db.is_swapping()
    }

    /// 拉取换库后重新确保默认工作区登记与目录。
    /// 调用方须已持有工作区锁，避免与列表/登记交错
    pub async fn reset_after_pull(&self) -> AppResult<()> {
        self.invalidate_default_ready().await;
        self.pool().await?;
        Ok(())
    }

    /// 主库已替换但尚未补登记时清掉就绪标记，下次连库会重新确保默认工作区
    pub async fn invalidate_default_ready(&self) {
        *self.default_ready.lock().await = false;
    }

    /// 拉取换库期间独占工作区操作，等正在进行的列表与登记结束后再关池
    pub async fn lock_exclusive(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.guard.lock().await
    }

    /// 默认工作区目录由应用托管；登记在而目录丢失时重建空目录
    fn restore_default_dir(&self) -> AppResult<()> {
        if self.paths.chat_workspace_dir.is_dir() {
            return Ok(());
        }
        fs::create_dir_all(&self.paths.chat_workspace_dir).map_err(|err| {
            AppError::Config(format!(
                "创建聊天目录 {} 失败: {err}",
                self.paths.chat_workspace_dir.display()
            ))
        })?;
        Ok(())
    }

    /// 首次启动创建默认工作区登记及其目录；登记已存在时若目录丢失则重建
    async fn ensure_default(&self, pool: &crate::db::DbPool) -> AppResult<()> {
        let rows = list_workspaces(pool).await?;
        if let Some(row) = rows.iter().find(|row| row.kind == KIND_CHAT) {
            self.restore_default_dir()?;
            // 默认工作区名称由应用管理，已有登记跟上当前展示名
            if row.name != CHAT_WORKSPACE_NAME {
                update_workspace_name(pool, &row.id, CHAT_WORKSPACE_NAME).await?;
            }
            return Ok(());
        }
        self.restore_default_dir()?;
        let now = now_millis();
        insert_workspace(
            pool,
            &WorkspaceRow {
                id: CHAT_WORKSPACE_ID.to_string(),
                name: CHAT_WORKSPACE_NAME.to_string(),
                kind: KIND_CHAT.to_string(),
                settings: "{}".to_string(),
                archived: 0,
                created_at: now,
                last_opened_at: now,
            },
        )
        .await?;
        Ok(())
    }

    /// 读取本机路径映射。文件不存在视为空映射；读失败或 JSON 不合法返回错误，避免随后写回空文件
    fn load_paths(&self) -> AppResult<WorkspacePathMap> {
        let path = &self.paths.workspaces_path;
        match fs::read_to_string(path) {
            Ok(raw) => serde_json::from_str(&raw).map_err(|err| {
                AppError::Config(format!("workspaces.json 解析失败，已保留原文件: {err}"))
            }),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                Ok(WorkspacePathMap::default())
            }
            Err(err) => Err(AppError::Config(format!(
                "读取 {} 失败: {err}",
                path.display()
            ))),
        }
    }

    fn save_paths(&self, map: &WorkspacePathMap) -> AppResult<()> {
        let raw = serde_json::to_string_pretty(map)
            .map_err(|err| AppError::Config(format!("序列化 workspaces.json 失败: {err}")))?;
        if let Some(parent) = self.paths.workspaces_path.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                AppError::Config(format!("创建应用数据目录 {} 失败: {err}", parent.display()))
            })?;
        }
        let tmp = self.paths.workspaces_path.with_extension("json.tmp");
        fs::write(&tmp, raw)
            .map_err(|err| AppError::Config(format!("写入 workspaces.json 临时文件失败: {err}")))?;
        if let Err(err) = fs::rename(&tmp, &self.paths.workspaces_path) {
            let _ = fs::remove_file(&tmp);
            return Err(AppError::Config(format!(
                "写入 {} 失败: {err}",
                self.paths.workspaces_path.display()
            )));
        }
        Ok(())
    }

    fn mapped_root(&self, row: &WorkspaceRow, map: &WorkspacePathMap) -> Option<PathBuf> {
        if row.kind == KIND_CHAT {
            return Some(self.paths.chat_workspace_dir.clone());
        }
        map.paths.get(&row.id).map(PathBuf::from)
    }

    fn local_roots(
        &self,
        rows: &[WorkspaceRow],
        map: &WorkspacePathMap,
    ) -> Vec<(String, String, PathBuf)> {
        rows.iter()
            .filter_map(|row| {
                self.mapped_root(row, map)
                    .map(|root| (row.id.clone(), row.name.clone(), root))
            })
            .collect()
    }

    /// 列出工作区，并按根目录当前是否存在标记可用性
    pub async fn list(&self) -> AppResult<Vec<WorkspaceDto>> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        self.restore_default_dir()?;
        let rows = list_workspaces(&pool).await?;
        let map = self.load_paths()?;
        Ok(rows
            .iter()
            .filter(|row| row.archived == 0)
            .map(|row| self.to_dto(row, &map))
            .collect())
    }

    /// 登记项目目录
    pub async fn add(&self, root_path: &str) -> AppResult<WorkspaceDto> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let root = self.validate_candidate(root_path)?;
        let rows = list_workspaces(&pool).await?;
        let mut map = self.load_paths()?;
        if let Some(archived) = self.archived_match(&root, &rows, &map) {
            return self.unarchive_row(&pool, archived, &map).await;
        }
        self.check_conflicts(&root, &rows, &map, None)?;
        let now = now_millis();
        let row = WorkspaceRow {
            id: Uuid::new_v4().to_string(),
            name: directory_name(&root),
            kind: KIND_USER.to_string(),
            settings: "{}".to_string(),
            archived: 0,
            created_at: now,
            last_opened_at: now,
        };
        self.reject_if_swapping()?;
        insert_workspace(&pool, &row).await?;
        map.paths.insert(row.id.clone(), path_to_string(&root));
        if let Err(err) = self.save_paths(&map) {
            let _ = delete_workspace(&pool, &row.id).await;
            return Err(err);
        }
        Ok(self.to_dto(&row, &map))
    }

    /// 归档工作区：保留登记、路径、对话与计划，只从列表中隐藏
    pub async fn archive(&self, id: &str) -> AppResult<()> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let row = get_workspace(&pool, id.trim())
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if row.kind == KIND_CHAT {
            return Err(AppError::InvalidArgument("聊天不能归档".into()));
        }
        if row.archived != 0 {
            return Ok(());
        }
        self.reject_if_swapping()?;
        set_workspace_archived(&pool, &row.id, true).await?;
        Ok(())
    }

    /// 移除登记，不删除项目文件夹
    pub async fn remove(&self, id: &str) -> AppResult<()> {
        let (_guard, prep) = self.prepare_remove(id).await?;
        let pool = self.pool().await?;
        delete_workspace(&pool, &prep.row.id).await?;
        if prep.had_path {
            if let Err(err) = self.save_paths(&prep.next) {
                let _ = insert_workspace(&pool, &prep.row).await;
                return Err(err);
            }
        }
        Ok(())
    }

    /// 校验可否移除并准备路径映射，调用方持有返回的锁直到登记删除结束
    pub(crate) async fn prepare_remove(
        &self,
        id: &str,
    ) -> AppResult<(tokio::sync::MutexGuard<'_, ()>, WorkspaceRemovePrep)> {
        self.reject_if_swapping()?;
        let guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let row = get_workspace(&pool, id.trim())
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if row.kind == KIND_CHAT {
            return Err(AppError::InvalidArgument("聊天不能删除".into()));
        }
        let original = self.load_paths()?;
        self.reject_if_swapping()?;
        let mut next = WorkspacePathMap {
            paths: original.paths.clone(),
        };
        let had_path = next.paths.remove(&row.id).is_some();
        Ok((
            guard,
            WorkspaceRemovePrep {
                row,
                original,
                next,
                had_path,
            },
        ))
    }

    /// 在事务内删除工作区登记
    pub(crate) async fn delete_registration_on(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
        id: &str,
    ) -> AppResult<()> {
        delete_workspace_on(&mut **tx, id).await?;
        Ok(())
    }

    /// 写回移除后的路径映射；失败时调用方应回滚数据库事务
    pub(crate) fn save_remove_paths(&self, prep: &WorkspaceRemovePrep) -> AppResult<()> {
        if prep.had_path {
            self.save_paths(&prep.next)?;
        }
        Ok(())
    }

    /// 登记删除未提交时把路径映射恢复成移除前
    pub(crate) fn restore_remove_paths(&self, prep: &WorkspaceRemovePrep) -> AppResult<()> {
        if prep.had_path {
            self.save_paths(&prep.original)?;
        }
        Ok(())
    }

    /// 重新指定路径，登记 id 保留
    pub async fn relocate(&self, id: &str, root_path: &str) -> AppResult<WorkspaceDto> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let row = get_workspace(&pool, id.trim())
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if row.kind == KIND_CHAT {
            return Err(AppError::InvalidArgument("聊天不能重新指定路径".into()));
        }
        Self::reject_if_archived(&row)?;
        let root = self.validate_candidate(root_path)?;
        let rows = list_workspaces(&pool).await?;
        let mut map = self.load_paths()?;
        self.check_conflicts(&root, &rows, &map, Some(&row.id))?;
        let name = directory_name(&root);
        self.reject_if_swapping()?;
        update_workspace_name(&pool, &row.id, &name).await?;
        map.paths.insert(row.id.clone(), path_to_string(&root));
        if let Err(err) = self.save_paths(&map) {
            let _ = update_workspace_name(&pool, &row.id, &row.name).await;
            return Err(err);
        }
        let updated = get_workspace(&pool, &row.id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        Ok(self.to_dto(&updated, &map))
    }

    /// 确认工作区已登记；不可用时仍允许打开以查看历史
    pub async fn require_registered(&self, id: &str) -> AppResult<String> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let id = id.trim();
        if id.is_empty() {
            return Err(AppError::InvalidArgument("工作区 id 不能为空".into()));
        }
        let row = get_workspace(&pool, id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        Self::reject_if_archived(&row)?;
        Ok(id.to_string())
    }

    /// 记录工作区最近打开时间；查看不可用工作区的历史时也会更新
    pub async fn mark_opened(&self, id: &str) -> AppResult<()> {
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        touch_workspace(&pool, id, now_millis()).await?;
        Ok(())
    }

    /// 读取可用工作区根目录，不更新最近打开时间。目录不可用时返回 None。
    pub async fn available_root(&self, id: &str) -> AppResult<Option<PathBuf>> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let map = self.load_paths()?;
        let id = id.trim();
        if id.is_empty() {
            return Err(AppError::InvalidArgument("工作区 id 不能为空".into()));
        }
        let row = get_workspace(&pool, id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        Self::reject_if_archived(&row)?;
        if row.kind == KIND_CHAT {
            self.restore_default_dir()?;
        }
        let Some(root) = self.mapped_root(&row, &map) else {
            return Ok(None);
        };
        if !root.is_dir() {
            return Ok(None);
        }
        Ok(Some(normalize_existing_dir(&root)?))
    }

    /// 启动 agent 前确认工作区存在且根目录可用，返回规范化根目录
    pub async fn require_available(&self, id: &str) -> AppResult<PathBuf> {
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        let map = self.load_paths()?;
        let id = id.trim();
        if id.is_empty() {
            return Err(AppError::InvalidArgument("工作区 id 不能为空".into()));
        }
        let row = get_workspace(&pool, id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        Self::reject_if_archived(&row)?;
        if row.kind == KIND_CHAT {
            self.restore_default_dir()?;
        }
        let Some(root) = self.mapped_root(&row, &map) else {
            return Err(AppError::InvalidArgument(Self::unavailable_message(
                &row, true,
            )));
        };
        if !root.is_dir() {
            return Err(AppError::InvalidArgument(Self::unavailable_message(
                &row, false,
            )));
        }
        touch_workspace(&pool, &row.id, now_millis()).await?;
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
        self.reject_if_swapping()?;
        let _guard = self.guard.lock().await;
        self.reject_if_swapping()?;
        let pool = self.pool().await?;
        self.restore_default_dir()?;
        let rows = list_workspaces(&pool).await?;
        let map = self.load_paths()?;
        let requested = normalize_for_compare(&requested);
        let Some(row) = rows.iter().find(|row| {
            self.mapped_root(row, &map)
                .map(|root| paths_equal(&requested, &normalize_for_compare(&root)))
                .unwrap_or(false)
        }) else {
            return Err(AppError::InvalidArgument("工作区不存在".into()));
        };
        Self::reject_if_archived(row)?;
        if row.kind == KIND_CHAT {
            self.restore_default_dir()?;
        }
        let root = self
            .mapped_root(row, &map)
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        if !root.is_dir() {
            return Err(AppError::InvalidArgument(Self::unavailable_message(
                row, false,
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
        let user_dir = normalize_for_compare(&self.paths.user_dir);
        if is_same_or_within(&root, &user_dir) {
            return Err(AppError::InvalidArgument(
                "不能登记用户数据目录本身或其子目录".into(),
            ));
        }
        Ok(root)
    }

    fn check_conflicts(
        &self,
        root: &Path,
        rows: &[WorkspaceRow],
        map: &WorkspacePathMap,
        exclude_id: Option<&str>,
    ) -> AppResult<()> {
        for (id, name, existing_root) in self.local_roots(rows, map) {
            if exclude_id == Some(id.as_str()) {
                continue;
            }
            let existing = normalize_for_compare(&existing_root);
            if paths_equal(root, &existing) {
                let message = if id == CHAT_WORKSPACE_ID {
                    "这个目录已经是聊天的目录，请换一个目录".to_string()
                } else {
                    format!("这个目录已经是工作区 {name}，请换一个目录")
                };
                return Err(AppError::InvalidArgument(message));
            }
            if is_same_or_within(root, &existing) || is_same_or_within(&existing, root) {
                let message = if id == CHAT_WORKSPACE_ID {
                    "这个目录和聊天的目录有重叠，请换一个目录".to_string()
                } else {
                    format!("这个目录和工作区 {name} 有重叠，请换一个目录")
                };
                return Err(AppError::InvalidArgument(message));
            }
        }
        Ok(())
    }

    fn archived_match<'a>(
        &self,
        root: &Path,
        rows: &'a [WorkspaceRow],
        map: &WorkspacePathMap,
    ) -> Option<&'a WorkspaceRow> {
        let requested = normalize_for_compare(root);
        rows.iter().find(|row| {
            row.kind == KIND_USER
                && row.archived != 0
                && self
                    .mapped_root(row, map)
                    .map(|mapped| paths_equal(&requested, &normalize_for_compare(&mapped)))
                    .unwrap_or(false)
        })
    }

    async fn unarchive_row(
        &self,
        pool: &crate::db::DbPool,
        row: &WorkspaceRow,
        map: &WorkspacePathMap,
    ) -> AppResult<WorkspaceDto> {
        self.reject_if_swapping()?;
        set_workspace_archived(pool, &row.id, false).await?;
        let restored = get_workspace(pool, &row.id)
            .await?
            .ok_or_else(|| AppError::InvalidArgument("工作区不存在".into()))?;
        Ok(self.to_dto(&restored, map))
    }

    fn reject_if_archived(row: &WorkspaceRow) -> AppResult<()> {
        if row.archived != 0 {
            return Err(AppError::InvalidArgument("工作区已归档".into()));
        }
        Ok(())
    }

    /// 工作区根目录不可用时的提示；聊天不能重新指定路径，只说明目录不可用
    fn unavailable_message(row: &WorkspaceRow, missing_path: bool) -> String {
        if row.kind == KIND_CHAT {
            return "聊天目录不可用，请稍后重试".into();
        }
        if missing_path {
            format!(
                "工作区 {} 不可用，尚未指定本机路径，请重新指定路径",
                row.name
            )
        } else {
            format!(
                "工作区 {} 不可用，目录已被移动或删除，请重新指定路径",
                row.name
            )
        }
    }

    fn to_dto(&self, row: &WorkspaceRow, map: &WorkspacePathMap) -> WorkspaceDto {
        let root = self.mapped_root(row, map);
        let available = root.as_ref().is_some_and(|path| path.is_dir());
        WorkspaceDto {
            id: row.id.clone(),
            name: row.name.clone(),
            root_path: root
                .as_ref()
                .map(|path| path_to_string(path))
                .unwrap_or_default(),
            kind: if row.kind == KIND_CHAT {
                WorkspaceKind::Chat
            } else {
                WorkspaceKind::User
            },
            available,
            created_at: row.created_at,
            last_opened_at: row.last_opened_at,
        }
    }
}

fn now_millis() -> i64 {
    Utc::now().timestamp_millis()
}

fn directory_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| path_to_string(path))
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
    use crate::db::manager::DbManager;
    use tempfile::TempDir;

    struct Fixture {
        _root: TempDir,
        _projects: TempDir,
        app_dir: PathBuf,
        user_dir: PathBuf,
        projects: PathBuf,
        paths: ResolvedPaths,
        service: WorkspaceService,
    }

    fn fixture() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        let projects = tempfile::tempdir().unwrap();
        let app_dir = root.path().join("app");
        let user_dir = root.path().join("user");
        fs::create_dir_all(&app_dir).unwrap();
        let paths = crate::db::paths::resolve_paths(&app_dir, &user_dir).unwrap();
        let db = DbManager::new(paths.target.clone());
        let service = WorkspaceService::new(db, paths.clone());
        Fixture {
            app_dir,
            user_dir,
            projects: projects.path().to_path_buf(),
            paths,
            _root: root,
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
        assert_eq!(list[0].id, CHAT_WORKSPACE_ID);
        assert_eq!(list[0].kind, WorkspaceKind::Chat);
        assert_eq!(list[0].name, CHAT_WORKSPACE_NAME);
        assert!(list[0].available);
        assert!(fx.user_dir.join("workspaces").join("chat").is_dir());
        assert!(fx.user_dir.join("data").join("app.db").is_file());
        assert!(fx.user_dir.join("data").join("assets").is_dir());
        assert!(!fx.app_dir.join("app.db").exists());
        assert!(!fx.app_dir.join("agent.db").exists());

        let pool = fx.service.db().get_pool().await.unwrap();
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info('workspaces')")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(!columns.iter().any(|name| name == "root_path"));

        let err = fx.service.remove(&list[0].id).await.unwrap_err();
        assert!(err.to_string().contains("不能删除"));

        let other = mkdir(&fx.projects, "other");
        let err = fx
            .service
            .relocate(&list[0].id, &other.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("不能重新指定路径"));
    }

    #[tokio::test]
    async fn renames_existing_default_workspace_to_current_name() {
        let fx = fixture();
        fx.service.list().await.unwrap();
        let pool = fx.service.db().get_pool().await.unwrap();
        update_workspace_name(&pool, CHAT_WORKSPACE_ID, "默认工作区")
            .await
            .unwrap();
        fx.service.invalidate_default_ready().await;
        let list = fx.service.list().await.unwrap();
        assert_eq!(list[0].name, CHAT_WORKSPACE_NAME);
    }

    #[tokio::test]
    async fn missing_chat_workspace_dir_is_recreated() {
        let fx = fixture();
        let list = fx.service.list().await.unwrap();
        let default_id = list[0].id.clone();
        let dir = fx.user_dir.join("workspaces").join("chat");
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
    async fn rejects_missing_file_disk_root_and_data_root_paths() {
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

        let err = fx
            .service
            .add(&fx.user_dir.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("用户数据目录"));

        let err = fx
            .service
            .add(&fx.paths.chat_workspace_dir.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("用户数据目录"));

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
        assert!(err.to_string().contains("已经是工作区"));

        let err = fx.service.add(&child.to_string_lossy()).await.unwrap_err();
        assert!(err.to_string().contains("有重叠"));

        let err = fx
            .service
            .add(&fx.projects.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("有重叠"));

        let sibling = mkdir(&fx.projects, "project2");
        fx.service
            .add(&sibling.to_string_lossy())
            .await
            .expect("名称前缀相同的兄弟目录不应视为包含");

        // 默认工作区的上级目录包含默认工作区
        let err = fx
            .service
            .add(&fx.user_dir.to_string_lossy())
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("用户数据目录")
                || err.to_string().contains("有重叠")
                || err.to_string().contains("磁盘根目录")
        );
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
        assert!(err.to_string().contains("已经是工作区"));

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
        assert!(fx.paths.workspaces_path.is_file());

        fx.service.db().close().await.unwrap();
        let db = DbManager::new(fx.paths.target.clone());
        db.connect().await.unwrap();
        let reopened = WorkspaceService::new(db, fx.paths.clone());
        let list = reopened.list().await.unwrap();
        let found = list
            .iter()
            .find(|item| item.id == added.id && item.name == "keep")
            .unwrap();
        assert!(found.available);
        assert_eq!(
            list.iter()
                .filter(|item| item.kind == WorkspaceKind::Chat)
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

    #[tokio::test]
    async fn archive_hides_workspace_and_readd_restores_same_id() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "archive-me");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        let err = fx.service.archive(CHAT_WORKSPACE_ID).await.unwrap_err();
        assert!(err.to_string().contains("不能归档"));

        fx.service.archive(&added.id).await.unwrap();
        assert!(!fx
            .service
            .list()
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == added.id));
        let err = fx.service.require_registered(&added.id).await.unwrap_err();
        assert!(err.to_string().contains("已归档"));
        let err = fx
            .service
            .require_available_root(&added.root_path)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("已归档"));
        assert!(project.is_dir());

        let restored = fx.service.add(&project.to_string_lossy()).await.unwrap();
        assert_eq!(restored.id, added.id);
        assert!(fx
            .service
            .list()
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == added.id));
        assert!(fx.service.require_available(&added.id).await.is_ok());
        assert!(fx
            .service
            .require_available_root(&added.root_path)
            .await
            .is_ok());
    }

    #[tokio::test]
    async fn archived_workspace_stays_hidden_without_usable_path() {
        let fx = fixture();
        let missing = mkdir(&fx.projects, "gone");
        let added = fx.service.add(&missing.to_string_lossy()).await.unwrap();
        fx.service.archive(&added.id).await.unwrap();
        fs::remove_dir_all(&missing).unwrap();
        assert!(!fx
            .service
            .list()
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == added.id));

        let pool = fx.service.db().get_pool_or_connect().await.unwrap();
        insert_workspace(
            &pool,
            &WorkspaceRow {
                id: "archived-unmapped".into(),
                name: "remote-archived".into(),
                kind: KIND_USER.to_string(),
                settings: "{}".into(),
                archived: 1,
                created_at: now_millis(),
                last_opened_at: now_millis(),
            },
        )
        .await
        .unwrap();
        assert!(!fx
            .service
            .list()
            .await
            .unwrap()
            .iter()
            .any(|item| item.id == "archived-unmapped"));
    }

    #[tokio::test]
    async fn unmapped_user_workspace_is_unavailable_until_relocated() {
        let fx = fixture();
        let pool = fx.service.db().get_pool_or_connect().await.unwrap();
        fx.service.list().await.unwrap();
        insert_workspace(
            &pool,
            &WorkspaceRow {
                id: "from-other-device".into(),
                name: "remote-project".into(),
                kind: KIND_USER.to_string(),
                settings: "{}".into(),
                archived: 0,
                created_at: now_millis(),
                last_opened_at: now_millis(),
            },
        )
        .await
        .unwrap();

        let list = fx.service.list().await.unwrap();
        let found = list
            .iter()
            .find(|item| item.id == "from-other-device")
            .unwrap();
        assert!(!found.available);
        assert!(found.root_path.is_empty());
        let err = fx
            .service
            .require_available("from-other-device")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("不可用"));

        let replacement = mkdir(&fx.projects, "mapped");
        let relocated = fx
            .service
            .relocate("from-other-device", &replacement.to_string_lossy())
            .await
            .unwrap();
        assert!(relocated.available);
        assert!(relocated.root_path.contains("mapped"));
    }

    #[tokio::test]
    async fn corrupt_workspaces_json_is_not_overwritten() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "keep-map");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        let original = "{not-json";
        fs::write(&fx.paths.workspaces_path, original).unwrap();

        let err = fx.service.list().await.unwrap_err();
        assert!(err.to_string().contains("解析失败"));

        let other = mkdir(&fx.projects, "another");
        let err = fx.service.add(&other.to_string_lossy()).await.unwrap_err();
        assert!(err.to_string().contains("解析失败"));
        assert_eq!(
            fs::read_to_string(&fx.paths.workspaces_path).unwrap(),
            original
        );

        let err = fx
            .service
            .relocate(&added.id, &other.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("解析失败"));
        assert_eq!(
            fs::read_to_string(&fx.paths.workspaces_path).unwrap(),
            original
        );
    }

    #[tokio::test]
    async fn swapping_rejects_workspace_writes() {
        let fx = fixture();
        fx.service.list().await.unwrap();
        fx.service.db().begin_swap();
        let project = mkdir(&fx.projects, "blocked");
        let err = fx
            .service
            .add(&project.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("正在拉取"));
        let err = fx.service.list().await.unwrap_err();
        assert!(err.to_string().contains("正在拉取"));
        fx.service.db().end_swap();
    }

    #[tokio::test]
    async fn remove_and_relocate_roll_back_when_paths_cannot_be_saved() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "rollback");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        let tmp = fx.paths.workspaces_path.with_extension("json.tmp");
        fs::create_dir(&tmp).unwrap();

        let err = fx.service.remove(&added.id).await.unwrap_err();
        assert!(err.to_string().contains("workspaces.json") || err.to_string().contains("写入"));
        let pool = fx.service.db().get_pool().await.unwrap();
        let row = get_workspace(&pool, &added.id).await.unwrap();
        assert!(row.is_some(), "映射写入失败后应恢复登记");

        let replacement = mkdir(&fx.projects, "relocated");
        let err = fx
            .service
            .relocate(&added.id, &replacement.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("workspaces.json") || err.to_string().contains("写入"));
        let row = get_workspace(&pool, &added.id).await.unwrap().unwrap();
        assert_eq!(row.name, "rollback");

        fs::remove_dir(&tmp).unwrap();
        let list = fx.service.list().await.unwrap();
        let found = list.iter().find(|item| item.id == added.id).unwrap();
        assert_eq!(found.name, "rollback");
        assert!(found.root_path.contains("rollback"));
    }

    #[tokio::test]
    async fn invalidate_default_ready_restores_missing_default_workspace() {
        let fx = fixture();
        fx.service.list().await.unwrap();
        let pool = fx.service.db().get_pool().await.unwrap();
        sqlx::query("DELETE FROM workspaces")
            .execute(&pool)
            .await
            .unwrap();

        let list = fx.service.list().await.unwrap();
        assert!(
            list.iter().all(|item| item.id != CHAT_WORKSPACE_ID),
            "就绪标记仍为 true 时不应补登记默认工作区"
        );

        fx.service.invalidate_default_ready().await;
        let list = fx.service.list().await.unwrap();
        assert_eq!(list[0].id, CHAT_WORKSPACE_ID);
        assert!(list[0].available);
    }

    #[tokio::test]
    async fn reset_after_pull_restores_default_workspace() {
        let fx = fixture();
        fx.service.list().await.unwrap();
        let pool = fx.service.db().get_pool().await.unwrap();
        sqlx::query("DELETE FROM workspaces")
            .execute(&pool)
            .await
            .unwrap();
        fs::remove_dir_all(fx.user_dir.join("workspaces").join("chat")).unwrap();

        fx.service.reset_after_pull().await.unwrap();
        let list = fx.service.list().await.unwrap();
        assert_eq!(list[0].id, CHAT_WORKSPACE_ID);
        assert!(list[0].available);
        assert!(fx.user_dir.join("workspaces").join("chat").is_dir());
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
        assert!(err.to_string().contains("已经是工作区"));
    }

    #[tokio::test]
    async fn available_root_does_not_touch_last_opened() {
        let fx = fixture();
        let project = mkdir(&fx.projects, "repo");
        let added = fx.service.add(&project.to_string_lossy()).await.unwrap();
        let pool = fx.service.db().get_pool().await.unwrap();
        let before = get_workspace(&pool, &added.id).await.unwrap().unwrap();

        let root = fx.service.available_root(&added.id).await.unwrap().unwrap();
        assert!(root.is_dir());
        let after = get_workspace(&pool, &added.id).await.unwrap().unwrap();
        assert_eq!(after.last_opened_at, before.last_opened_at);

        assert!(fx
            .service
            .available_root("from-other-device")
            .await
            .unwrap_err()
            .to_string()
            .contains("不存在"));
        assert!(fx
            .service
            .available_root("  ")
            .await
            .unwrap_err()
            .to_string()
            .contains("不能为空"));
    }

    #[tokio::test]
    async fn available_root_returns_none_when_directory_is_missing() {
        let fx = fixture();
        let pool = fx.service.db().get_pool_or_connect().await.unwrap();
        fx.service.list().await.unwrap();
        insert_workspace(
            &pool,
            &WorkspaceRow {
                id: "from-other-device".into(),
                name: "remote-project".into(),
                kind: KIND_USER.to_string(),
                settings: "{}".into(),
                archived: 0,
                created_at: now_millis(),
                last_opened_at: now_millis(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            fx.service
                .available_root("from-other-device")
                .await
                .unwrap(),
            None
        );
    }
}
