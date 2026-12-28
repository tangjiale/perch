-- 为 Agent Hub 项目与共享会话补充置顶、归档字段。
ALTER TABLE agent_hub_projects ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agent_hub_projects ADD COLUMN pinned_at INTEGER;
ALTER TABLE agent_hub_projects ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agent_hub_conversations ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agent_hub_conversations ADD COLUMN pinned_at INTEGER;
