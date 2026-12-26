-- 0004_workspace_millis：工作区时间改为 Unix 毫秒时间戳
CREATE TABLE workspaces_millis (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('default', 'user')),
    settings TEXT NOT NULL DEFAULT '{}',
    created_at INTEGER NOT NULL,
    last_opened_at INTEGER NOT NULL
);

INSERT INTO workspaces_millis (id, name, kind, settings, created_at, last_opened_at)
SELECT
    id,
    name,
    kind,
    settings,
    COALESCE(CAST(ROUND(unixepoch(created_at, 'subsec') * 1000) AS INTEGER), 0),
    COALESCE(CAST(ROUND(unixepoch(last_opened_at, 'subsec') * 1000) AS INTEGER), 0)
FROM workspaces;

DROP TABLE workspaces;
ALTER TABLE workspaces_millis RENAME TO workspaces;
