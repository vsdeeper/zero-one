//! 主库中的会话仓储：每个工作区一条对话。

use sqlx::FromRow;

use super::DbPool;

/// agent_sessions 表的一行
#[derive(Debug, Clone, FromRow)]
pub struct SessionRow {
    pub id: String,
    pub workspace_id: String,
    pub provider_id: Option<String>,
    pub model: Option<String>,
    pub mode: String,
    pub reasoning_enabled: i64,
    pub reasoning_effort: Option<String>,
    pub title: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

/// 按工作区读取会话
pub async fn get_session_by_workspace(
    pool: &DbPool,
    workspace_id: &str,
) -> Result<Option<SessionRow>, sqlx::Error> {
    get_session_by_workspace_on(pool, workspace_id).await
}

/// 在给定执行器上按工作区读取会话
pub async fn get_session_by_workspace_on<'e, E>(
    executor: E,
    workspace_id: &str,
) -> Result<Option<SessionRow>, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query_as::<_, SessionRow>(
        "SELECT id, workspace_id, provider_id, model, mode, reasoning_enabled, reasoning_effort, title, created_at, updated_at
         FROM agent_sessions WHERE workspace_id = ?",
    )
    .bind(workspace_id)
    .fetch_optional(executor)
    .await
}

/// 按会话 id 读取
pub async fn get_session(pool: &DbPool, id: &str) -> Result<Option<SessionRow>, sqlx::Error> {
    sqlx::query_as::<_, SessionRow>(
        "SELECT id, workspace_id, provider_id, model, mode, reasoning_enabled, reasoning_effort, title, created_at, updated_at
         FROM agent_sessions WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// 插入会话
pub async fn insert_session(pool: &DbPool, row: &SessionRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO agent_sessions (id, workspace_id, provider_id, model, mode, reasoning_enabled, reasoning_effort, title, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.workspace_id)
    .bind(&row.provider_id)
    .bind(&row.model)
    .bind(&row.mode)
    .bind(row.reasoning_enabled)
    .bind(&row.reasoning_effort)
    .bind(&row.title)
    .bind(row.created_at)
    .bind(row.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 按工作区插入会话；已存在时保持原行
pub async fn insert_session_if_absent(pool: &DbPool, row: &SessionRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO agent_sessions (id, workspace_id, provider_id, model, mode, reasoning_enabled, reasoning_effort, title, created_at, updated_at)
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
         ON CONFLICT(workspace_id) DO NOTHING",
    )
    .bind(&row.id)
    .bind(&row.workspace_id)
    .bind(&row.provider_id)
    .bind(&row.model)
    .bind(&row.mode)
    .bind(row.reasoning_enabled)
    .bind(&row.reasoning_effort)
    .bind(&row.title)
    .bind(row.created_at)
    .bind(row.updated_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 写入会话偏好的字段
pub struct SessionPrefsUpdate<'a> {
    pub provider_id: Option<&'a str>,
    pub model: Option<&'a str>,
    pub mode: &'a str,
    pub reasoning_enabled: bool,
    pub reasoning_effort: Option<&'a str>,
    pub updated_at: i64,
}

/// 更新会话的模型、模式与推理设置
pub async fn update_session_prefs(
    pool: &DbPool,
    id: &str,
    prefs: SessionPrefsUpdate<'_>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE agent_sessions
         SET provider_id = ?, model = ?, mode = ?, reasoning_enabled = ?, reasoning_effort = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(prefs.provider_id)
    .bind(prefs.model)
    .bind(prefs.mode)
    .bind(if prefs.reasoning_enabled { 1 } else { 0 })
    .bind(prefs.reasoning_effort)
    .bind(prefs.updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 写入会话页头标题
pub async fn update_session_title(
    pool: &DbPool,
    id: &str,
    title: &str,
    updated_at: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE agent_sessions
         SET title = ?, updated_at = ?
         WHERE id = ?",
    )
    .bind(title)
    .bind(updated_at)
    .bind(id)
    .execute(pool)
    .await?;
    Ok(())
}

/// 按 id 删除会话行
pub async fn delete_session(pool: &DbPool, id: &str) -> Result<(), sqlx::Error> {
    delete_session_on(pool, id).await
}

/// 在给定执行器上按 id 删除会话行
pub async fn delete_session_on<'e, E>(executor: E, id: &str) -> Result<(), sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    sqlx::query("DELETE FROM agent_sessions WHERE id = ?")
        .bind(id)
        .execute(executor)
        .await?;
    Ok(())
}

/// 删除工作区对应的会话
pub async fn delete_session_by_workspace(
    pool: &DbPool,
    workspace_id: &str,
) -> Result<Option<String>, sqlx::Error> {
    let row = get_session_by_workspace(pool, workspace_id).await?;
    let Some(row) = row else {
        return Ok(None);
    };
    sqlx::query("DELETE FROM agent_sessions WHERE id = ?")
        .bind(&row.id)
        .execute(pool)
        .await?;
    Ok(Some(row.id))
}
