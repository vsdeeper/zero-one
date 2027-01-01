-- no-transaction
-- 0008_chat_workspace：内置工作区的 id 与 kind 从 default 改为 chat；会话、计划与当前选中一起改写
-- 外键开启时不能改被引用的主键，因此在事务外关闭外键后重建 workspaces

PRAGMA foreign_keys = OFF;

BEGIN;

CREATE TABLE workspaces_chat (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('chat', 'user')),
    settings TEXT NOT NULL DEFAULT '{}',
    archived INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_opened_at INTEGER NOT NULL
);

INSERT INTO workspaces_chat (id, name, kind, settings, archived, created_at, last_opened_at)
SELECT
    CASE WHEN id = 'default' OR kind = 'default' THEN 'chat' ELSE id END,
    name,
    CASE WHEN kind = 'default' THEN 'chat' ELSE kind END,
    settings,
    archived,
    created_at,
    last_opened_at
FROM workspaces;

UPDATE agent_sessions
SET workspace_id = 'chat'
WHERE workspace_id = 'default';

UPDATE plans
SET workspace_id = 'chat'
WHERE workspace_id = 'default';

UPDATE current_workspace
SET workspace_id = 'chat'
WHERE workspace_id = 'default';

DROP TABLE workspaces;
ALTER TABLE workspaces_chat RENAME TO workspaces;

COMMIT;

PRAGMA foreign_keys = ON;
