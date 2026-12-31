//! 主库中的用量仓储：每次模型请求一行。

use sqlx::FromRow;

use super::DbPool;

/// agent_usage 表的一行
#[derive(Debug, Clone, FromRow)]
pub struct UsageRow {
    pub id: String,
    pub session_id: String,
    pub agent_id: String,
    pub turn_id: i64,
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub cache_hit_tokens: Option<i64>,
    pub cache_miss_tokens: Option<i64>,
    pub occupancy: String,
    pub created_at: i64,
}

/// 追加一次请求的用量
pub async fn insert_usage(pool: &DbPool, row: &UsageRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO agent_usage (id, session_id, agent_id, turn_id, input_tokens, output_tokens, cache_hit_tokens, cache_miss_tokens, occupancy, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.session_id)
    .bind(&row.agent_id)
    .bind(row.turn_id)
    .bind(row.input_tokens)
    .bind(row.output_tokens)
    .bind(row.cache_hit_tokens)
    .bind(row.cache_miss_tokens)
    .bind(&row.occupancy)
    .bind(row.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 读取某会话某 agent 的全部用量，按时间顺序
pub async fn list_usage(
    pool: &DbPool,
    session_id: &str,
    agent_id: &str,
) -> Result<Vec<UsageRow>, sqlx::Error> {
    sqlx::query_as::<_, UsageRow>(
        "SELECT id, session_id, agent_id, turn_id, input_tokens, output_tokens, cache_hit_tokens, cache_miss_tokens, occupancy, created_at
         FROM agent_usage WHERE session_id = ? AND agent_id = ? ORDER BY created_at, rowid",
    )
    .bind(session_id)
    .bind(agent_id)
    .fetch_all(pool)
    .await
}

/// 删除某会话的用量
pub async fn delete_usage_by_session(pool: &DbPool, session_id: &str) -> Result<(), sqlx::Error> {
    delete_usage_by_session_on(pool, session_id).await
}

/// 在给定执行器上删除某会话的用量
pub async fn delete_usage_by_session_on<'e, E>(
    executor: E,
    session_id: &str,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query("DELETE FROM agent_usage WHERE session_id = ?")
        .bind(session_id)
        .execute(executor)
        .await?;
    Ok(())
}
