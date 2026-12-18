use serde::Serialize;
use ts_rs::TS;

/// 数据库连接状态；由 ts-rs 生成前端类型，避免前端手写字符串联合
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "../../src/lib/api/bindings/DbStatusDto.ts")]
pub enum DbStatusDto {
    Connected,
    Unavailable,
}
