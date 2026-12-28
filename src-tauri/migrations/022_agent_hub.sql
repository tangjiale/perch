CREATE TABLE IF NOT EXISTS agent_hub_projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  canonical_root TEXT NOT NULL UNIQUE,
  git_root TEXT,
  linked_project_id TEXT,
  default_roles_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_hub_conversations (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES agent_hub_projects(id) ON DELETE CASCADE,
  workspace_path TEXT NOT NULL,
  title TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'ready',
  mode TEXT NOT NULL DEFAULT 'direct',
  permission_mode TEXT NOT NULL DEFAULT 'default',
  objective TEXT NOT NULL DEFAULT '',
  pinned_constraints_json TEXT NOT NULL DEFAULT '[]',
  accepted_plan_md TEXT,
  accepted_plan_version INTEGER NOT NULL DEFAULT 0,
  active_connection_id TEXT,
  active_model_id TEXT,
  active_effort TEXT,
  active_fast_mode INTEGER NOT NULL DEFAULT 0,
  next_seq INTEGER NOT NULL DEFAULT 1,
  revision INTEGER NOT NULL DEFAULT 1,
  archived INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_agent_hub_conversations_project ON agent_hub_conversations(project_id, archived, updated_at DESC);

CREATE TABLE IF NOT EXISTS agent_hub_messages (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES agent_hub_conversations(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  role TEXT NOT NULL,
  connection_id TEXT,
  agent_type TEXT,
  run_id TEXT,
  content TEXT NOT NULL,
  message_kind TEXT NOT NULL DEFAULT 'text',
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL,
  UNIQUE(conversation_id, seq)
);
CREATE INDEX IF NOT EXISTS idx_agent_hub_messages_conv_seq ON agent_hub_messages(conversation_id, seq);

CREATE TABLE IF NOT EXISTS agent_hub_connections (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  agent_type TEXT NOT NULL,
  display_name TEXT NOT NULL,
  binary_path TEXT,
  detected_version TEXT,
  account_label TEXT,
  host_connection_id TEXT,
  capabilities_json TEXT NOT NULL DEFAULT '{}',
  config_json TEXT NOT NULL DEFAULT '{}',
  enabled INTEGER NOT NULL DEFAULT 1,
  visible_in_bar INTEGER NOT NULL DEFAULT 1,
  sort_order INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS agent_hub_native_bindings (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES agent_hub_conversations(id) ON DELETE CASCADE,
  connection_id TEXT NOT NULL,
  workspace_path TEXT NOT NULL,
  generation INTEGER NOT NULL DEFAULT 1,
  native_session_id TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'active',
  accepted_seq INTEGER NOT NULL DEFAULT 0,
  acknowledged_seq INTEGER NOT NULL DEFAULT 0,
  model_id TEXT,
  last_seen_at INTEGER NOT NULL,
  UNIQUE(conversation_id, connection_id, workspace_path, generation)
);

CREATE TABLE IF NOT EXISTS agent_hub_runs (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES agent_hub_conversations(id) ON DELETE CASCADE,
  binding_id TEXT,
  connection_id TEXT NOT NULL,
  agent_type TEXT NOT NULL,
  native_turn_id TEXT,
  dispatch_key TEXT NOT NULL UNIQUE,
  stage TEXT NOT NULL,
  status TEXT NOT NULL,
  requested_model TEXT,
  actual_model TEXT,
  effort TEXT,
  fast_mode INTEGER NOT NULL DEFAULT 0,
  handoff_json TEXT,
  git_head TEXT,
  diff_stat TEXT,
  usage_json TEXT,
  error_code TEXT,
  error_message TEXT,
  started_at INTEGER NOT NULL,
  ended_at INTEGER
);
CREATE INDEX IF NOT EXISTS idx_agent_hub_runs_conv ON agent_hub_runs(conversation_id, started_at DESC);

CREATE TABLE IF NOT EXISTS agent_hub_events (
  id TEXT PRIMARY KEY,
  conversation_id TEXT NOT NULL REFERENCES agent_hub_conversations(id) ON DELETE CASCADE,
  run_id TEXT,
  seq INTEGER NOT NULL,
  native_dedup_key TEXT,
  event_type TEXT NOT NULL,
  payload_json TEXT NOT NULL DEFAULT '{}',
  created_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX IF NOT EXISTS idx_agent_hub_events_dedup ON agent_hub_events(conversation_id, native_dedup_key) WHERE native_dedup_key IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_agent_hub_events_conv_seq ON agent_hub_events(conversation_id, seq);

CREATE TABLE IF NOT EXISTS agent_hub_usage_snapshots (
  id TEXT PRIMARY KEY,
  connection_id TEXT NOT NULL,
  account_key TEXT NOT NULL DEFAULT 'default',
  metric_kind TEXT NOT NULL,
  window_key TEXT NOT NULL,
  window_label TEXT NOT NULL,
  value REAL,
  unit TEXT NOT NULL DEFAULT '',
  direction TEXT NOT NULL DEFAULT 'used',
  reset_at TEXT,
  source_kind TEXT NOT NULL DEFAULT 'native',
  confidence TEXT NOT NULL DEFAULT 'unknown',
  status TEXT NOT NULL DEFAULT 'unavailable',
  observed_at INTEGER NOT NULL,
  UNIQUE(connection_id, account_key, metric_kind, window_key)
);
