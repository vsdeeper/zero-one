//! 集成测试公共辅助：每台“设备”拥有独立的临时应用目录与文件库。
//! 集成测试只能看到库的公开 API，`DbTarget::Memory` 仅限单元测试，因此统一用文件库。
// 每个测试文件是独立 crate，只会用到其中一部分辅助
#![allow(dead_code)]

use tempfile::TempDir;
use zero_one_lib::db::manager::DbManager;
use zero_one_lib::db::paths::{resolve_paths, ResolvedPaths};
use zero_one_lib::dto::item::NewItemDto;
use zero_one_lib::services::item_service::ItemService;

/// 一台模拟设备：临时应用数据根 + 已迁移的文件库
pub struct Device {
    // 持有目录所有权，Device 释放时才清理
    _root: TempDir,
    pub paths: ResolvedPaths,
    pub db: DbManager,
}

impl Device {
    pub async fn new() -> Self {
        let root = TempDir::new().expect("创建临时应用目录失败");
        let paths = resolve_paths(root.path()).expect("解析应用路径失败");
        let db = DbManager::new(paths.target.clone());
        db.connect().await.expect("建库与迁移失败");
        Self {
            _root: root,
            paths,
            db,
        }
    }

    /// 经条目服务创建条目（走校验与仓储，与命令层调用路径一致）
    pub async fn add_item(&self, name: &str) {
        ItemService::new(&self.db)
            .create_item(NewItemDto {
                name: name.to_string(),
                note: String::new(),
            })
            .await
            .expect("创建条目失败");
    }

    /// 当前全部条目名称，已排序以免依赖返回顺序
    pub async fn item_names(&self) -> Vec<String> {
        let mut names: Vec<String> = ItemService::new(&self.db)
            .list_items()
            .await
            .expect("读取条目失败")
            .into_iter()
            .map(|item| item.name)
            .collect();
        names.sort();
        names
    }

    /// 先关池释放文件占用，Windows 上才能随后清理临时目录
    pub async fn shutdown(self) {
        self.db.close().await.expect("关闭连接池失败");
    }
}
