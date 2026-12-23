mod common;

use std::fs;
use std::path::Path;

use common::Device;
use zero_one_lib::db::manager::supported_schema_version;

/// 迁移文件名形如 `0001_init.sql`，取前缀数字作为版本
fn migration_versions() -> Vec<u32> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
    let mut versions: Vec<u32> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".sql"))
        .map(|name| {
            name.split('_')
                .next()
                .and_then(|prefix| prefix.parse::<u32>().ok())
                .unwrap_or_else(|| panic!("迁移文件名需以数字版本开头: {name}"))
        })
        .collect();
    versions.sort_unstable();
    versions
}

#[test]
fn migration_files_have_unique_versions_and_match_supported_version() {
    let versions = migration_versions();
    assert!(!versions.is_empty(), "migrations/ 下没有迁移文件");
    let mut deduped = versions.clone();
    deduped.dedup();
    assert_eq!(versions, deduped, "迁移版本号重复");
    // 新增迁移文件后若未重新编译（嵌入集合过期），这里会与最高版本不一致
    assert_eq!(*versions.last().unwrap(), supported_schema_version());
}

#[tokio::test]
async fn fresh_file_db_is_migrated_to_supported_version() {
    let device = Device::new().await;
    assert_eq!(
        device.db.schema_version().await.unwrap(),
        supported_schema_version()
    );

    // 重连会再次执行迁移，已应用的版本必须幂等跳过
    device.db.close().await.unwrap();
    device.db.connect().await.unwrap();
    assert_eq!(
        device.db.schema_version().await.unwrap(),
        supported_schema_version()
    );
    device.shutdown().await;
}

/// 关池后重新连接：数据在文件库里持久化，迁移重复执行不影响数据
#[tokio::test]
async fn data_survives_reconnect() {
    let device = Device::new().await;
    device.add_marker("持久化").await;

    device.db.close().await.unwrap();
    assert!(!device.db.is_connected().await);
    device.db.connect().await.unwrap();

    assert_eq!(device.marker_names().await, vec!["持久化"]);
    device.shutdown().await;
}
