mod common;

use std::fs;

use common::Device;
use tempfile::TempDir;
use zero_one_lib::db::paths::{DB_BACKUP_FILE_NAME, SYNC_MARKER_FILE_NAME};
use zero_one_lib::dto::sync::{SyncDirection, SyncResultKind};
use zero_one_lib::dto::workspace::WorkspaceKind;
use zero_one_lib::services::agent::AgentHub;
use zero_one_lib::services::sync::{self, SyncGate};
use zero_one_lib::services::workspace::WorkspaceService;

/// 两台设备经同一个云盘目录往返同步：A 推送 → B 拉取 → B 推送 → A 拉取。
/// 只走公开 API，覆盖路径解析、迁移建库与同步编排（含换库时关池与重连）。
#[tokio::test]
async fn two_devices_sync_through_shared_remote() {
    let device_a = Device::new().await;
    let device_b = Device::new().await;
    let remote = TempDir::new().unwrap();
    let remote_str = remote.path().to_string_lossy().into_owned();
    // 与应用一致：push/pull 必须经闸门串行
    let gate = SyncGate::new();

    // A：写入数据，选定空云盘目录（写入标记），推送
    device_a.add_marker("alpha").await;
    device_a.add_marker("beta").await;
    sync::set_remote_dir(&device_a.paths, remote_str.clone())
        .await
        .unwrap();
    assert!(remote.path().join(SYNC_MARKER_FILE_NAME).exists());

    let pushed = gate
        .run(sync::push(&device_a.db, &device_a.paths))
        .await
        .unwrap();
    assert_eq!(pushed.last_direction, Some(SyncDirection::Push));
    assert_eq!(pushed.last_status, Some(SyncResultKind::Success));
    assert!(pushed.snapshot_name.is_some());

    // B：已有带标记的目录直接复用；B 本机的数据会被云盘覆盖，并留下备份
    device_b.add_marker("local-only").await;
    sync::set_remote_dir(&device_b.paths, remote_str.clone())
        .await
        .unwrap();
    let workspaces_b = WorkspaceService::new(device_b.db.clone(), device_b.paths.clone());
    let agent_b = AgentHub::new();
    let pulled = gate
        .run(sync::pull(
            &device_b.db,
            &device_b.paths,
            &workspaces_b,
            &agent_b,
        ))
        .await
        .unwrap();
    assert_eq!(pulled.last_direction, Some(SyncDirection::Pull));
    assert_eq!(pulled.last_status, Some(SyncResultKind::Success));
    assert_eq!(device_b.marker_names().await, vec!["alpha", "beta"]);
    assert!(device_b.paths.data_dir.join(DB_BACKUP_FILE_NAME).exists());
    assert!(device_b.db.is_connected().await, "拉取后应已重连");
    let list = workspaces_b.list().await.unwrap();
    assert_eq!(list[0].kind, WorkspaceKind::Default);
    assert_eq!(list[0].id, "default");
    assert!(list[0].available);

    // B：新增数据并推送，A 应能看到云盘出现了别的最新快照
    device_b.add_marker("gamma").await;
    gate.run(sync::push(&device_b.db, &device_b.paths))
        .await
        .unwrap();
    let preview = sync::preview(&device_a.paths).await.unwrap();
    assert_eq!(preview.remote_changed, Some(true));
    assert!(preview.snapshots.len() >= 2);

    // A：拉取后拿到 B 的新数据，且同步基准被刷新
    let workspaces_a = WorkspaceService::new(device_a.db.clone(), device_a.paths.clone());
    let agent_a = AgentHub::new();
    gate.run(sync::pull(
        &device_a.db,
        &device_a.paths,
        &workspaces_a,
        &agent_a,
    ))
    .await
    .unwrap();
    let preview = sync::preview(&device_a.paths).await.unwrap();
    assert_eq!(preview.local_changed, Some(false));
    assert_eq!(
        device_a.marker_names().await,
        vec!["alpha", "beta", "gamma"]
    );
    let preview = sync::preview(&device_a.paths).await.unwrap();
    assert_eq!(preview.remote_changed, Some(false));

    let data = sync::get_data(&device_a.paths).await.unwrap();
    assert_eq!(data.remote_data_dir, remote_str);
    assert_eq!(data.last_direction, Some(SyncDirection::Pull));

    device_a.shutdown().await;
    device_b.shutdown().await;
}

/// 云盘目录里没有快照时拉取失败：本机数据完全不动，失败状态写回 sync.json
#[tokio::test]
async fn pull_without_snapshot_leaves_local_data_untouched() {
    let device = Device::new().await;
    let remote = TempDir::new().unwrap();
    device.add_marker("keep-me").await;
    sync::set_remote_dir(&device.paths, remote.path().to_string_lossy().into_owned())
        .await
        .unwrap();

    let workspaces = WorkspaceService::new(device.db.clone(), device.paths.clone());
    let agent = AgentHub::new();
    let err = sync::pull(&device.db, &device.paths, &workspaces, &agent)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("没有任何快照"));

    assert_eq!(device.marker_names().await, vec!["keep-me"]);
    let data = sync::get_data(&device.paths).await.unwrap();
    assert_eq!(data.last_status, Some(SyncResultKind::Failed));
    assert!(data.error_message.is_some());
    // 未换库就不应产生备份
    assert!(!device.paths.data_dir.join(DB_BACKUP_FILE_NAME).exists());

    // 目录内容也不应被改动
    assert_eq!(fs::read_dir(remote.path()).unwrap().count(), 1);
    device.shutdown().await;
}

/// 云盘目录不能落在用户数据根内
#[tokio::test]
async fn remote_dir_cannot_be_inside_user_data_root() {
    let device = Device::new().await;
    let nested = device.paths.user_dir.join("cloud");
    fs::create_dir_all(&nested).unwrap();
    let err = sync::set_remote_dir(&device.paths, nested.to_string_lossy().into_owned())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("用户数据目录"));
    device.shutdown().await;
}
