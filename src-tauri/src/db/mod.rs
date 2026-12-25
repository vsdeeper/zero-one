pub mod inspect;
pub mod manager;
pub mod paths;
pub mod pool;
pub mod workspaces;

/// 应用统一使用的数据库连接池类型
pub type DbPool = sqlx::SqlitePool;
