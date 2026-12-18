mod common;

use common::Device;
use zero_one_lib::dto::item::NewItemDto;
use zero_one_lib::error::AppError;
use zero_one_lib::services::item_service::ItemService;

#[tokio::test]
async fn create_list_delete_roundtrip() {
    let device = Device::new().await;
    let service = ItemService::new(&device.db);

    let created = service
        .create_item(NewItemDto {
            name: "  示例  ".to_string(),
            note: "  备注  ".to_string(),
        })
        .await
        .unwrap();
    // 入库前应 trim
    assert_eq!(created.name, "示例");
    assert_eq!(created.note, "备注");
    device.add_item("另一个").await;
    assert_eq!(device.item_names().await, vec!["另一个", "示例"]);

    let affected = service.delete_item(&created.id).await.unwrap();
    assert_eq!(affected, 1);
    assert_eq!(device.item_names().await, vec!["另一个"]);

    device.shutdown().await;
}

#[tokio::test]
async fn rejects_invalid_input_without_touching_db() {
    let device = Device::new().await;
    let service = ItemService::new(&device.db);

    let empty = service
        .create_item(NewItemDto {
            name: "   ".to_string(),
            note: String::new(),
        })
        .await;
    assert!(matches!(empty, Err(AppError::InvalidArgument(_))));

    let bad_id = service.delete_item("not-a-uuid").await;
    assert!(matches!(bad_id, Err(AppError::InvalidArgument(_))));

    assert!(device.item_names().await.is_empty());
    device.shutdown().await;
}

/// 关池后重新连接：数据在文件库里持久化，迁移重复执行不影响数据
#[tokio::test]
async fn data_survives_reconnect() {
    let device = Device::new().await;
    device.add_item("持久化").await;

    device.db.close().await.unwrap();
    assert!(!device.db.is_connected().await);
    device.db.connect().await.unwrap();

    assert_eq!(device.item_names().await, vec!["持久化"]);
    device.shutdown().await;
}
