//! 主库中的工作区仓储：登记不含本机路径。

use sqlx::FromRow;

use super::DbPool;

/// workspaces 表的一行
#[derive(Debug, Clone, FromRow)]
pub struct WorkspaceRow {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub settings: String,
    pub archived: i64,
    pub created_at: i64,
    pub last_opened_at: i64,
}

/// 列出全部工作区，聊天在前，其余按最近打开时间排序
pub async fn list_workspaces(pool: &DbPool) -> Result<Vec<WorkspaceRow>, sqlx::Error> {
    sqlx::query_as::<_, WorkspaceRow>(
        "SELECT id, name, kind, settings, archived, created_at, last_opened_at FROM workspaces ORDER BY CASE kind WHEN 'chat' THEN 0 ELSE 1 END, last_opened_at DESC, rowid",
    )
    .fetch_all(pool)
    .await
}

/// 按 id 读取工作区
pub async fn get_workspace(pool: &DbPool, id: &str) -> Result<Option<WorkspaceRow>, sqlx::Error> {
    sqlx::query_as::<_, WorkspaceRow>(
        "SELECT id, name, kind, settings, archived, created_at, last_opened_at FROM workspaces WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
}

/// 插入工作区登记
pub async fn insert_workspace(pool: &DbPool, row: &WorkspaceRow) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO workspaces (id, name, kind, settings, archived, created_at, last_opened_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&row.id)
    .bind(&row.name)
    .bind(&row.kind)
    .bind(&row.settings)
    .bind(row.archived)
    .bind(row.created_at)
    .bind(row.last_opened_at)
    .execute(pool)
    .await?;
    Ok(())
}

/// 删除登记，返回受影响行数
pub async fn delete_workspace(pool: &DbPool, id: &str) -> Result<u64, sqlx::Error> {
    delete_workspace_on(pool, id).await
}

/// 在给定执行器上删除登记，返回受影响行数
pub async fn delete_workspace_on<'e, E>(executor: E, id: &str) -> Result<u64, sqlx::Error>
where
    E: sqlx::Executor<'e, Database = sqlx::Sqlite>,
{
    let result = sqlx::query("DELETE FROM workspaces WHERE id = ? AND kind <> 'chat'")
        .bind(id)
        .execute(executor)
        .await?;
    Ok(result.rows_affected())
}

/// 更新工作区名称（重新指定路径后目录名可能变化）
pub async fn update_workspace_name(pool: &DbPool, id: &str, name: &str) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspaces SET name = ? WHERE id = ?")
        .bind(name)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 记录最近打开时间
pub async fn touch_workspace(pool: &DbPool, id: &str, opened_at: i64) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE workspaces SET last_opened_at = ? WHERE id = ?")
        .bind(opened_at)
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

/// 设置归档标记；聊天不可归档
pub async fn set_workspace_archived(
    pool: &DbPool,
    id: &str,
    archived: bool,
) -> Result<u64, sqlx::Error> {
    let result = sqlx::query("UPDATE workspaces SET archived = ? WHERE id = ? AND kind <> 'chat'")
        .bind(if archived { 1 } else { 0 })
        .bind(id)
        .execute(pool)
        .await?;
    Ok(result.rows_affected())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use sqlx::migrate::Migrator;

    use crate::db::manager::DbManager;
    use crate::db::paths::DbTarget;
    use crate::db::pool::{build_pool, file_options};

    #[tokio::test]
    async fn migrates_workspaces_table_without_root_path() {
        let db = DbManager::new(DbTarget::Memory);
        let pool = db.get_pool_or_connect().await.unwrap();
        let count: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'workspaces'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
        let columns: Vec<String> =
            sqlx::query_scalar("SELECT name FROM pragma_table_info('workspaces')")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(!columns.iter().any(|name| name == "root_path"));
        let types: Vec<(String, String)> =
            sqlx::query_as("SELECT name, type FROM pragma_table_info('workspaces')")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(types
            .iter()
            .any(|(name, ty)| name == "created_at" && ty == "INTEGER"));
        assert!(types
            .iter()
            .any(|(name, ty)| name == "last_opened_at" && ty == "INTEGER"));
        assert!(types
            .iter()
            .any(|(name, ty)| name == "archived" && ty == "INTEGER"));
        let sessions: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_sessions'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sessions, 1);
        let items: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_items'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(items, 1);
        let plans: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'plans'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(plans, 1);
        let usage: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'agent_usage'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(usage, 1);
        let current: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = 'current_workspace'",
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(current, 1);
    }

    /// 旧库里的 default 工作区在升级后应改成 chat，会话、计划与当前选中跟着走
    #[tokio::test]
    async fn rewrites_legacy_default_workspace_identity_to_chat() {
        let root = tempfile::tempdir().unwrap();
        let db_path = root.path().join("app.db");
        let legacy_dir = root.path().join("legacy-migrations");
        fs::create_dir_all(&legacy_dir).unwrap();
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        for entry in fs::read_dir(&migrations).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let version = name
                .split('_')
                .next()
                .and_then(|prefix| prefix.parse::<u32>().ok())
                .unwrap_or(0);
            if name.ends_with(".sql") && version > 0 && version < 8 {
                fs::copy(entry.path(), legacy_dir.join(&name)).unwrap();
            }
        }

        let pool = build_pool(&DbTarget::File(db_path.clone()), file_options(&db_path))
            .await
            .unwrap();
        Migrator::new(legacy_dir.as_path())
            .await
            .unwrap()
            .run(&pool)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO workspaces (id, name, kind, settings, archived, created_at, last_opened_at)
             VALUES ('default', '聊天', 'default', '{}', 0, 1, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO agent_sessions (id, workspace_id, provider_id, model, mode, reasoning_enabled, reasoning_effort, created_at, updated_at)
             VALUES ('s-default', 'default', NULL, NULL, 'execute', 1, NULL, 1, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO plans (id, session_id, agent_id, workspace_id, title, summary, status, submitted, submitted_hash, created_at, updated_at)
             VALUES ('p-default', 's-default', 'main', 'default', '旧计划', '摘要', 'pending', 0, NULL, 1, 1)",
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("INSERT INTO current_workspace (id, workspace_id) VALUES (1, 'default')")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let db = DbManager::new(DbTarget::File(db_path));
        db.connect().await.unwrap();
        let pool = db.get_pool().await.unwrap();
        let workspace: (String, String) =
            sqlx::query_as("SELECT id, kind FROM workspaces WHERE id = 'chat'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(workspace, ("chat".into(), "chat".into()));
        let leftover: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM workspaces WHERE id = 'default'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(leftover, 0);
        let session_workspace: String =
            sqlx::query_scalar("SELECT workspace_id FROM agent_sessions WHERE id = 's-default'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(session_workspace, "chat");
        let plan_workspace: String =
            sqlx::query_scalar("SELECT workspace_id FROM plans WHERE id = 'p-default'")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(plan_workspace, "chat");
        let current: String =
            sqlx::query_scalar("SELECT workspace_id FROM current_workspace WHERE id = 1")
                .fetch_one(&pool)
                .await
                .unwrap();
        assert_eq!(current, "chat");
        db.close().await.unwrap();
    }
}
