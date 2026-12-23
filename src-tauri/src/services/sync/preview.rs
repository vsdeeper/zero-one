use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Utc};

use crate::db::paths::ResolvedPaths;
use crate::dto::sync::SyncPreviewDto;
use crate::error::AppResult;

use super::data::SyncData;
use super::engine::read_dir_names;
use super::snapshot;

/// 读取云盘同步预览：目录缺失时不报错，用标志位返回，由弹窗提示并禁用确认
pub(super) fn preview(paths: &ResolvedPaths) -> AppResult<SyncPreviewDto> {
    let data = SyncData::load(&paths.sync_path);
    let remote_dir = PathBuf::from(data.remote_data_dir.trim());
    let remote_dir_exists = remote_dir.is_dir();
    let local_db_modified = paths
        .target
        .file_path()
        .and_then(local_data_mtime)
        .map(DateTime::<Utc>::from);

    let mut snapshots = Vec::new();
    let mut latest_snapshot = None;
    let mut prunable_snapshots = Vec::new();

    if remote_dir_exists {
        let names = read_dir_names(&remote_dir);

        snapshots = names
            .iter()
            .filter(|name| snapshot::snapshot_sort_key(name).is_some())
            .cloned()
            .collect();
        snapshots.sort_by(|a, b| {
            let key_a = snapshot::snapshot_sort_key(a).expect("已过滤为合法快照");
            let key_b = snapshot::snapshot_sort_key(b).expect("已过滤为合法快照");
            key_a.cmp(&key_b)
        });

        latest_snapshot = snapshot::pick_latest(&names);
        prunable_snapshots = snapshot::prunable(&names, snapshot::SNAPSHOT_KEEP - 1);
    }

    let baseline = data.baseline.as_ref();
    let local_changed = baseline
        .zip(local_db_modified)
        .map(|(baseline, modified)| modified > baseline.local_modified);
    let remote_changed = baseline.filter(|_| remote_dir_exists).map(|baseline| {
        latest_snapshot
            .as_ref()
            .is_some_and(|name| *name != baseline.snapshot_name)
    });

    Ok(SyncPreviewDto {
        remote_dir: data.remote_data_dir,
        remote_dir_exists,
        local_db_modified,
        snapshots,
        latest_snapshot,
        local_changed,
        remote_changed,
        prunable_snapshots,
        snapshot_keep: snapshot::SNAPSHOT_KEEP,
    })
}

/// 读取本地库最后修改时间：取主库与非空 WAL 的较大值。
/// 数据可能仍停留在 WAL、主库未合并；空 WAL 是打开连接时新建的，不代表写入
pub(super) fn local_data_mtime(local_db: &Path) -> Option<SystemTime> {
    let wal = PathBuf::from(format!("{}-wal", local_db.to_string_lossy()));
    let wal_mtime = fs::symlink_metadata(&wal)
        .ok()
        .filter(|meta| meta.len() > 0)
        .and_then(|meta| meta.modified().ok());
    let db_mtime = fs::symlink_metadata(local_db).ok()?.modified().ok();
    db_mtime.max(wal_mtime)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::db::paths::{DbTarget, DB_FILE_NAME, SYNCABLE_DIR_NAME};

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("sync-preview-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 写一份指向 remote 的 sync.json，并构造路径集合
    fn build(app_dir: &Path, remote: &Path) -> ResolvedPaths {
        let data_dir = app_dir.join(SYNCABLE_DIR_NAME);
        std::fs::create_dir_all(&data_dir).unwrap();
        let sync_path = app_dir.join("sync.json");
        SyncData::new(remote.to_string_lossy().to_string())
            .save(&sync_path)
            .unwrap();
        ResolvedPaths {
            app_dir: app_dir.to_path_buf(),
            data_dir: data_dir.clone(),
            target: DbTarget::File(data_dir.join(DB_FILE_NAME)),
            sync_path,
            agent_db_path: app_dir.join("agent.db"),
            default_workspace_dir: app_dir.join("workspaces").join("default"),
        }
    }

    #[test]
    fn reports_local_db_modified_time() {
        let base = temp_dir("local-time");
        let remote = base.join("remote");
        std::fs::create_dir_all(&remote).unwrap();
        let paths = build(&base, &remote);
        let local_db = paths.data_dir.join(DB_FILE_NAME);
        std::fs::write(&local_db, b"x").unwrap();

        let dto = preview(&paths).unwrap();

        let expected =
            DateTime::<Utc>::from(std::fs::metadata(&local_db).unwrap().modified().unwrap());
        assert_eq!(dto.local_db_modified, Some(expected));

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn takes_newer_of_db_and_wal_modified() {
        let base = temp_dir("wal-time");
        let remote = base.join("remote");
        std::fs::create_dir_all(&remote).unwrap();
        let paths = build(&base, &remote);
        let local_db = paths.data_dir.join(DB_FILE_NAME);
        std::fs::write(&local_db, b"x").unwrap();
        let wal = PathBuf::from(format!("{}-wal", local_db.to_string_lossy()));
        std::fs::write(&wal, b"w").unwrap();

        let dto = preview(&paths).unwrap();

        let expected = [&local_db, &wal]
            .iter()
            .filter_map(|path| std::fs::metadata(path).unwrap().modified().ok())
            .map(DateTime::<Utc>::from)
            .max()
            .unwrap();
        assert_eq!(dto.local_db_modified, Some(expected));

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn ignores_empty_wal() {
        let base = temp_dir("empty-wal");
        let remote = base.join("remote");
        std::fs::create_dir_all(&remote).unwrap();
        let paths = build(&base, &remote);
        let local_db = paths.data_dir.join(DB_FILE_NAME);
        std::fs::write(&local_db, b"x").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let wal = PathBuf::from(format!("{}-wal", local_db.to_string_lossy()));
        std::fs::write(&wal, b"").unwrap();

        let dto = preview(&paths).unwrap();

        let expected =
            DateTime::<Utc>::from(std::fs::metadata(&local_db).unwrap().modified().unwrap());
        assert_eq!(dto.local_db_modified, Some(expected));

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn lists_snapshots_sorted_and_picks_latest() {
        let base = temp_dir("sorted");
        let remote = base.join("remote");
        std::fs::create_dir_all(&remote).unwrap();
        for name in [
            "app-20261203-1000.db",
            "app-20261201-1000.db",
            "app-20261205-1000.db",
        ] {
            std::fs::write(remote.join(name), b"x").unwrap();
        }

        let dto = preview(&build(&base, &remote)).unwrap();

        assert!(dto.remote_dir_exists);
        assert_eq!(
            dto.snapshots,
            vec![
                "app-20261201-1000.db".to_string(),
                "app-20261203-1000.db".to_string(),
                "app-20261205-1000.db".to_string(),
            ]
        );
        assert_eq!(
            dto.latest_snapshot,
            Some("app-20261205-1000.db".to_string())
        );
        assert_eq!(dto.snapshot_keep, 3);
        // 没有同步基准时无法判断哪一侧有改动
        assert_eq!(dto.local_changed, None);
        assert_eq!(dto.remote_changed, None);

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn predicts_prunable_after_push() {
        let base = temp_dir("prune");
        let remote = base.join("remote");
        std::fs::create_dir_all(&remote).unwrap();
        for name in [
            "app-20261201-1000.db",
            "app-20261202-1000.db",
            "app-20261203-1000.db",
        ] {
            std::fs::write(remote.join(name), b"x").unwrap();
        }

        let dto = preview(&build(&base, &remote)).unwrap();

        // 当前 3 份，推送后变 4 份只留 3，最旧 1 份将被清理
        assert_eq!(
            dto.prunable_snapshots,
            vec!["app-20261201-1000.db".to_string()]
        );

        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn handles_missing_remote_dir() {
        let base = temp_dir("missing");
        let remote = base.join("not-exist");

        let dto = preview(&build(&base, &remote)).unwrap();

        assert!(!dto.remote_dir_exists);
        assert!(dto.snapshots.is_empty());
        assert_eq!(dto.latest_snapshot, None);
        assert!(dto.prunable_snapshots.is_empty());

        std::fs::remove_dir_all(&base).unwrap();
    }
}
