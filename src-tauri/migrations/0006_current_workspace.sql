-- 0006_current_workspace：记住当前选中的工作区，随主库同步
CREATE TABLE current_workspace (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    workspace_id TEXT NOT NULL,
    FOREIGN KEY (workspace_id) REFERENCES workspaces(id)
);
