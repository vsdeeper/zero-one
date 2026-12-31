pub mod current_workspace;
pub mod inspect;
pub mod items;
pub mod manager;
pub mod paths;
pub mod plans;
pub mod pool;
pub mod sessions;
pub mod usage;
pub mod workspaces;

/// 应用统一使用的数据库连接池类型
pub type DbPool = sqlx::SqlitePool;
