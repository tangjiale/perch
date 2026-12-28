-- 为 Agent Hub 会话补充协作执行模型（与规划/直跑模型配对）与自动交接开关。
ALTER TABLE agent_hub_conversations ADD COLUMN exec_connection_id TEXT;
ALTER TABLE agent_hub_conversations ADD COLUMN exec_model_id TEXT;
ALTER TABLE agent_hub_conversations ADD COLUMN exec_effort TEXT;
ALTER TABLE agent_hub_conversations ADD COLUMN exec_fast_mode INTEGER NOT NULL DEFAULT 0;
ALTER TABLE agent_hub_conversations ADD COLUMN auto_handoff INTEGER NOT NULL DEFAULT 0;
