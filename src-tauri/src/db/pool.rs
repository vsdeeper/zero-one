use std::time::Duration;

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use super::paths::DbTarget;

/// 文件库连接选项：自动建库、WAL、外键、NORMAL 同步与忙等待
pub fn file_options(db_path: &std::path::Path) -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .filename(db_path)
        .create_if_missing(true)
        .journal_mode(SqliteJournalMode::Wal)
        .foreign_keys(true)
        .synchronous(SqliteSynchronous::Normal)
        .busy_timeout(Duration::from_secs(5))
}

/// 内存库连接选项：仅用于测试
#[cfg(test)]
pub fn memory_options() -> SqliteConnectOptions {
    SqliteConnectOptions::new()
        .in_memory(true)
        .journal_mode(SqliteJournalMode::Memory)
        .foreign_keys(true)
}

/// 依据目标构建连接选项
pub fn options_for(target: &DbTarget) -> SqliteConnectOptions {
    match target {
        DbTarget::File(path) => file_options(path),
        #[cfg(test)]
        DbTarget::Memory => memory_options(),
    }
}

/// 构建连接池（不执行迁移）；迁移由 DbManager 统一管理。
/// 内存库强制单连接，否则多连接会得到各自独立的库。
pub async fn build_pool(
    target: &DbTarget,
    options: SqliteConnectOptions,
) -> Result<SqlitePool, sqlx::Error> {
    if let Some(parent) = target.file_path().and_then(|path| path.parent()) {
        tokio::fs::create_dir_all(parent).await?;
    }
    #[cfg(test)]
    let max_connections = if matches!(target, DbTarget::Memory) {
        1
    } else {
        4
    };
    #[cfg(not(test))]
    let max_connections = 4;
    SqlitePoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(Duration::from_secs(8))
        .connect_with(options)
        .await
}
