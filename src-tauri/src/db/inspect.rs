use std::path::Path;

use sqlx::sqlite::{Sqlite, SqliteConnectOptions};
use sqlx::{ConnectOptions, Connection, Executor};

/// 库文件检查结果
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbFileInfo {
    /// 已成功应用的最大迁移版本
    pub schema_version: u32,
    /// `PRAGMA quick_check` 的问题列表；完好时为空
    pub integrity_errors: Vec<String>,
}

/// 读取已成功应用的最大迁移版本；未迁移过的库返回 0
pub async fn schema_version<'e, E>(executor: E) -> Result<u32, sqlx::Error>
where
    E: Executor<'e, Database = Sqlite>,
{
    sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success = 1",
    )
    .fetch_one(executor)
    .await
    .map(|version| version as u32)
}

/// 以只读 + immutable 方式检查库文件的 schema 版本与结构完整性。
/// immutable 不加锁、不建 `-wal`/`-shm`，也不改动文件修改时间（同步预览靠它比较新旧）。
pub async fn inspect_file(path: &Path) -> Result<DbFileInfo, sqlx::Error> {
    let mut conn = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .immutable(true)
        .connect()
        .await?;

    let result = async {
        let schema_version = schema_version(&mut conn).await?;
        let rows: Vec<String> = sqlx::query_scalar("PRAGMA quick_check")
            .fetch_all(&mut conn)
            .await?;
        let integrity_errors = rows.into_iter().filter(|row| row != "ok").collect();
        Ok(DbFileInfo {
            schema_version,
            integrity_errors,
        })
    }
    .await;

    let _ = conn.close().await;
    result
}
