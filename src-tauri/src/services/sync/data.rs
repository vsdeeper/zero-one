use std::fs;
use std::path::Path;

use chrono::Utc;
use serde::{Deserialize, Serialize};

use crate::dto::sync::{SyncDataDto, SyncDirection, SyncResultKind};
use crate::error::{AppError, AppResult};

/// 同步数据：云盘目录配置 + 最近一次同步状态，持久化在数据目录的 `sync.json`。
/// 与跨 IPC 的 `SyncDataDto` 分离，字段演进不影响前端契约。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncData {
    pub remote_data_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_direction: Option<SyncDirection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_status: Option<SyncResultKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snapshot_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schema_version: Option<u32>,
    /// 最近一次成功同步后两侧的状态；失败不覆盖，换云盘目录时清空
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baseline: Option<SyncBaseline>,
}

/// 同步基准：同步预览据此判断上次成功同步后哪一侧有改动。
/// 不比较两侧时间先后——快照名时间是推送时刻，本地库时间是数据写入时刻，两者不可比
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBaseline {
    /// 同步后云盘的最新快照；云盘最新快照换了名字即说明其他设备推送过
    pub snapshot_name: String,
    /// 同步后本地库的修改时间，Unix 毫秒时间戳；之后变晚即说明本机有写入
    pub local_modified: i64,
}

impl SyncData {
    /// 只有目录、无任何同步记录
    pub fn new(remote_data_dir: impl Into<String>) -> Self {
        Self {
            remote_data_dir: remote_data_dir.into(),
            last_direction: None,
            last_status: None,
            last_synced_at: None,
            snapshot_name: None,
            error_message: None,
            schema_version: None,
            baseline: None,
        }
    }

    /// 更新云盘目录，同步状态保持不变；换了目录时基准失效
    pub fn set_remote_dir(&mut self, remote_data_dir: String) {
        if self.remote_data_dir != remote_data_dir {
            self.baseline = None;
        }
        self.remote_data_dir = remote_data_dir;
    }

    /// 记录一次成功同步；local_modified 为同步后本地库修改时间，读不到时基准置空
    pub fn record_success(
        &mut self,
        direction: SyncDirection,
        snapshot_name: String,
        schema_version: Option<u32>,
        local_modified: Option<i64>,
    ) {
        self.baseline = local_modified.map(|local_modified| SyncBaseline {
            snapshot_name: snapshot_name.clone(),
            local_modified,
        });
        self.last_direction = Some(direction);
        self.last_status = Some(SyncResultKind::Success);
        self.last_synced_at = Some(now_millis());
        self.snapshot_name = Some(snapshot_name);
        self.error_message = None;
        self.schema_version = schema_version;
    }

    /// 记录一次失败同步；保留最近一次成功时的 schema 版本
    pub fn record_failure(&mut self, direction: SyncDirection, error: String) {
        self.last_direction = Some(direction);
        self.last_status = Some(SyncResultKind::Failed);
        self.last_synced_at = Some(now_millis());
        self.snapshot_name = None;
        self.error_message = Some(error);
    }

    /// 读取同步数据；`sync.json` 缺失或解析失败时用空目录
    pub fn load(sync_path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(sync_path) {
            match serde_json::from_str(&raw) {
                Ok(data) => return data,
                // 解析失败时保留原文件，避免用默认值覆盖用户配置
                Err(err) => tracing::warn!("sync.json 解析失败，本次使用默认配置: {err}"),
            }
        }
        Self::new("")
    }

    /// 写回同步数据：先写临时文件再 rename，避免崩溃留下半截 JSON
    pub fn save(&self, sync_path: &Path) -> AppResult<()> {
        let raw = serde_json::to_string_pretty(self).map_err(|e| AppError::Sync(e.to_string()))?;
        if let Some(parent) = sync_path.parent() {
            fs::create_dir_all(parent).map_err(|e| AppError::Sync(e.to_string()))?;
        }
        let tmp = sync_path.with_extension("json.tmp");
        fs::write(&tmp, raw).map_err(|e| AppError::Sync(e.to_string()))?;
        if let Err(err) = fs::rename(&tmp, sync_path) {
            let _ = fs::remove_file(&tmp);
            return Err(AppError::Sync(format!(
                "写入 {} 失败: {err}",
                sync_path.display()
            )));
        }
        Ok(())
    }

    /// 转为跨 IPC 的 DTO，映射集中在服务层，dto 保持叶子依赖
    pub fn to_dto(&self) -> SyncDataDto {
        SyncDataDto {
            remote_data_dir: self.remote_data_dir.clone(),
            last_direction: self.last_direction,
            last_status: self.last_status,
            last_synced_at: self.last_synced_at,
            snapshot_name: self.snapshot_name.clone(),
            error_message: self.error_message.clone(),
            schema_version: self.schema_version,
        }
    }
}

/// 当前时刻的 Unix 毫秒时间戳
fn now_millis() -> i64 {
    Utc::now().timestamp_millis()
}
