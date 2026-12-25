//! 集成测试公共辅助：每台“设备”拥有独立的临时应用目录、用户数据目录与文件库。
//! 集成测试只能看到库的公开 API，`DbTarget::Memory` 仅限单元测试，因此统一用文件库。
// 每个测试文件是独立 crate，只会用到其中一部分辅助
#![allow(dead_code)]

use std::fs;

use tempfile::TempDir;
use zero_one_lib::db::manager::DbManager;
use zero_one_lib::db::paths::{resolve_paths, ResolvedPaths};

/// 一台模拟设备：临时应用数据根 + 用户数据根 + 已迁移的文件库
pub struct Device {
    // 持有目录所有权，Device 释放时才清理
    _root: TempDir,
    pub paths: ResolvedPaths,
    pub db: DbManager,
}

impl Device {
    pub async fn new() -> Self {
        let root = TempDir::new().expect("创建临时应用目录失败");
        let app_dir = root.path().join("app");
        let user_dir = root.path().join("user");
        fs::create_dir_all(&app_dir).expect("创建临时应用数据根失败");
        let paths = resolve_paths(&app_dir, &user_dir).expect("解析应用路径失败");
        let db = DbManager::new(paths.target.clone());
        db.connect().await.expect("建库与迁移失败");
        Self {
            _root: root,
            paths,
            db,
        }
    }

    /// 写入一条同步探针，用来确认库内容随快照往返
    pub async fn add_marker(&self, name: &str) {
        let pool = self.db.get_pool().await.expect("数据库未连接");
        sqlx::query("CREATE TABLE IF NOT EXISTS sync_markers (name TEXT PRIMARY KEY NOT NULL)")
            .execute(&pool)
            .await
            .expect("创建同步探针表失败");
        sqlx::query("INSERT INTO sync_markers (name) VALUES (?)")
            .bind(name)
            .execute(&pool)
            .await
            .expect("写入同步探针失败");
    }

    /// 当前全部探针名称，已排序以免依赖返回顺序
    pub async fn marker_names(&self) -> Vec<String> {
        let pool = self.db.get_pool().await.expect("数据库未连接");
        let exists: Option<(i64,)> = sqlx::query_as(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'sync_markers'",
        )
        .fetch_optional(&pool)
        .await
        .expect("检查同步探针表失败");
        if exists.is_none() {
            return Vec::new();
        }
        let mut names: Vec<String> = sqlx::query_scalar("SELECT name FROM sync_markers")
            .fetch_all(&pool)
            .await
            .expect("读取同步探针失败");
        names.sort();
        names
    }

    /// 先关池释放文件占用，Windows 上才能随后清理临时目录
    pub async fn shutdown(self) {
        self.db.close().await.expect("关闭连接池失败");
    }
}
