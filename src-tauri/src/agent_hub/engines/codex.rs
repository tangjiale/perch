use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{json, Value};

use crate::agent_hub::path_probe::build_child_path;
use crate::agent_hub::types::{AgentHubModel, AgentHubUsageSnapshot};

use super::{
    configure_process_group, extract_reasoning_headline, format_tool_label, kill_process_group,
    truncate_chars, EngineCallbacks, EngineTurnRequest, EngineTurnResult,
};

#[derive(Debug, Clone, Default)]
pub struct CodexProbeData {
    pub models: Vec<AgentHubModel>,
    pub account_email: Option<String>,
    pub plan_type: Option<String>,
    pub usage: Vec<AgentHubUsageSnapshot>,
}

pub fn parse_models_response(connection_id: &str, value: &Value) -> Vec<AgentHubModel> {
    let Some(items) = value
        .pointer("/result/data")
        .or_else(|| value.get("data"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut models = Vec::new();
    for item in items {
        if item.get("hidden").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        let Some(id) = item
            .get("model")
            .or_else(|| item.get("id"))
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let display_name = item
            .get("displayName")
            .and_then(Value::as_str)
            .unwrap_or(id)
            .to_string();
        let description = item
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string);
        let effort_levels: Vec<String> = item
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|e| e.get("reasoningEffort").and_then(Value::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let supports_fast = item
            .get("supportsFast")
            .and_then(Value::as_bool)
            .unwrap_or(false)
            || item
                .get("additionalSpeedTiers")
                .and_then(Value::as_array)
                .is_some_and(|arr| {
                    arr.iter().any(|t| {
                        t.as_str()
                            .is_some_and(|s| s.eq_ignore_ascii_case("fast"))
                    })
                })
            || item
                .get("serviceTiers")
                .and_then(Value::as_array)
                .is_some_and(|arr| {
                    arr.iter().any(|t| {
                        t.get("id")
                            .and_then(Value::as_str)
                            .is_some_and(|s| s.eq_ignore_ascii_case("priority"))
                            || t.get("name")
                                .and_then(Value::as_str)
                                .is_some_and(|s| s.eq_ignore_ascii_case("fast"))
                    })
                });
        models.push(AgentHubModel {
            id: id.to_string(),
            display_name,
            description,
            connection_id: connection_id.to_string(),
            agent_type: "codex".to_string(),
            provider_label: "Codex".to_string(),
            effort_levels,
            supports_fast,
            is_default: item.get("isDefault").and_then(Value::as_bool).unwrap_or(false),
            source: "codex app-server".to_string(),
        });
    }
    models
}

fn format_unix_iso(ts: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(ts, 0).map(|dt| dt.to_rfc3339())
}

pub fn parse_rate_limits_response(
    connection_id: &str,
    account_key: &str,
    value: &Value,
) -> (Option<String>, Vec<AgentHubUsageSnapshot>) {
    let now = Utc::now().timestamp_millis();
    let Some(rl) = value
        .pointer("/result/rateLimits")
        .or_else(|| value.get("rateLimits"))
    else {
        return (None, Vec::new());
    };
    let plan_type = rl.get("planType").and_then(Value::as_str).map(str::to_string);
    let mut out = Vec::new();
    for (slot, default_label) in [("primary", "5h"), ("secondary", "每周")] {
        let Some(window) = rl.get(slot) else { continue };
        let used = window.get("usedPercent").and_then(Value::as_f64);
        let mins = window.get("windowDurationMins").and_then(Value::as_i64);
        let window_label = match mins {
            Some(300) => "5h".to_string(),
            Some(10080) => "每周".to_string(),
            Some(m) if m >= 1440 => format!("{}天", m / 1440),
            Some(m) if m >= 60 => format!("{}h", m / 60),
            _ => default_label.to_string(),
        };
        let reset_at = window.get("resetsAt").and_then(Value::as_i64).and_then(format_unix_iso);
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:{account_key}:quota_used_percent:{slot}"),
            connection_id: connection_id.to_string(),
            account_key: account_key.to_string(),
            metric_kind: "quota_used_percent".to_string(),
            window_key: slot.to_string(),
            window_label,
            value: used,
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at,
            source_kind: "codex app-server".to_string(),
            confidence: "official".to_string(),
            status: if used.is_some() { "fresh" } else { "unavailable" }.to_string(),
            observed_at: now,
        });
    }
    if let Some(credits) = rl.get("credits") {
        if credits.get("hasCredits").and_then(Value::as_bool) == Some(true) {
            let bal = credits
                .get("balance")
                .and_then(|v| {
                    v.as_f64()
                        .or_else(|| v.as_str().and_then(|s| s.parse::<f64>().ok()))
                });
            out.push(AgentHubUsageSnapshot {
                id: format!("{connection_id}:{account_key}:credits:balance"),
                connection_id: connection_id.to_string(),
                account_key: account_key.to_string(),
                metric_kind: "credits".to_string(),
                window_key: "balance".to_string(),
                window_label: "积分".to_string(),
                value: bal,
                unit: "积分".to_string(),
                direction: "remaining".to_string(),
                reset_at: None,
                source_kind: "codex app-server".to_string(),
                confidence: "official".to_string(),
                status: if bal.is_some() { "fresh" } else { "unavailable" }.to_string(),
                observed_at: now,
            });
        }
    }
    (plan_type, out)
}

/// 仅执行只读 JSON-RPC（model/list、account/read、account/rateLimits/read），不发推理请求。
pub fn probe_codex_rpc(binary: &Path, connection_id: &str) -> Result<CodexProbeData, String> {
    let mut cmd = Command::new(binary);
    cmd.args(["app-server", "--stdio"])
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("无法启动 codex app-server：{e}"))?;
    let pid = child.id();
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| "无法打开 codex stdin".to_string())?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "无法打开 codex stdout".to_string())?;

    let requests = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"clientInfo":{"name":"perch","version":env!("CARGO_PKG_VERSION")}}}),
        json!({"jsonrpc":"2.0","method":"initialized","params":{}}),
        json!({"jsonrpc":"2.0","id":2,"method":"model/list","params":{}}),
        json!({"jsonrpc":"2.0","id":3,"method":"account/read","params":{"refreshToken":false}}),
        json!({"jsonrpc":"2.0","id":4,"method":"account/rateLimits/read","params":{}}),
    ];
    for req in &requests {
        let line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        let _ = writeln!(stdin, "{line}");
    }
    let _ = stdin.flush();

    let (tx, rx) = std::sync::mpsc::channel::<Value>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        for line in reader.lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v.get("id").is_some() && tx.send(v).is_err() {
                    break;
                }
            }
        }
    });

    let mut data = CodexProbeData::default();
    let mut got_ids = std::collections::HashSet::new();
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut account_key = "default".to_string();
    while Instant::now() < deadline && got_ids.len() < 4 {
        let wait = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(250));
        if let Ok(v) = rx.recv_timeout(wait) {
            if let Some(id) = v.get("id").and_then(Value::as_i64) {
                got_ids.insert(id);
                match id {
                    2 => data.models = parse_models_response(connection_id, &v),
                    3 => {
                        if let Some(email) =
                            v.pointer("/result/account/email").and_then(Value::as_str)
                        {
                            data.account_email = Some(email.to_string());
                            account_key = email.to_string();
                        }
                        if let Some(plan) =
                            v.pointer("/result/account/planType").and_then(Value::as_str)
                        {
                            data.plan_type = Some(plan.to_string());
                        }
                    }
                    4 => {
                        let (plan, snapshots) =
                            parse_rate_limits_response(connection_id, &account_key, &v);
                        if data.plan_type.is_none() {
                            data.plan_type = plan;
                        }
                        data.usage = snapshots;
                    }
                    _ => {}
                }
            }
        }
    }

    // 收齐响应或超时后再关闭 stdin，避免 codex app-server 提前收到 EOF 退出。
    drop(stdin);
    kill_process_group(pid);
    let _ = child.kill();
    let _ = child.wait();
    Ok(data)
}

#[derive(Debug, Clone)]
pub struct CodexPermissionConfig {
    pub sandbox: &'static str,
    pub approval_policy: &'static str,
    pub approvals_reviewer: &'static str,
    pub sandbox_policy: Value,
}

pub fn codex_permission_config(
    stage: &str,
    permission_mode: &str,
    workspace_path: &Path,
    additional_dirs: &[std::path::PathBuf],
) -> CodexPermissionConfig {
    if stage == "planning" || permission_mode == "plan" {
        return CodexPermissionConfig {
            sandbox: "read-only",
            approval_policy: "on-request",
            approvals_reviewer: "user",
            sandbox_policy: json!({ "type": "readOnly" }),
        };
    }
    if permission_mode == "bypassPermissions" {
        return CodexPermissionConfig {
            sandbox: "danger-full-access",
            approval_policy: "never",
            approvals_reviewer: "user",
            sandbox_policy: json!({ "type": "dangerFullAccess" }),
        };
    }
    let mut writable_roots = vec![workspace_path.to_string_lossy().to_string()];
    for dir in additional_dirs {
        let s = dir.to_string_lossy().to_string();
        if !writable_roots.contains(&s) {
            writable_roots.push(s);
        }
    }
    let reviewer = if permission_mode == "acceptEdits" {
        "auto_review"
    } else {
        "user"
    };
    CodexPermissionConfig {
        sandbox: "workspace-write",
        approval_policy: "on-request",
        approvals_reviewer: reviewer,
        sandbox_policy: json!({
            "type": "workspaceWrite",
            "writableRoots": writable_roots,
            "networkAccess": true
        }),
    }
}

pub fn format_codex_approval_title(method: &str, params: &Value) -> String {
    match method {
        "item/commandExecution/requestApproval" | "execCommandApproval" => {
            let reason = params
                .get("reason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cmd = params
                .get("command")
                .and_then(|v| {
                    v.as_str().map(str::to_string).or_else(|| {
                        v.as_array().map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .collect::<Vec<_>>()
                                .join(" ")
                        })
                    })
                })
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(r) = reason {
                format!("执行命令授权：{}", truncate_chars(r, 80))
            } else if let Some(c) = cmd {
                format!("执行命令授权：{}", truncate_chars(&c, 80))
            } else {
                "执行命令授权".to_string()
            }
        }
        "item/fileChange/requestApproval" | "applyPatchApproval" => {
            let detail = params
                .get("reason")
                .or_else(|| params.get("grantRoot"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(d) = detail {
                format!("修改文件授权：{}", truncate_chars(d, 80))
            } else {
                "修改文件授权".to_string()
            }
        }
        "item/permissions/requestApproval" => {
            let reason = params
                .get("reason")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(r) = reason {
                format!("额外权限授权：{}", truncate_chars(r, 80))
            } else {
                "额外权限授权（沙箱外 / 网络 / 设备访问）".to_string()
            }
        }
        "mcpServer/elicitation/request" => {
            let server = params
                .get("serverName")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("MCP");
            let msg = params
                .get("message")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if let Some(m) = msg {
                format!("插件授权 ({server})：{}", truncate_chars(m, 80))
            } else {
                format!("插件授权 ({server})")
            }
        }
        "item/tool/requestUserInput" => {
            if let Some(first) = params
                .get("questions")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
            {
                let text = first
                    .get("question")
                    .or_else(|| first.get("header"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let opt_count = first
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                if let Some(q) = text {
                    if opt_count > 0 {
                        format!("工具确认：{}（{opt_count} 个选项）", truncate_chars(q, 64))
                    } else {
                        format!("工具确认：{}", truncate_chars(q, 72))
                    }
                } else {
                    "工具请求确认".to_string()
                }
            } else {
                "工具请求确认".to_string()
            }
        }
        _ => format!("Codex 请求授权：{method}"),
    }
}

fn should_auto_allow_codex_mcp_elicitation(
    permission_mode: &str,
    method: &str,
    params: &Value,
) -> bool {
    if permission_mode != "acceptEdits" || method != "mcpServer/elicitation/request" {
        return false;
    }
    if params.pointer("/_meta/codex_approval_kind").and_then(Value::as_str)
        != Some("mcp_tool_call")
    {
        return false;
    }
    if params.get("mode").and_then(Value::as_str) == Some("url") {
        return false;
    }
    params
        .pointer("/requestedSchema/required")
        .and_then(Value::as_array)
        .is_none_or(|arr| arr.is_empty())
}

pub fn build_codex_approval_response(
    method: &str,
    params: &Value,
    decision: &str,
) -> Option<Value> {
    let is_allow = matches!(
        decision,
        "allow" | "allow_once" | "allow_session" | "accept" | "acceptForSession"
    );
    let is_session = matches!(decision, "allow_session" | "acceptForSession");

    match method {
        "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => {
            let d = if !is_allow {
                "decline"
            } else if is_session {
                "acceptForSession"
            } else {
                "accept"
            };
            Some(json!({ "decision": d }))
        }
        "item/permissions/requestApproval" => {
            if is_allow {
                let perms = params
                    .get("permissions")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let scope = if is_session { "session" } else { "turn" };
                Some(json!({ "permissions": perms, "scope": scope }))
            } else {
                Some(json!({ "permissions": {} }))
            }
        }
        "mcpServer/elicitation/request" => {
            if is_allow {
                let is_url = params.get("mode").and_then(Value::as_str) == Some("url");
                let mut resp = if is_url {
                    json!({ "action": "accept" })
                } else {
                    let mut content = serde_json::Map::new();
                    if let Some(props) = params
                        .pointer("/requestedSchema/properties")
                        .and_then(Value::as_object)
                    {
                        for (key, schema) in props {
                            if let Some(default_val) = schema.get("default") {
                                content.insert(key.clone(), default_val.clone());
                            }
                        }
                    }
                    json!({ "action": "accept", "content": Value::Object(content) })
                };
                let supports_session_persist = params
                    .pointer("/_meta/persist")
                    .and_then(Value::as_array)
                    .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("session")))
                    || params
                        .pointer("/_meta/codex_approval_kind")
                        .and_then(Value::as_str)
                        == Some("mcp_tool_call");
                if is_session && supports_session_persist {
                    if let Some(map) = resp.as_object_mut() {
                        map.insert("_meta".into(), json!({ "persist": "session" }));
                    }
                }
                Some(resp)
            } else {
                Some(json!({ "action": "decline" }))
            }
        }
        "item/tool/requestUserInput" => {
            let mut answers = serde_json::Map::new();
            if is_allow {
                if let Some(questions) = params.get("questions").and_then(Value::as_array) {
                    for q in questions {
                        if let Some(qid) = q.get("id").and_then(Value::as_str) {
                            let chosen = q
                                .get("options")
                                .and_then(Value::as_array)
                                .and_then(|opts| opts.first())
                                .and_then(|o| o.get("label"))
                                .and_then(Value::as_str)
                                .unwrap_or("允许");
                            answers.insert(qid.to_string(), json!({ "answers": [chosen] }));
                        }
                    }
                }
            }
            Some(json!({ "answers": Value::Object(answers) }))
        }
        "execCommandApproval" | "applyPatchApproval" => {
            let d = if !is_allow {
                "denied"
            } else if is_session {
                "approved_for_session"
            } else {
                "approved"
            };
            Some(json!({ "decision": d }))
        }
        _ => None,
    }
}

fn send_codex_rpc(stdin: &mut std::process::ChildStdin, obj: &Value) {
    if let Ok(line) = serde_json::to_string(obj) {
        let _ = writeln!(stdin, "{line}");
        let _ = stdin.flush();
    }
}

#[derive(Debug, Clone, Default)]
pub struct CodexSubagentMeta {
    pub nickname: Option<String>,
    pub role: Option<String>,
    pub agent_path: Option<String>,
    pub model: Option<String>,
    pub reasoning_effort: Option<String>,
    pub status: Option<String>,
}

fn pick_non_empty_str(val: Option<&Value>) -> Option<String> {
    val.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn subagent_display_name(thread_id: &str, meta: Option<&CodexSubagentMeta>) -> String {
    if let Some(m) = meta {
        if let Some(nick) = m.nickname.as_deref().filter(|s| !s.is_empty()) {
            return nick.to_string();
        }
        if let Some(path) = m.agent_path.as_deref().filter(|s| !s.is_empty()) {
            if let Some(seg) = path.rsplit('/').find(|s| !s.is_empty()) {
                return seg.to_string();
            }
        }
        if let Some(role) = m.role.as_deref().filter(|s| !s.is_empty()) {
            return role.to_string();
        }
    }
    let short: String = thread_id.chars().take(8).collect();
    if short.is_empty() {
        "子代理".to_string()
    } else {
        format!("子代理 {short}")
    }
}

pub fn codex_notification_matches_thread(params: &Value, active_thread_id: Option<&str>) -> bool {
    let Some(active) = active_thread_id.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    let Some(tid) = params
        .get("threadId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    tid == active
}

pub fn record_codex_thread_started(
    map: &mut std::collections::HashMap<String, CodexSubagentMeta>,
    params: &Value,
) {
    let Some(thread) = params.get("thread") else {
        return;
    };
    let Some(tid) = pick_non_empty_str(thread.get("id")) else {
        return;
    };
    let spawn = thread.pointer("/source/subAgent/thread_spawn");
    let entry = map.entry(tid).or_default();
    if let Some(nick) = pick_non_empty_str(thread.get("agentNickname"))
        .or_else(|| spawn.and_then(|s| pick_non_empty_str(s.get("agent_nickname"))))
    {
        entry.nickname = Some(nick);
    }
    if let Some(role) = pick_non_empty_str(thread.get("agentRole"))
        .or_else(|| spawn.and_then(|s| pick_non_empty_str(s.get("agent_role"))))
    {
        entry.role = Some(role);
    }
    if let Some(path) = spawn.and_then(|s| pick_non_empty_str(s.get("agent_path"))) {
        entry.agent_path = Some(path);
    }
    if let Some(model) = pick_non_empty_str(thread.get("model")) {
        entry.model = Some(model);
    }
    if let Some(effort) = pick_non_empty_str(thread.get("reasoningEffort")) {
        entry.reasoning_effort = Some(effort);
    }
    if let Some(status) = pick_non_empty_str(thread.pointer("/status/type"))
        .or_else(|| pick_non_empty_str(thread.get("status")))
    {
        entry.status = Some(status);
    }
}

pub fn enrich_codex_subagent_item(
    item: &Value,
    map: &mut std::collections::HashMap<String, CodexSubagentMeta>,
) -> Value {
    let mut enriched = item.clone();
    let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
    let mut subagents = Vec::new();

    if item_type == "subAgentActivity" {
        if let Some(tid) = pick_non_empty_str(item.get("agentThreadId")) {
            let entry = map.entry(tid.clone()).or_default();
            if let Some(path) = pick_non_empty_str(item.get("agentPath")) {
                entry.agent_path = Some(path);
            }
            if let Some(model) = pick_non_empty_str(item.get("model")) {
                entry.model = Some(model);
            }
            if let Some(effort) = pick_non_empty_str(item.get("reasoningEffort")) {
                entry.reasoning_effort = Some(effort);
            }
            if let Some(kind) = pick_non_empty_str(item.get("kind")) {
                entry.status = Some(kind);
            }
            let nickname = subagent_display_name(&tid, Some(entry));
            subagents.push(json!({
                "threadId": tid,
                "nickname": nickname,
                "role": entry.role,
                "agentPath": entry.agent_path,
                "model": entry.model,
                "reasoningEffort": entry.reasoning_effort,
                "status": entry.status,
            }));
        }
    } else if item_type == "collabAgentToolCall" {
        let states = item.get("agentsStates").and_then(Value::as_object);
        let mut seen = std::collections::HashSet::new();
        let mut ids = Vec::new();
        if let Some(arr) = item.get("receiverThreadIds").and_then(Value::as_array) {
            for v in arr {
                if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if seen.insert(s.to_string()) {
                        ids.push(s.to_string());
                    }
                }
            }
        }
        if let Some(obj) = states {
            for k in obj.keys() {
                if seen.insert(k.clone()) {
                    ids.push(k.clone());
                }
            }
        }
        let item_model = pick_non_empty_str(item.get("model"));
        let item_effort = pick_non_empty_str(item.get("reasoningEffort"));
        for tid in ids {
            let entry = map.entry(tid.clone()).or_default();
            if entry.model.is_none() {
                entry.model = item_model.clone();
            }
            if entry.reasoning_effort.is_none() {
                entry.reasoning_effort = item_effort.clone();
            }
            let st_val = states.and_then(|s| s.get(&tid));
            let st = st_val
                .and_then(|v| pick_non_empty_str(v.get("status")))
                .or_else(|| entry.status.clone());
            if let Some(ref s) = st {
                entry.status = Some(s.clone());
            }
            let msg = st_val.and_then(|v| pick_non_empty_str(v.get("message")));
            let nickname = subagent_display_name(&tid, Some(entry));
            subagents.push(json!({
                "threadId": tid,
                "nickname": nickname,
                "role": entry.role,
                "agentPath": entry.agent_path,
                "model": entry.model,
                "reasoningEffort": entry.reasoning_effort,
                "status": st,
                "message": msg,
            }));
        }
    }

    if !subagents.is_empty() {
        if let Some(obj) = enriched.as_object_mut() {
            obj.insert("_perchSubagents".into(), Value::Array(subagents));
        }
    }
    enriched
}

fn normalize_codex_tool_kind(item_type: &str) -> &str {
    match item_type {
        "commandExecution" => "command_execution",
        "fileChange" => "file_change",
        "mcpToolCall" | "dynamicToolCall" => "mcp_tool_call",
        "webSearch" => "web_search",
        "collabAgentToolCall" => "collab_agent_tool_call",
        "subAgentActivity" => "sub_agent_activity",
        "imageView" => "image_view",
        "imageGeneration" => "image_generation",
        "enteredReviewMode" | "exitedReviewMode" => "review_mode",
        other => other,
    }
}

fn codex_reasoning_item_text(item: &Value) -> String {
    if let Some(s) = item.get("text").and_then(Value::as_str) {
        if !s.trim().is_empty() {
            return s.to_string();
        }
    }
    let mut parts = Vec::new();
    for key in ["summary", "content"] {
        if let Some(arr) = item.get(key).and_then(Value::as_array) {
            for entry in arr {
                if let Some(s) = entry.as_str().filter(|t| !t.trim().is_empty()) {
                    parts.push(s);
                }
            }
        }
    }
    parts.join("\n")
}

/// 基于官方 `codex app-server --stdio` JSON-RPC v2 执行回合，支持完整交互式权限与 MCP 插件审批。
pub fn run_codex_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let perm = codex_permission_config(
        &req.stage,
        &req.permission_mode,
        &req.workspace_path,
        &req.additional_dirs,
    );

    let mut cmd = Command::new(&req.binary_path);
    cmd.args(["app-server", "--stdio"])
        .current_dir(&req.workspace_path)
        .env("PATH", build_child_path(&req.binary_path))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            result.error_code = Some("spawn_failed".into());
            result.error_message = Some(format!("无法启动 Codex app-server：{e}"));
            return result;
        }
    };
    let pid = child.id();
    cb.on_process_started(pid);

    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => {
            result.error_code = Some("stdio_failed".into());
            result.error_message = Some("无法打开 Codex stdin".into());
            kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            return result;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(out) = stdout {
        std::thread::spawn(move || {
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    let err_handle = stderr.map(|err| {
        std::thread::spawn(move || {
            let mut buf = String::new();
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                if buf.len() < 4000 {
                    buf.push_str(&line);
                    buf.push('\n');
                }
            }
            buf
        })
    });

    cb.on_activity("正在连接 Codex…");
    send_codex_rpc(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "clientInfo": { "name": "perch", "version": env!("CARGO_PKG_VERSION") },
                "capabilities": { "experimentalApi": true }
            }
        }),
    );

    let cwd_str = req.workspace_path.to_string_lossy().to_string();
    let model_opt = req
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let effort_opt = req
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let service_tier_opt = req.fast_mode.then_some("fast");

    let mut next_id: i64 = 2;
    let mut thread_req_id: Option<i64> = None;
    let mut turn_req_id: Option<i64> = None;
    let mut tried_resume = false;
    let mut active_thread_id: Option<String> = None;
    let mut active_turn_id: Option<String> = None;
    let mut collected = String::new();
    let mut collected_thinking = String::new();
    let mut streamed_msg_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut streamed_reason_ids: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut subagent_threads: std::collections::HashMap<String, CodexSubagentMeta> =
        std::collections::HashMap::new();
    let mut saw_tool_since_last_text = false;
    let mut last_reason_headline_buf = String::new();

    let send_thread_start = |stdin: &mut std::process::ChildStdin, next_id: &mut i64| -> i64 {
        let rid = *next_id;
        *next_id += 1;
        let mut params = json!({
            "cwd": cwd_str,
            "sandbox": perm.sandbox,
            "approvalPolicy": perm.approval_policy,
            "approvalsReviewer": perm.approvals_reviewer,
        });
        if let Some(map) = params.as_object_mut() {
            if let Some(m) = model_opt {
                map.insert("model".into(), json!(m));
            }
            if let Some(tier) = service_tier_opt {
                map.insert("serviceTier".into(), json!(tier));
            }
        }
        send_codex_rpc(
            stdin,
            &json!({
                "jsonrpc": "2.0",
                "id": rid,
                "method": "thread/start",
                "params": params
            }),
        );
        rid
    };

    loop {
        if req.cancelled.load(Ordering::SeqCst) {
            result.cancelled = true;
            if let (Some(ref tid), Some(ref turn_id)) = (&active_thread_id, &active_turn_id) {
                let rid = next_id;
                send_codex_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rid,
                        "method": "turn/interrupt",
                        "params": { "threadId": tid, "turnId": turn_id }
                    }),
                );
            }
            kill_process_group(pid);
            let _ = child.kill();
            break;
        }
        let line = match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(l) => l,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };

        let method = v.get("method").and_then(Value::as_str);
        let has_id = v.get("id").is_some();

        // 1. 服务端主动发起的交互式审批 / 插件授权请求（同时带 id 与 method）
        if let Some(req_method) = method.filter(|_| has_id) {
            let rpc_id = v.get("id").cloned().unwrap_or(Value::Null);
            let params = v.get("params").unwrap_or(&Value::Null);
            let decision = if req.permission_mode == "bypassPermissions"
                || should_auto_allow_codex_mcp_elicitation(
                    &req.permission_mode,
                    req_method,
                    params,
                ) {
                "allow_session".to_string()
            } else {
                let req_id_str = match &rpc_id {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let mut title = format_codex_approval_title(req_method, params);
                if !codex_notification_matches_thread(params, active_thread_id.as_deref()) {
                    if let Some(tid) = pick_non_empty_str(params.get("threadId")) {
                        let who = subagent_display_name(&tid, subagent_threads.get(&tid));
                        title = format!("[子代理 {who}] {title}");
                    }
                }
                cb.on_permission(&req_id_str, &title, params)
            };
            if let Some(resp_result) = build_codex_approval_response(req_method, params, &decision)
            {
                send_codex_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "result": resp_result
                    }),
                );
            } else {
                send_codex_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "error": {
                            "code": -32601,
                            "message": format!("Unsupported server request: {req_method}")
                        }
                    }),
                );
            }
            continue;
        }

        // 2. 服务端通知（有 method 无 id）
        if let Some(notif_method) = method {
            let params = v.get("params").unwrap_or(&Value::Null);
            if notif_method == "thread/started" {
                record_codex_thread_started(&mut subagent_threads, params);
                continue;
            }
            if notif_method == "thread/status/changed" {
                if let Some(tid) = pick_non_empty_str(params.get("threadId")) {
                    if active_thread_id.as_deref() != Some(tid.as_str()) {
                        if let Some(st) = pick_non_empty_str(params.pointer("/status/type"))
                            .or_else(|| pick_non_empty_str(params.get("status")))
                        {
                            subagent_threads.entry(tid).or_default().status = Some(st);
                        }
                    }
                }
                continue;
            }
            if !codex_notification_matches_thread(params, active_thread_id.as_deref()) {
                // 子代理线程隔离：严禁子代理 turn/completed 提前结束主进程，也不污染主回复或 token 用量。
                if notif_method == "item/started" {
                    if let Some(item) = params.get("item") {
                        let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
                        if matches!(
                            item_type,
                            "commandExecution"
                                | "fileChange"
                                | "mcpToolCall"
                                | "dynamicToolCall"
                                | "webSearch"
                                | "collabAgentToolCall"
                                | "subAgentActivity"
                        ) {
                            let who = pick_non_empty_str(params.get("threadId"))
                                .map(|tid| subagent_display_name(&tid, subagent_threads.get(&tid)))
                                .unwrap_or_else(|| "子代理".to_string());
                            let label =
                                format_tool_label(normalize_codex_tool_kind(item_type), item);
                            cb.on_activity(&format!("[{who}] {label}"));
                        }
                    }
                }
                continue;
            }
            match notif_method {
                "item/agentMessage/delta" => {
                    if let Some(delta) = params.get("delta").and_then(Value::as_str) {
                        if !delta.is_empty() {
                            if let Some(iid) = params.get("itemId").and_then(Value::as_str) {
                                if streamed_msg_ids.insert(iid.to_string())
                                    && !collected.is_empty()
                                    && !collected.ends_with('\n')
                                {
                                    collected.push_str("\n\n");
                                    cb.on_delta("\n\n");
                                }
                            } else if saw_tool_since_last_text
                                && !collected.is_empty()
                                && !collected.ends_with('\n')
                            {
                                collected.push_str("\n\n");
                                cb.on_delta("\n\n");
                            }
                            saw_tool_since_last_text = false;
                            collected.push_str(delta);
                            cb.on_delta(delta);
                            cb.on_activity("正在输出回复…");
                        }
                    }
                }
                "item/reasoning/summaryTextDelta" | "item/reasoning/textDelta" => {
                    if let Some(delta) = params.get("delta").and_then(Value::as_str) {
                        if !delta.is_empty() {
                            if let Some(iid) = params.get("itemId").and_then(Value::as_str) {
                                if streamed_reason_ids.insert(iid.to_string())
                                    && !collected_thinking.is_empty()
                                {
                                    collected_thinking.push_str("\n\n");
                                    cb.on_thinking("\n\n");
                                }
                            }
                            collected_thinking.push_str(delta);
                            last_reason_headline_buf.push_str(delta);
                            cb.on_thinking(delta);
                            if let Some(headline) =
                                extract_reasoning_headline(&last_reason_headline_buf)
                            {
                                cb.on_activity(&headline);
                            } else {
                                cb.on_activity("正在思考…");
                            }
                        }
                    }
                }
                "item/started" | "item/completed" => {
                    if let Some(item) = params.get("item") {
                        let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
                        let item_id = item
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        match item_type {
                            "contextCompaction" => {
                                if notif_method == "item/completed" {
                                    cb.on_compaction(
                                        "completed",
                                        &json!({ "source": "native", "trigger": "auto" }),
                                    );
                                    cb.on_activity("上下文压缩完成，继续处理…");
                                } else {
                                    cb.on_compaction(
                                        "started",
                                        &json!({ "source": "native", "trigger": "auto" }),
                                    );
                                    cb.on_activity("正在压缩上下文…");
                                }
                            }
                            "agentMessage" if notif_method == "item/completed" => {
                                if item_id.is_empty() || !streamed_msg_ids.contains(&item_id) {
                                    if let Some(text) = item
                                        .get("text")
                                        .and_then(Value::as_str)
                                        .filter(|s| !s.is_empty())
                                    {
                                        if !collected.is_empty() && !collected.ends_with('\n') {
                                            collected.push_str("\n\n");
                                            cb.on_delta("\n\n");
                                        }
                                        saw_tool_since_last_text = false;
                                        collected.push_str(text);
                                        cb.on_delta(text);
                                        if !item_id.is_empty() {
                                            streamed_msg_ids.insert(item_id);
                                        }
                                    }
                                }
                            }
                            "reasoning" if notif_method == "item/completed" => {
                                if item_id.is_empty() || !streamed_reason_ids.contains(&item_id) {
                                    let text = codex_reasoning_item_text(item);
                                    if !text.is_empty() {
                                        if !collected_thinking.is_empty() {
                                            collected_thinking.push_str("\n\n");
                                            cb.on_thinking("\n\n");
                                        }
                                        collected_thinking.push_str(&text);
                                        cb.on_thinking(&text);
                                        if let Some(headline) = extract_reasoning_headline(&text) {
                                            cb.on_activity(&headline);
                                        }
                                        if !item_id.is_empty() {
                                            streamed_reason_ids.insert(item_id);
                                        }
                                    }
                                }
                            }
                            "commandExecution"
                            | "fileChange"
                            | "mcpToolCall"
                            | "dynamicToolCall"
                            | "webSearch"
                            | "collabAgentToolCall"
                            | "subAgentActivity"
                            | "imageView"
                            | "imageGeneration"
                            | "enteredReviewMode"
                            | "exitedReviewMode" => {
                                let is_subagent_item =
                                    matches!(item_type, "collabAgentToolCall" | "subAgentActivity");
                                let payload_item = if is_subagent_item {
                                    enrich_codex_subagent_item(item, &mut subagent_threads)
                                } else {
                                    item.clone()
                                };
                                let phase = if notif_method == "item/started" {
                                    if item_type == "subAgentActivity"
                                        && item.get("kind").and_then(Value::as_str)
                                            == Some("completed")
                                    {
                                        "completed"
                                    } else if item_type == "subAgentActivity"
                                        && item.get("kind").and_then(Value::as_str)
                                            == Some("interrupted")
                                    {
                                        "failed"
                                    } else {
                                        "started"
                                    }
                                } else {
                                    let status_l = item
                                        .get("status")
                                        .and_then(Value::as_str)
                                        .unwrap_or("")
                                        .to_lowercase();
                                    let failed = matches!(
                                        status_l.as_str(),
                                        "failed" | "declined" | "error" | "interrupted"
                                    ) || item
                                        .get("exitCode")
                                        .and_then(Value::as_i64)
                                        .is_some_and(|code| code != 0)
                                        || item.get("error").is_some_and(|e| !e.is_null());
                                    if failed { "failed" } else { "completed" }
                                };
                                let label = format_tool_label(
                                    normalize_codex_tool_kind(item_type),
                                    &payload_item,
                                );
                                let dedup = (!item_id.is_empty())
                                    .then(|| format!("codex:{phase}:{item_id}"));
                                saw_tool_since_last_text = true;
                                cb.on_tool(phase, &label, &payload_item, dedup.as_deref());
                                if phase == "completed" || phase == "failed" {
                                    cb.on_activity("正在整理结果并继续思考…");
                                } else {
                                    cb.on_activity(&label);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "thread/compacted" => {
                    cb.on_compaction(
                        "completed",
                        &json!({ "source": "native", "trigger": "auto" }),
                    );
                    cb.on_activity("上下文压缩完成，继续处理…");
                }
                "thread/tokenUsage/updated" => {
                    if let Some(last) = params.pointer("/tokenUsage/last").and_then(Value::as_object)
                    {
                        let mut usage = serde_json::Map::new();
                        for (src, dst) in [
                            ("inputTokens", "inputTokens"),
                            ("cachedInputTokens", "cachedInputTokens"),
                            ("cacheWriteInputTokens", "cacheCreationInputTokens"),
                            ("outputTokens", "outputTokens"),
                            ("reasoningOutputTokens", "reasoningTokens"),
                            ("totalTokens", "totalTokens"),
                        ] {
                            if let Some(val) = last.get(src) {
                                usage.insert(dst.into(), val.clone());
                            }
                        }
                        if let Some(ctx) = params
                            .pointer("/tokenUsage/modelContextWindow")
                            .and_then(Value::as_u64)
                            .filter(|&n| n > 0)
                        {
                            usage.insert("contextWindow".into(), json!(ctx));
                        }
                        result.usage_json = Some(Value::Object(usage));
                    }
                }
                "turn/started" => {
                    if active_turn_id.is_none() {
                        if let Some(tid) = params.pointer("/turn/id").and_then(Value::as_str) {
                            active_turn_id = Some(tid.to_string());
                            result.native_turn_id = Some(tid.to_string());
                        }
                    }
                    cb.on_activity("正在思考…");
                }
                "turn/completed" => {
                    let status = params
                        .pointer("/turn/status")
                        .and_then(Value::as_str)
                        .unwrap_or("completed");
                    match status {
                        "interrupted" => {
                            result.cancelled = true;
                        }
                        "failed" => {
                            let msg = params
                                .pointer("/turn/error/message")
                                .and_then(Value::as_str)
                                .unwrap_or("Codex 执行失败");
                            result.error_message = Some(msg.to_string());
                            result.error_code = Some(
                                if msg.to_lowercase().contains("rate limit")
                                    || msg.to_lowercase().contains("quota")
                                {
                                    "quota_exceeded"
                                } else {
                                    "engine_error"
                                }
                                .into(),
                            );
                        }
                        _ => {}
                    }
                    break;
                }
                "error" => {
                    let will_retry = params
                        .get("willRetry")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if !will_retry {
                        if let Some(msg) = params
                            .pointer("/error/message")
                            .or_else(|| params.get("message"))
                            .and_then(Value::as_str)
                        {
                            result.error_message = Some(msg.to_string());
                            result.error_code = Some(
                                if msg.to_lowercase().contains("rate limit")
                                    || msg.to_lowercase().contains("quota")
                                {
                                    "quota_exceeded"
                                } else {
                                    "engine_error"
                                }
                                .into(),
                            );
                        }
                    }
                }
                _ => {}
            }
            continue;
        }

        // 3. 客户端请求的响应（有 id 无 method）
        let Some(resp_id) = v.get("id").and_then(Value::as_i64) else {
            continue;
        };
        if resp_id == 1 {
            if let Some(err) = v.get("error") {
                result.error_code = Some("codex_init_failed".into());
                result.error_message = Some(err.to_string());
                break;
            }
            send_codex_rpc(
                &mut stdin,
                &json!({ "jsonrpc": "2.0", "method": "initialized", "params": {} }),
            );
            if let Some(resume_id) = req
                .resume_session_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                tried_resume = true;
                let rid = next_id;
                next_id += 1;
                let mut params = json!({
                    "threadId": resume_id,
                    "cwd": cwd_str,
                    "sandbox": perm.sandbox,
                    "approvalPolicy": perm.approval_policy,
                    "approvalsReviewer": perm.approvals_reviewer,
                    "excludeTurns": true,
                });
                if let Some(map) = params.as_object_mut() {
                    if let Some(m) = model_opt {
                        map.insert("model".into(), json!(m));
                    }
                    if let Some(tier) = service_tier_opt {
                        map.insert("serviceTier".into(), json!(tier));
                    }
                }
                thread_req_id = Some(rid);
                send_codex_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rid,
                        "method": "thread/resume",
                        "params": params
                    }),
                );
            } else {
                thread_req_id = Some(send_thread_start(&mut stdin, &mut next_id));
            }
        } else if Some(resp_id) == thread_req_id {
            if v.get("error").is_some() && tried_resume {
                tried_resume = false;
                thread_req_id = Some(send_thread_start(&mut stdin, &mut next_id));
                continue;
            }
            if let Some(err) = v.get("error") {
                result.error_code = Some("codex_thread_failed".into());
                result.error_message = Some(err.to_string());
                break;
            }
            let tid = v
                .pointer("/result/thread/id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| req.resume_session_id.clone());
            if result.actual_model.is_none() {
                result.actual_model = v
                    .pointer("/result/model")
                    .and_then(Value::as_str)
                    .map(str::to_string);
            }
            let Some(thread_id) = tid else {
                result.error_code = Some("codex_thread_missing".into());
                result.error_message = Some("Codex 未返回有效会话 ID".into());
                break;
            };
            result.native_session_id = Some(thread_id.clone());
            cb.on_native_session(&thread_id);
            active_thread_id = Some(thread_id.clone());

            let rid = next_id;
            next_id += 1;
            let mut turn_params = json!({
                "threadId": thread_id,
                "input": [{ "type": "text", "text": req.prompt }],
                "cwd": cwd_str,
                "approvalPolicy": perm.approval_policy,
                "approvalsReviewer": perm.approvals_reviewer,
                "sandboxPolicy": perm.sandbox_policy,
            });
            if let Some(map) = turn_params.as_object_mut() {
                if let Some(m) = model_opt {
                    map.insert("model".into(), json!(m));
                }
                if let Some(eff) = effort_opt {
                    map.insert("effort".into(), json!(eff));
                }
                if let Some(tier) = service_tier_opt {
                    map.insert("serviceTier".into(), json!(tier));
                }
            }
            cb.on_activity("正在思考…");
            turn_req_id = Some(rid);
            send_codex_rpc(
                &mut stdin,
                &json!({
                    "jsonrpc": "2.0",
                    "id": rid,
                    "method": "turn/start",
                    "params": turn_params
                }),
            );
        } else if Some(resp_id) == turn_req_id {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Codex 回合启动失败");
                result.error_code = Some("engine_error".into());
                result.error_message = Some(msg.to_string());
                break;
            }
            if let Some(turn_id) = v.pointer("/result/turn/id").and_then(Value::as_str) {
                active_turn_id = Some(turn_id.to_string());
                result.native_turn_id = Some(turn_id.to_string());
            }
        }
    }

    drop(stdin);
    kill_process_group(pid);
    let _ = child.kill();
    let _ = child.wait();
    let stderr_text = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    result.final_text = collected;
    result.thinking_text = collected_thinking;
    if !result.cancelled
        && result.error_message.is_none()
        && result.final_text.trim().is_empty()
        && !stderr_text.trim().is_empty()
    {
        result.error_code = Some("codex_empty".into());
        result.error_message = Some(stderr_text.trim().to_string());
    }
    result
}
