use std::sync::Arc;

use reqwest::Client;

use crate::db::manager::DbManager;
use crate::db::paths::ResolvedPaths;
use crate::services::agent::AgentHub;
use crate::services::sync::SyncGate;
use crate::services::workspace::WorkspaceService;

/// 应用托管状态：数据库、HTTP 客户端与数据路径。
/// 后续新增的有状态资源（设备句柄、任务句柄等）都挂到这里，由 Tauri 统一管理。
pub struct AppState {
    pub db: DbManager,
    pub http: Client,
    /// 模型流式请求客户端：无总超时，避免长回复被列模型用的 15 秒切断
    pub llm_http: Client,
    pub resolved: ResolvedPaths,
    /// 同步闸门：push/pull 会关池与替换库，必须串行执行
    pub sync_guard: SyncGate,
    /// agent 会话与运行句柄；条目与计划记录随主库保存，后台循环持有同一份
    pub agent: Arc<AgentHub>,
    /// 工作区登记，存放在主库；本机路径在 workspaces.json
    pub workspaces: WorkspaceService,
}

impl AppState {
    pub fn new(db: DbManager, http: Client, llm_http: Client, resolved: ResolvedPaths) -> Self {
        let workspaces = WorkspaceService::new(db.clone(), resolved.clone());
        let agent = Arc::new(
            AgentHub::new()
                .with_paths(crate::services::agent::paths::AgentPaths::from_resolved(
                    &resolved,
                ))
                .with_db(db.clone()),
        );
        Self {
            db,
            http,
            llm_http,
            resolved,
            sync_guard: SyncGate::new(),
            agent,
            workspaces,
        }
    }
}
