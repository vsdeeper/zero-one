pub mod inspect;
pub mod items;
pub mod manager;
pub mod models;
pub mod paths;
pub mod pool;

/// 应用统一使用的数据库连接池类型
pub type DbPool = sqlx::SqlitePool;
