use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 同步方向，与界面按钮一一对应
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "../../src/lib/api/bindings/SyncDirection.ts")]
pub enum SyncDirection {
    Push,
    Pull,
}

/// 同步结果
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export, export_to = "../../src/lib/api/bindings/SyncResultKind.ts")]
pub enum SyncResultKind {
    Success,
    Failed,
}

/// 跨 IPC 返回的同步数据：云盘目录配置 + 最近一次同步状态。
/// 与 `sync.json` 的持久化结构分离，存储字段演进不会直接改变前端契约。
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/SyncDataDto.ts")]
pub struct SyncDataDto {
    pub remote_data_dir: String,
    #[ts(optional = nullable)]
    pub last_direction: Option<SyncDirection>,
    #[ts(optional = nullable)]
    pub last_status: Option<SyncResultKind>,
    /// 最近同步时间，Unix 毫秒时间戳
    #[ts(optional = nullable, type = "number | null")]
    pub last_synced_at: Option<i64>,
    #[ts(optional = nullable)]
    pub snapshot_name: Option<String>,
    #[ts(optional = nullable)]
    pub error_message: Option<String>,
    /// 最近一次写入/拉取快照时记录的 schema 版本，用于阻止旧版应用拉取新版库
    #[ts(optional = nullable)]
    pub schema_version: Option<u32>,
}

/// 同步确认弹窗的预览数据：云盘实况 + 本次操作影响，只读不写任何文件
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/SyncPreviewDto.ts")]
pub struct SyncPreviewDto {
    pub remote_dir: String,
    pub remote_dir_exists: bool,
    /// 本地库最后修改时间，Unix 毫秒时间戳；取主库与非空 WAL 文件修改时间的较大值
    #[ts(optional = nullable, type = "number | null")]
    pub local_db_modified: Option<i64>,
    /// 云盘快照，按时间升序（旧 → 新）
    pub snapshots: Vec<String>,
    /// 云盘最新快照，拉取时将使用它；文件名即推送时间
    pub latest_snapshot: Option<String>,
    /// 上次成功同步后本机库是否有写入；无同步基准或读不到本地库时为 null
    #[ts(optional = nullable)]
    pub local_changed: Option<bool>,
    /// 上次成功同步后云盘是否出现了别的最新快照；无同步基准或云盘目录不可用时为 null
    #[ts(optional = nullable)]
    pub remote_changed: Option<bool>,
    /// 推送后预计被清理的旧快照（推送会新增一份，故按保留份数减一推算）
    pub prunable_snapshots: Vec<String>,
    pub snapshot_keep: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dto_optionals_are_nullable() {
        let dto = SyncDataDto {
            remote_data_dir: "D:/cloud".to_string(),
            last_direction: None,
            last_status: None,
            last_synced_at: None,
            snapshot_name: None,
            error_message: None,
            schema_version: None,
        };
        let value = serde_json::to_value(dto).unwrap();

        assert_eq!(value["remoteDataDir"], "D:/cloud");
        // ts-rs 生成的是 `?: T | null`，运行时与类型一致
        assert!(value["lastDirection"].is_null());
        assert!(value["schemaVersion"].is_null());
    }
}
