use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::db::models::Item;

/// 跨 IPC 边界返回的条目 DTO；与数据库实体解耦。
/// `cargo test` 时由 ts-rs 写入前端 bindings，禁止手改生成文件。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ItemDto.ts")]
pub struct ItemDto {
    pub id: String,
    pub name: String,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

/// 创建条目的入参 DTO
#[derive(Debug, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/NewItemDto.ts")]
pub struct NewItemDto {
    pub name: String,
    pub note: String,
}

impl From<Item> for ItemDto {
    fn from(item: Item) -> Self {
        Self {
            id: item.id.to_string(),
            name: item.name,
            note: item.note,
            created_at: item.created_at,
        }
    }
}
