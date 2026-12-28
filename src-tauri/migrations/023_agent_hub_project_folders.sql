-- 重建 agent_hub_projects：移除 canonical_root 唯一约束并增加多源文件夹列表 workspace_roots_json。
CREATE TABLE IF NOT EXISTS agent_hub_projects_v23 (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  canonical_root TEXT NOT NULL,
  workspace_roots_json TEXT NOT NULL DEFAULT '[]',
  git_root TEXT,
  linked_project_id TEXT,
  default_roles_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

INSERT INTO agent_hub_projects_v23 (
  id, name, canonical_root, workspace_roots_json, git_root, linked_project_id, default_roles_json, created_at, updated_at
)
SELECT
  id,
  name,
  canonical_root,
  CASE WHEN canonical_root != '' THEN json_array(canonical_root) ELSE '[]' END,
  git_root,
  linked_project_id,
  default_roles_json,
  created_at,
  updated_at
FROM agent_hub_projects;

DROP TABLE agent_hub_projects;
ALTER TABLE agent_hub_projects_v23 RENAME TO agent_hub_projects;
