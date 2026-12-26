use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 工作区种类：默认工作区由应用管理
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/WorkspaceKind.ts")]
pub enum WorkspaceKind {
    Default,
    User,
}

/// 跨 IPC 返回的工作区登记
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/WorkspaceDto.ts")]
pub struct WorkspaceDto {
    pub id: String,
    pub name: String,
    pub root_path: String,
    pub kind: WorkspaceKind,
    /// 根目录被移动或删除时为 false
    pub available: bool,
    /// 创建时间，Unix 毫秒时间戳
    #[ts(type = "number")]
    pub created_at: i64,
    /// 最近打开时间，Unix 毫秒时间戳
    #[ts(type = "number")]
    pub last_opened_at: i64,
}
