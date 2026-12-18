-- 0001_init：示例条目表（SQLite 方言）
-- 新增表请追加 0002_xxx.sql 等新迁移文件，不要改动已有文件
CREATE TABLE IF NOT EXISTS items (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP
);
