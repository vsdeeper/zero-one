-- 0005_agent_sessions：会话、条目、计划记录与用量；计划正文仍在本机文件
CREATE TABLE agent_sessions (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL UNIQUE,
    provider_id TEXT,
    model TEXT,
    mode TEXT NOT NULL DEFAULT 'execute' CHECK (mode IN ('execute', 'ask', 'plan')),
    reasoning_enabled INTEGER NOT NULL DEFAULT 1,
    reasoning_effort TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (workspace_id) REFERENCES workspaces(id)
);

CREATE TABLE agent_items (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    parent_agent_id TEXT,
    seq INTEGER NOT NULL,
    turn_id INTEGER NOT NULL,
    kind TEXT NOT NULL,
    payload TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    UNIQUE (session_id, agent_id, seq),
    FOREIGN KEY (session_id) REFERENCES agent_sessions(id)
);

CREATE INDEX idx_agent_items_session_seq ON agent_items (session_id, agent_id, seq);
CREATE INDEX idx_agent_items_session_turn ON agent_items (session_id, agent_id, turn_id);

CREATE TABLE plans (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    workspace_id TEXT NOT NULL,
    title TEXT NOT NULL,
    summary TEXT NOT NULL,
    status TEXT NOT NULL CHECK (status IN ('pending', 'running', 'completed', 'discarded')),
    submitted INTEGER NOT NULL DEFAULT 0,
    submitted_hash TEXT,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES agent_sessions(id)
);

CREATE INDEX idx_plans_session ON plans (session_id, agent_id, updated_at);

CREATE TABLE agent_usage (
    id TEXT PRIMARY KEY,
    session_id TEXT NOT NULL,
    agent_id TEXT NOT NULL,
    turn_id INTEGER NOT NULL,
    input_tokens INTEGER NOT NULL,
    output_tokens INTEGER NOT NULL,
    cache_hit_tokens INTEGER,
    cache_miss_tokens INTEGER,
    occupancy TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    FOREIGN KEY (session_id) REFERENCES agent_sessions(id)
);

CREATE INDEX idx_agent_usage_session ON agent_usage (session_id, agent_id, created_at);
