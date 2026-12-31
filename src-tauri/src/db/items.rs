//! 主库中的对话条目仓储：按 seq 追加，恢复时按序读出。

use sqlx::FromRow;

use super::DbPool;

/// agent_items 表的一行
#[derive(Debug, Clone, FromRow)]
pub struct ItemRow {
    pub id: String,
    pub session_id: String,
    pub agent_id: String,
    pub parent_agent_id: Option<String>,
    pub seq: i64,
    pub turn_id: i64,
    pub kind: String,
    pub payload: String,
    pub created_at: i64,
}

/// 读取某会话某 agent 的全部条目
pub async fn list_items(
    pool: &DbPool,
    session_id: &str,
    agent_id: &str,
) -> Result<Vec<ItemRow>, sqlx::Error> {
    sqlx::query_as::<_, ItemRow>(
        "SELECT id, session_id, agent_id, parent_agent_id, seq, turn_id, kind, payload, created_at
         FROM agent_items WHERE session_id = ? AND agent_id = ? ORDER BY seq",
    )
    .bind(session_id)
    .bind(agent_id)
    .fetch_all(pool)
    .await
}

/// 当前最大 seq；没有条目时为 0
pub async fn max_seq(pool: &DbPool, session_id: &str, agent_id: &str) -> Result<i64, sqlx::Error> {
    let value: Option<i64> = sqlx::query_scalar(
        "SELECT MAX(seq) FROM agent_items WHERE session_id = ? AND agent_id = ?",
    )
    .bind(session_id)
    .bind(agent_id)
    .fetch_one(pool)
    .await?;
    Ok(value.unwrap_or(0))
}

/// 追加一条条目
pub async fn insert_item(pool: &DbPool, row: &ItemRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO agent_items (id, session_id, agent_id, parent_agent_id, seq, turn_id, kind, payload, created_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.session_id)
    .bind(&row.agent_id)
    .bind(&row.parent_agent_id)
    .bind(row.seq)
    .bind(row.turn_id)
    .bind(&row.kind)
    .bind(&row.payload)
    .bind(row.created_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 覆盖已有条目的 payload（计划正文从历史中换成摘要时用）
pub async fn update_item_payload(
    pool: &DbPool,
    session_id: &str,
    agent_id: &str,
    seq: i64,
    payload: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE agent_items SET payload = ? WHERE session_id = ? AND agent_id = ? AND seq = ?",
    )
    .bind(payload)
    .bind(session_id)
    .bind(agent_id)
    .bind(seq)
    .execute(pool)
    .await?;
    Ok(())
}

/// 删除某会话的全部条目
pub async fn delete_items_by_session(pool: &DbPool, session_id: &str) -> Result<(), sqlx::Error> {
    delete_items_by_session_on(pool, session_id).await
}

/// 在给定执行器上删除某会话的全部条目
pub async fn delete_items_by_session_on<'e, E>(
    executor: E,
    session_id: &str,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query("DELETE FROM agent_items WHERE session_id = ?")
        .bind(session_id)
        .execute(executor)
        .await?;
    Ok(())
}

/// 按给定顺序重写某会话某个 agent 的全部条目
pub async fn replace_agent_items(
    pool: &DbPool,
    session_id: &str,
    agent_id: &str,
    rows: &[ItemRow],
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;
    sqlx::query("DELETE FROM agent_items WHERE session_id = ? AND agent_id = ?")
        .bind(session_id)
        .bind(agent_id)
        .execute(&mut *tx)
        .await?;
    for row in rows {
        sqlx::query(
            "INSERT INTO agent_items (id, session_id, agent_id, parent_agent_id, seq, turn_id, kind, payload, created_at)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&row.id)
        .bind(&row.session_id)
        .bind(&row.agent_id)
        .bind(&row.parent_agent_id)
        .bind(row.seq)
        .bind(row.turn_id)
        .bind(&row.kind)
        .bind(&row.payload)
        .bind(row.created_at)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}
