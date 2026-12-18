use reqwest::Client;

use crate::db::manager::DbManager;
use crate::db::paths::ResolvedPaths;
use crate::services::sync::SyncGate;

/// 应用托管状态：数据库、HTTP 客户端与数据路径。
/// 后续新增的有状态资源（设备句柄、任务句柄等）都挂到这里，由 Tauri 统一管理。
pub struct AppState {
    pub db: DbManager,
    pub http: Client,
    pub resolved: ResolvedPaths,
    /// 同步闸门：push/pull 会关池与替换库，必须串行执行
    pub sync_guard: SyncGate,
}

impl AppState {
    pub fn new(db: DbManager, http: Client, resolved: ResolvedPaths) -> Self {
        Self {
            db,
            http,
            resolved,
            sync_guard: SyncGate::new(),
        }
    }
}
