use uuid::Uuid;

use super::models::{Item, NewItem};
use super::DbPool;

/// 查询全部条目，按创建时间倒序；同一秒内用 rowid 兜底，保证顺序稳定
pub async fn list_items(pool: &DbPool) -> Result<Vec<Item>, sqlx::Error> {
    sqlx::query_as::<_, Item>(
        "SELECT id, name, note, created_at FROM items ORDER BY created_at DESC, rowid DESC",
    )
    .fetch_all(pool)
    .await
}

/// 插入一条条目并返回完整记录
pub async fn create_item(pool: &DbPool, input: NewItem) -> Result<Item, sqlx::Error> {
    sqlx::query_as::<_, Item>(
        "INSERT INTO items (id, name, note) VALUES (?, ?, ?) RETURNING id, name, note, created_at",
    )
    .bind(Uuid::new_v4())
    .bind(input.name)
    .bind(input.note)
    .fetch_one(pool)
    .await
}

/// 删除一条条目，返回受影响行数
pub async fn delete_item(pool: &DbPool, id: Uuid) -> Result<u64, sqlx::Error> {
    sqlx::query("DELETE FROM items WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await
        .map(|result| result.rows_affected())
}
