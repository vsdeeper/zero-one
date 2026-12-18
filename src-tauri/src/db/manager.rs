use std::path::Path;
use std::time::Duration;

use sqlx::migrate::Migrator;
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode};
use sqlx::{ConnectOptions, Connection};
use tokio::sync::RwLock;

use super::paths::DbTarget;
use super::DbPool;
use super::{inspect, pool};
use crate::error::AppError;

/// 编译期嵌入的迁移集合
static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// 本应用能识别的最高 schema 版本；高于它的库在迁移时会报 VersionMissing
pub fn supported_schema_version() -> u32 {
    MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .max()
        .unwrap_or(0) as u32
}

/// 数据库连接管理器：连接可能缺失，支持有界重试与后台重连，全程不 panic
pub struct DbManager {
    pool: RwLock<Option<DbPool>>,
    target: DbTarget,
}

impl DbManager {
    pub fn new(target: DbTarget) -> Self {
        Self {
            pool: RwLock::new(None),
            target,
        }
    }

    /// 有界重试建立连接并执行迁移；全部失败时返回 Err，调用方决定后续
    pub async fn connect(&self) -> Result<(), AppError> {
        let max_attempts = 3;
        for attempt in 1..=max_attempts {
            match self.try_connect().await {
                Ok(pool) => {
                    *self.pool.write().await = Some(pool);
                    return Ok(());
                }
                Err(err) => {
                    tracing::warn!("数据库连接第 {attempt} 次失败: {err}");
                    if attempt == max_attempts {
                        return Err(err);
                    }
                    tokio::time::sleep(Duration::from_secs(1u64 << attempt)).await;
                }
            }
        }
        // 循环内已覆盖全部成功/失败返回，此处为不会到达的安全兜底
        Err(AppError::DbUnavailable)
    }

    async fn try_connect(&self) -> Result<DbPool, AppError> {
        let options = pool::options_for(&self.target);
        let pool = pool::build_pool(&self.target, options).await?;
        MIGRATOR.run(&pool).await?;
        Ok(pool)
    }

    /// 取当前连接池；缺失时返回 DbUnavailable
    pub async fn get_pool(&self) -> Result<DbPool, AppError> {
        self.pool
            .read()
            .await
            .clone()
            .ok_or(AppError::DbUnavailable)
    }

    /// 真实可达性：无池直接 false；有池时执行 SELECT 1 确认数据库可连通
    pub async fn is_connected(&self) -> bool {
        let Some(pool) = self.pool.read().await.clone() else {
            return false;
        };
        sqlx::query("SELECT 1").execute(&pool).await.is_ok()
    }

    /// 当前库已应用的最大迁移版本
    pub async fn schema_version(&self) -> Result<u32, AppError> {
        let pool = self.get_pool().await?;
        Ok(inspect::schema_version(&pool).await?)
    }

    /// 用 VACUUM INTO 把当前库（含 WAL 中尚未合并的数据）导出为一致副本；目标文件必须不存在
    pub async fn vacuum_into(&self, dest: &Path) -> Result<(), AppError> {
        let pool = self.get_pool().await?;
        sqlx::query("VACUUM INTO ?")
            .bind(dest.to_string_lossy().into_owned())
            .execute(&pool)
            .await?;
        Ok(())
    }

    /// 把 WAL 合并回主库并截断。之后关闭连接不再写主库，主库修改时间只随新的写入变化；
    /// 有读者占用时可能只合并一部分，调用方按尽力而为处理
    pub async fn checkpoint(&self) -> Result<(), AppError> {
        let pool = self.get_pool().await?;
        sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)")
            .execute(&pool)
            .await?;
        Ok(())
    }

    /// 导出同步快照。VACUUM INTO 的产物是回滚日志模式，这里转成与主库一致的 WAL，
    /// 换库后首次连接无需再切换日志模式改写文件头
    pub async fn export_snapshot(&self, dest: &Path) -> Result<(), AppError> {
        self.vacuum_into(dest).await?;
        let conn = SqliteConnectOptions::new()
            .filename(dest)
            .journal_mode(SqliteJournalMode::Wal)
            .connect()
            .await?;
        conn.close().await?;
        Ok(())
    }

    /// 关闭并丢弃连接池以释放文件占用，调用方负责后续 connect 重连
    pub async fn close(&self) -> Result<(), AppError> {
        let mut guard = self.pool.write().await;
        if let Some(pool) = guard.take() {
            pool.close().await;
        }
        Ok(())
    }

    /// 当前数据库目标（文件路径或内存）
    pub fn target(&self) -> &DbTarget {
        &self.target
    }

    /// 后台重连循环：未连接时周期性尝试，成功后退出
    pub async fn reconnect_loop(&self) {
        let mut interval = tokio::time::interval(Duration::from_secs(5));
        loop {
            interval.tick().await;
            if self.is_connected().await {
                return;
            }
            match self.connect().await {
                Ok(()) => {
                    tracing::info!("数据库重连成功");
                    return;
                }
                Err(err) => tracing::warn!("后台重连失败: {err}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn no_connection_returns_unavailable() {
        let manager = DbManager::new(DbTarget::Memory);
        assert!(!manager.is_connected().await);
        assert!(matches!(
            manager.get_pool().await,
            Err(AppError::DbUnavailable)
        ));
    }

    #[tokio::test]
    async fn migrated_memory_db_matches_supported_version() {
        let manager = DbManager::new(DbTarget::Memory);
        manager.connect().await.unwrap();
        assert_eq!(
            manager.schema_version().await.unwrap(),
            supported_schema_version()
        );
        assert!(supported_schema_version() >= 1);
    }

    #[tokio::test]
    async fn close_drops_pool_and_reports_unavailable() {
        let manager = DbManager::new(DbTarget::Memory);
        manager.connect().await.unwrap();
        assert!(manager.is_connected().await);

        manager.close().await.unwrap();

        assert!(!manager.is_connected().await);
        assert!(matches!(
            manager.schema_version().await,
            Err(AppError::DbUnavailable)
        ));
        // 重复关闭是空操作
        manager.close().await.unwrap();
    }

    #[test]
    fn target_returns_configured_target() {
        assert_eq!(*DbManager::new(DbTarget::Memory).target(), DbTarget::Memory);
    }

    /// 已连接时后台重连循环首个 tick 就应退出；断开后则重连成功再退出
    #[tokio::test]
    async fn reconnect_loop_exits_when_connected_or_after_reconnect() {
        let manager = DbManager::new(DbTarget::Memory);
        manager.connect().await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), manager.reconnect_loop())
            .await
            .expect("已连接时应直接退出");

        manager.close().await.unwrap();
        tokio::time::timeout(Duration::from_secs(3), manager.reconnect_loop())
            .await
            .expect("断开后应重连成功并退出");
        assert!(manager.is_connected().await);
    }

    /// 导出快照含已写入的数据，产物是 WAL 模式且无副档残留依赖；目标已存在时 VACUUM INTO 报错
    #[tokio::test]
    async fn export_snapshot_writes_consistent_copy_and_rejects_existing_target() {
        let dir = std::env::temp_dir().join(format!("manager-export-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dest = dir.join("snapshot.db");

        let manager = DbManager::new(DbTarget::File(dir.join("source.db")));
        manager.connect().await.unwrap();
        manager.checkpoint().await.unwrap();
        manager.export_snapshot(&dest).await.unwrap();

        let info = inspect::inspect_file(&dest).await.unwrap();
        assert!(info.integrity_errors.is_empty());
        assert_eq!(info.schema_version, supported_schema_version());

        // 目标必须不存在
        assert!(manager.vacuum_into(&dest).await.is_err());

        manager.close().await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn export_requires_connection() {
        let manager = DbManager::new(DbTarget::Memory);
        let dest = std::env::temp_dir().join("never-created.db");

        assert!(matches!(
            manager.export_snapshot(&dest).await,
            Err(AppError::DbUnavailable)
        ));
        assert!(matches!(
            manager.checkpoint().await,
            Err(AppError::DbUnavailable)
        ));
    }
}
