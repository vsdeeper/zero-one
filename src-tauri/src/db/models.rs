use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::FromRow;
use uuid::Uuid;

/// items 表对应模型；实体不跨 IPC，映射到 dto 后再返回前端
#[derive(Debug, Clone, FromRow)]
pub struct Item {
    pub id: Uuid,
    pub name: String,
    pub note: String,
    pub created_at: DateTime<Utc>,
}

/// 创建条目的入参（已通过服务层校验）
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewItem {
    pub name: String,
    pub note: String,
}
