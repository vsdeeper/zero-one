//! 主库中的计划记录仓储：标题、摘要、状态与提交标记入库，正文不进这张表。

use sqlx::FromRow;

use super::DbPool;

/// plans 表的一行
#[derive(Debug, Clone, FromRow)]
pub struct PlanRow {
    pub id: String,
    pub session_id: String,
    pub agent_id: String,
    pub workspace_id: String,
    pub title: String,
    pub summary: String,
    pub status: String,
    pub submitted: i64,
    pub submitted_hash: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 读取一份计划
pub async fn get_plan(pool: &DbPool, id: &str) -> Result<Option<PlanRow>, sqlx::Error> {
    sqlx::query_as::<_, PlanRow>(
        "SELECT id, session_id, agent_id, workspace_id, title, summary, status, submitted, submitted_hash, created_at, updated_at
         FROM plans WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// 列出某会话的计划
pub async fn list_plans_by_session(
    pool: &DbPool,
    session_id: &str,
) -> Result<Vec<PlanRow>, sqlx::Error> {
    sqlx::query_as::<_, PlanRow>(
        "SELECT id, session_id, agent_id, workspace_id, title, summary, status, submitted, submitted_hash, created_at, updated_at
         FROM plans WHERE session_id = ? ORDER BY created_at, rowid",
    )
    .bind(session_id)
    .fetch_all(pool)
    .await
}

/// 插入或覆盖计划记录
pub async fn upsert_plan(pool: &DbPool, row: &PlanRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO plans (id, session_id, agent_id, workspace_id, title, summary, status, submitted, submitted_hash, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(id) DO UPDATE SET
           title = excluded.title,
           summary = excluded.summary,
           status = excluded.status,
           submitted = excluded.submitted,
           submitted_hash = excluded.submitted_hash,
           updated_at = excluded.updated_at",
    )
    .bind(&row.id)
    .bind(&row.session_id)
    .bind(&row.agent_id)
    .bind(&row.workspace_id)
    .bind(&row.title)
    .bind(&row.summary)
    .bind(&row.status)
    .bind(row.submitted)
    .bind(&row.submitted_hash)
    .bind(row.created_at)
    .bind(row.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 把仍为执行中的计划退回待执行（进程重启后循环已不在）
pub async fn revert_running_plans(
    pool: &DbPool,
    session_id: &str,
    updated_at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE plans SET status = 'pending', updated_at = ? WHERE session_id = ? AND status = 'running'",
    )
    .bind(updated_at)
    .bind(session_id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 删除某会话的计划记录
pub async fn delete_plans_by_session(pool: &DbPool, session_id: &str) -> Result<(), sqlx::Error> {
    delete_plans_by_session_on(pool, session_id).await
}

/// 在给定执行器上删除某会话的计划记录
pub async fn delete_plans_by_session_on<'e, E>(
    executor: E,
    session_id: &str,
) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query("DELETE FROM plans WHERE session_id = ?")
        .bind(session_id)
        .execute(executor)
        .await?;
    Ok(())
}

/// 删除某工作区的计划记录
pub async fn delete_plans_by_workspace(
    pool: &DbPool,
    workspace_id: &str,
) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM plans WHERE workspace_id = ?")
        .bind(workspace_id)
        .execute(pool)
        .await?;
    Ok(())
}
