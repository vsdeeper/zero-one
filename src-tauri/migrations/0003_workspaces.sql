-- 0003_workspaces：主库中的工作区登记；本机绝对路径不入库
CREATE TABLE IF NOT EXISTS workspaces (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('default', 'user')),
    settings TEXT NOT NULL DEFAULT '{}',
    created_at TEXT NOT NULL,
    last_opened_at TEXT NOT NULL
);
