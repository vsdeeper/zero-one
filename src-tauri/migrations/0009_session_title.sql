-- 0009_session_title：会话页头标题随库保存；缺省为空，界面回落聊天或工作区名
ALTER TABLE agent_sessions ADD COLUMN title TEXT;
