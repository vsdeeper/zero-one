mod config;
mod data;
mod engine;
mod gate;
mod mirror;
mod preview;
mod snapshot;

pub use engine::{pull, push};
pub use gate::SyncGate;

use crate::db::paths::ResolvedPaths;
use crate::dto::sync::{SyncDataDto, SyncPreviewDto};
use crate::error::{AppError, AppResult};

/// 读取同步数据（纯读，不写文件）
pub async fn get_data(paths: &ResolvedPaths) -> AppResult<SyncDataDto> {
    let paths = paths.clone();
    blocking(move || config::get_data(&paths)).await
}

/// 更新云盘同步目录，校验通过后落盘
pub async fn set_remote_dir(paths: &ResolvedPaths, raw: String) -> AppResult<SyncDataDto> {
    let paths = paths.clone();
    blocking(move || config::set_remote_dir(&paths, &raw)).await
}

/// 读取同步预览（云盘快照实况 + 本次操作影响），只读不写
pub async fn preview(paths: &ResolvedPaths) -> AppResult<SyncPreviewDto> {
    let paths = paths.clone();
    blocking(move || preview::preview(&paths)).await
}

/// 在阻塞线程池执行文件 IO：云盘占位符读取会触发按需下载，可能长时间阻塞，不能占住 async worker
async fn blocking<T, F>(task: F) -> AppResult<T>
where
    T: Send + 'static,
    F: FnOnce() -> AppResult<T> + Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|err| AppError::Sync(format!("同步任务异常中断: {err}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn blocking_passes_through_task_result() {
        assert_eq!(blocking(|| Ok(7)).await.unwrap(), 7);

        let err = blocking::<(), _>(|| Err(AppError::Sync("原始错误".into())))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("原始错误"));
    }

    /// 阻塞任务 panic 时转成同步错误，而不是让 async 侧 panic 或挂起
    #[tokio::test]
    async fn blocking_maps_panic_to_sync_error() {
        let err = blocking::<(), _>(|| panic!("云盘读取崩溃"))
            .await
            .unwrap_err();

        assert!(matches!(err, AppError::Sync(_)));
        assert!(err.to_string().contains("同步任务异常中断"));
    }
}
