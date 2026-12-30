use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubCapabilities {
    pub structured_events: bool,
    pub session_resume: bool,
    pub model_list: bool,
    pub model_switch: bool,
    pub effort: bool,
    pub effort_levels: Vec<String>,
    pub fast_mode: bool,
    pub permission_callback: bool,
    pub readonly: bool,
    pub cancel_and_drain: bool,
    pub account: bool,
    pub quota: bool,
    pub token_usage: bool,
    pub tool_events: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubProject {
    pub id: String,
    pub name: String,
    pub canonical_root: String,
    pub workspace_roots: Vec<String>,
    pub git_root: Option<String>,
    pub linked_project_id: Option<String>,
    pub default_roles: Value,
    pub pinned: bool,
    pub pinned_at: Option<i64>,
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubConversation {
    pub id: String,
    pub project_id: String,
    pub workspace_path: String,
    pub title: String,
    pub status: String,
    pub mode: String,
    pub permission_mode: String,
    pub objective: String,
    pub pinned_constraints: Vec<AgentHubConstraint>,
    pub accepted_plan_md: Option<String>,
    pub accepted_plan_version: i64,
    pub active_connection_id: Option<String>,
    pub active_model_id: Option<String>,
    pub active_effort: Option<String>,
    pub active_fast_mode: bool,
    pub exec_connection_id: Option<String>,
    pub exec_model_id: Option<String>,
    pub exec_effort: Option<String>,
    pub exec_fast_mode: bool,
    pub auto_handoff: bool,
    pub next_seq: i64,
    pub revision: i64,
    pub pinned: bool,
    pub pinned_at: Option<i64>,
    pub archived: bool,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingPermission {
    pub run_id: String,
    pub request_id: String,
    pub title: String,
    pub detail: Value,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptSource {
    pub id: String,
    pub content: String,
    pub tool_payloads: Vec<Value>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationListItem {
    #[serde(flatten)]
    pub conversation: AgentHubConversation,
    pub pending_permission: Option<PendingPermission>,
    pub prompt_source: Option<PromptSource>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubConstraint {
    pub id: String,
    pub text: String,
    pub source_msg_id: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubMessage {
    pub id: String,
    pub conversation_id: String,
    pub seq: i64,
    pub role: String,
    pub connection_id: Option<String>,
    pub agent_type: Option<String>,
    pub run_id: Option<String>,
    pub content: String,
    pub message_kind: String,
    pub metadata: Value,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubConnection {
    pub id: String,
    pub kind: String,
    pub agent_type: String,
    pub display_name: String,
    pub binary_path: Option<String>,
    pub resolved_path: Option<String>,
    pub detected_version: Option<String>,
    pub account_label: Option<String>,
    pub host_connection_id: Option<String>,
    pub capabilities: AgentHubCapabilities,
    pub config: Value,
    pub enabled: bool,
    pub visible_in_bar: bool,
    pub has_secret: bool,
    pub sort_order: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubModel {
    pub id: String,
    pub display_name: String,
    pub description: Option<String>,
    pub connection_id: String,
    pub agent_type: String,
    pub provider_label: String,
    pub effort_levels: Vec<String>,
    pub supports_fast: bool,
    pub is_default: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubNativeBinding {
    pub id: String,
    pub conversation_id: String,
    pub connection_id: String,
    pub workspace_path: String,
    pub generation: i64,
    pub native_session_id: String,
    pub status: String,
    pub accepted_seq: i64,
    pub acknowledged_seq: i64,
    pub model_id: Option<String>,
    pub last_seen_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubRun {
    pub id: String,
    pub conversation_id: String,
    pub binding_id: Option<String>,
    pub connection_id: String,
    pub agent_type: String,
    pub native_turn_id: Option<String>,
    pub dispatch_key: String,
    pub stage: String,
    pub status: String,
    pub requested_model: Option<String>,
    pub actual_model: Option<String>,
    pub effort: Option<String>,
    pub fast_mode: bool,
    pub handoff: Option<Value>,
    pub git_head: Option<String>,
    pub diff_stat: Option<String>,
    pub usage: Option<Value>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubEvent {
    pub id: String,
    pub conversation_id: String,
    pub run_id: Option<String>,
    pub seq: i64,
    pub native_dedup_key: Option<String>,
    pub event_type: String,
    pub payload: Value,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubUsageSnapshot {
    pub id: String,
    pub connection_id: String,
    pub account_key: String,
    pub metric_kind: String,
    pub window_key: String,
    pub window_label: String,
    pub value: Option<f64>,
    pub unit: String,
    pub direction: String,
    pub reset_at: Option<String>,
    pub source_kind: String,
    pub confidence: String,
    pub status: String,
    pub observed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubGitFileChange {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// modified | added | deleted | renamed | copied | untracked | unmerged
    pub status: String,
    #[serde(default)]
    pub staged: bool,
    #[serde(default)]
    pub unstaged: bool,
    #[serde(default)]
    pub additions: usize,
    #[serde(default)]
    pub deletions: usize,
    #[serde(default)]
    pub binary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubGitFileDiff {
    pub path: String,
    pub status: String,
    pub additions: usize,
    pub deletions: usize,
    pub binary: bool,
    pub truncated: bool,
    pub diff: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubGitSnapshot {
    pub is_git: bool,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub status_short: String,
    pub diff_stat: String,
    #[serde(default)]
    pub files: Vec<AgentHubGitFileChange>,
    #[serde(default)]
    pub total_additions: usize,
    #[serde(default)]
    pub total_deletions: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubConversationDetail {
    pub conversation: AgentHubConversation,
    pub project: AgentHubProject,
    pub messages: Vec<AgentHubMessage>,
    pub bindings: Vec<AgentHubNativeBinding>,
    pub runs: Vec<AgentHubRun>,
    pub events: Vec<AgentHubEvent>,
    pub git: AgentHubGitSnapshot,
    pub active_run_id: Option<String>,
    pub live_text: String,
    pub live_seq: i64,
    #[serde(default)]
    pub live_thinking: String,
    #[serde(default)]
    pub live_thinking_seq: i64,
    #[serde(default)]
    pub live_activity: Option<String>,
    #[serde(default)]
    pub live_compacting: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubCompactInput {
    pub conversation_id: String,
    pub connection_id: String,
    pub model_id: Option<String>,
    pub focus: Option<String>,
    pub trigger: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubAgentTokenBreakdown {
    pub connection_id: String,
    pub agent_type: String,
    pub display_name: String,
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub output_tokens: u64,
    pub thought_tokens: u64,
    pub latest_context_tokens: u64,
    pub handoff_tokens: u64,
    pub cost_usd: Option<f64>,
    pub session_count: usize,
    pub run_count: usize,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubConversationTokenStats {
    pub conversation_id: String,
    pub total_tokens: u64,
    pub total_input_tokens: u64,
    pub total_cached_tokens: Option<u64>,
    pub total_output_tokens: u64,
    pub total_cost_usd: Option<f64>,
    pub handoff_overhead_tokens: u64,
    pub active_context_tokens: u64,
    pub agent_count: usize,
    pub by_agent: Vec<AgentHubAgentTokenBreakdown>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubAttachment {
    pub id: String,
    pub name: String,
    pub path: String,
    pub mime_type: String,
    pub size: u64,
    pub is_image: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubSendInput {
    pub conversation_id: String,
    pub client_request_id: String,
    pub content: String,
    pub mode: Option<String>,
    pub permission_mode: Option<String>,
    pub connection_id: String,
    pub model_id: Option<String>,
    pub effort: Option<String>,
    pub fast_mode: Option<bool>,
    pub stage: Option<String>,
    #[serde(default)]
    pub attachments: Vec<AgentHubAttachment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubConnectionSaveInput {
    pub id: String,
    pub binary_path: Option<String>,
    pub host_connection_id: Option<String>,
    pub enabled: Option<bool>,
    pub visible_in_bar: Option<bool>,
    pub account_label: Option<String>,
    pub config: Option<Value>,
    pub secret: Option<String>,
    pub clear_secret: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubProbeResult {
    pub connection: AgentHubConnection,
    pub models: Vec<AgentHubModel>,
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubStreamEvent {
    pub conversation_id: String,
    pub run_id: Option<String>,
    pub seq: i64,
    pub event_type: String,
    pub payload: Value,
    pub timestamp: i64,
}

fn default_auto_refresh_minutes() -> u32 {
    15
}

fn default_permission_mode() -> String {
    "default".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentHubUsagePreferences {
    #[serde(default)]
    pub show_in_global_statusbar: bool,
    #[serde(default = "default_auto_refresh_minutes")]
    pub auto_refresh_minutes: u32,
    #[serde(default)]
    pub default_connection_id: Option<String>,
    #[serde(default)]
    pub default_model_id: Option<String>,
    #[serde(default)]
    pub default_effort: Option<String>,
    #[serde(default)]
    pub default_fast_mode: bool,
    #[serde(default)]
    pub default_exec_connection_id: Option<String>,
    #[serde(default)]
    pub default_exec_model_id: Option<String>,
    #[serde(default)]
    pub default_exec_effort: Option<String>,
    #[serde(default)]
    pub default_exec_fast_mode: bool,
    #[serde(default)]
    pub default_auto_handoff: bool,
    #[serde(default = "default_permission_mode")]
    pub default_permission_mode: String,
}

impl Default for AgentHubUsagePreferences {
    fn default() -> Self {
        Self {
            show_in_global_statusbar: false,
            auto_refresh_minutes: default_auto_refresh_minutes(),
            default_connection_id: None,
            default_model_id: None,
            default_effort: None,
            default_fast_mode: false,
            default_exec_connection_id: None,
            default_exec_model_id: None,
            default_exec_effort: None,
            default_exec_fast_mode: false,
            default_auto_handoff: false,
            default_permission_mode: default_permission_mode(),
        }
    }
}
