-- 0007_workspace_archived：归档工作区仍保留登记、路径映射与对话，只从列表中隐藏
ALTER TABLE workspaces ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
