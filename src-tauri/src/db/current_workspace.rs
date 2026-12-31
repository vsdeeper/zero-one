//! 主库中的当前工作区：单行记录，供启动与切回时恢复。

use super::DbPool;

/// 读取当前工作区 id；尚未写入时为空
pub async fn get_current_workspace(pool: &DbPool) -> Result<Option<String>, sqlx::Error> {
    get_current_workspace_on(pool).await
}

/// 在给定执行器上读取当前工作区 id
pub async fn get_current_workspace_on<'e, E>(executor: E) -> Result<Option<String>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query_scalar("SELECT workspace_id FROM current_workspace WHERE id = 1")
        .fetch_optional(executor)
        .await
}

/// 写入当前工作区
pub async fn set_current_workspace(pool: &DbPool, workspace_id: &str) -> Result<(), sqlx::Error> {
    set_current_workspace_on(pool, workspace_id).await
}

/// 在给定执行器上写入当前工作区
pub async fn set_current_workspace_on<'e, E>(
    executor: E,
    workspace_id: &str,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query(
        "INSERT INTO current_workspace (id, workspace_id) VALUES (1, ?)
         ON CONFLICT(id) DO UPDATE SET workspace_id = excluded.workspace_id",
    )
    .bind(workspace_id)
    .execute(executor)
    .await?;
    Ok(())
}
