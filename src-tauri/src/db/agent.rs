//! 本机 agent 库：独立于可同步主库的连接池与迁移。

use sqlx::migrate::Migrator;
use sqlx::FromRow;
use tokio::sync::RwLock;

use super::paths::DbTarget;
use super::pool;
use super::DbPool;
use crate::error::{AppError, AppResult};

/// 编译期嵌入 agent.db 的迁移集合，与主库迁移目录分开
static AGENT_MIGRATOR: Migrator = sqlx::migrate!("./agent-migrations");

/// agent.db 连接管理：失败时不 panic，调用方可稍后重试
pub struct AgentDb {
    pool: RwLock<Option<DbPool>>,
    target: DbTarget,
}

impl AgentDb {
    pub fn new(target: DbTarget) -> Self {
        Self {
            pool: RwLock::new(None),
            target,
        }
    }

    /// 建立连接并执行 agent 库迁移
    pub async fn connect(&self) -> AppResult<()> {
        let options = pool::options_for(&self.target);
        let pool = pool::build_pool(&self.target, options).await?;
        AGENT_MIGRATOR.run(&pool).await?;
        *self.pool.write().await = Some(pool);
        Ok(())
    }

    /// 取连接池；尚未连接时先尝试连接一次
    pub async fn get_pool(&self) -> AppResult<DbPool> {
        if let Some(pool) = self.pool.read().await.clone() {
            return Ok(pool);
        }
        self.connect().await?;
        self.pool
            .read()
            .await
            .clone()
            .ok_or(AppError::DbUnavailable)
    }

    /// 关闭连接池，便于测试模拟重新打开库文件
    #[cfg(test)]
    pub async fn close(&self) {
        if let Some(pool) = self.pool.write().await.take() {
            pool.close().await;
        }
    }
}

/// workspaces 表的一行
#[derive(Debug, Clone, FromRow)]
pub struct WorkspaceRow {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub kind: String,
    pub settings: String,
    pub created_at: String,
    pub last_opened_at: String,
}

/// 列出全部工作区，默认工作区在前，其余按创建时间排序
pub async fn list_workspaces(pool: &DbPool) -> Result<Vec<WorkspaceRow>, sqlx::Error> {
    sqlx::query_as::<_, WorkspaceRow>(
        "SELECT id, name, root_path, kind, settings, created_at, last_opened_at FROM workspaces ORDER BY CASE kind WHEN 'default' THEN 0 ELSE 1 END, created_at, rowid",
    )
    .fetch_all(pool)
    .await
}

/// 按 id 读取工作区
pub async fn get_workspace(pool: &DbPool, id: &str) -> Result<Option<WorkspaceRow>, sqlx::Error> {
    sqlx::query_as::<_, WorkspaceRow>(
        "SELECT id, name, root_path, kind, settings, created_at, last_opened_at FROM workspaces WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// 插入工作区登记
pub async fn insert_workspace(pool: &DbPool, row: &WorkspaceRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspaces (id, name, root_path, kind, settings, created_at, last_opened_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.name)
    .bind(&row.root_path)
    .bind(&row.kind)
    .bind(&row.settings)
    .bind(&row.created_at)
    .bind(&row.last_opened_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 删除登记，返回受影响行数
pub async fn delete_workspace(pool: &DbPool, id: &str) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("DELETE FROM workspaces WHERE id = ? AND kind <> 'default'")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

/// 更新工作区根路径与名称
pub async fn update_workspace_path(
    pool: &DbPool,
    id: &str,
    name: &str,
    root_path: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspaces SET name = ?, root_path = ? WHERE id = ?")
        .bind(name)
        .bind(root_path)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 记录最近打开时间
pub async fn touch_workspace(pool: &DbPool, id: &str, opened_at: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspaces SET last_opened_at = ? WHERE id = ?")
        .bind(opened_at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn migrates_workspaces_table() {
        let db = AgentDb::new(DbTarget::Memory);
        let pool = db.get_pool().await.unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'workspaces'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        let sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_sessions'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sessions, 0);
    }
}
