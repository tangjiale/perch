use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::{json, Value};

use crate::agent_hub::path_probe::build_child_path;
use crate::agent_hub::types::{AgentHubModel, AgentHubUsageSnapshot};

use super::{configure_process_group, kill_process_group, EngineCallbacks, EngineTurnRequest, EngineTurnResult};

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

pub fn run_codex_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let mut cmd = Command::new(&req.binary_path);
    cmd.arg("exec");
    if let Some(sid) = req.resume_session_id.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["resume", sid]);
    }
    cmd.arg("--json");
    if let Some(model) = req.model_id.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["-m", model]);
    }
    if let Some(effort) = req.effort.as_deref().filter(|s| !s.is_empty()) {
        cmd.args(["-c", &format!("model_reasoning_effort={effort}")]);
    }
    if req.fast_mode {
        cmd.args(["-c", "service_tier=fast"]);
    }
    let sandbox = if req.stage == "planning" || req.permission_mode == "plan" {
        "read-only"
    } else if req.permission_mode == "bypassPermissions" {
        "danger-full-access"
    } else {
        "workspace-write"
    };
    cmd.args(["-s", sandbox]);
    if req.resume_session_id.as_deref().filter(|s| !s.is_empty()).is_none() {
        for dir in &req.additional_dirs {
            cmd.arg("--add-dir").arg(dir);
        }
    }
    cmd.arg(&req.prompt);
    cmd.current_dir(&req.workspace_path)
        .env("PATH", build_child_path(&req.binary_path))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            result.error_code = Some("spawn_failed".into());
            result.error_message = Some(format!("无法启动 Codex：{e}"));
            return result;
        }
    };
    let pid = child.id();
    cb.on_process_started(pid);
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    if let Some(out) = stdout {
        let tx = tx.clone();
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
    drop(tx);

    let mut collected = String::new();
    loop {
        if req.cancelled.load(Ordering::SeqCst) {
            result.cancelled = true;
            kill_process_group(pid);
            let _ = child.kill();
            break;
        }
        match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(line) => {
                if let Ok(v) = serde_json::from_str::<Value>(&line) {
                    let event_type = v.get("type").and_then(Value::as_str).unwrap_or("");
                    match event_type {
                        "thread.started" => {
                            if let Some(tid) = v.get("thread_id").and_then(Value::as_str) {
                                result.native_session_id = Some(tid.to_string());
                                cb.on_native_session(tid);
                            }
                        }
                        "item.completed" | "item.started" => {
                            if let Some(item) = v.get("item") {
                                let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
                                if item_type == "agent_message" && event_type == "item.completed" {
                                    if let Some(text) = item.get("text").and_then(Value::as_str) {
                                        if !collected.is_empty() {
                                            collected.push_str("\n\n");
                                            cb.on_delta("\n\n");
                                        }
                                        collected.push_str(text);
                                        cb.on_delta(text);
                                    }
                                } else if item_type == "command_execution"
                                    || item_type == "file_change"
                                    || item_type == "mcp_tool_call"
                                {
                                    let phase = if event_type == "item.started" {
                                        "started"
                                    } else {
                                        "completed"
                                    };
                                    let dedup = item
                                        .get("id")
                                        .and_then(Value::as_str)
                                        .map(|id| format!("codex:{phase}:{id}"));
                                    cb.on_tool(phase, item_type, item, dedup.as_deref());
                                }
                            }
                        }
                        "turn.completed" => {
                            if let Some(usage) = v.get("usage") {
                                result.usage_json = Some(usage.clone());
                            }
                        }
                        "error" | "turn.failed" => {
                            let msg = v
                                .get("message")
                                .or_else(|| v.pointer("/error/message"))
                                .and_then(Value::as_str)
                                .unwrap_or("Codex 执行失败");
                            result.error_message = Some(msg.to_string());
                            if msg.to_lowercase().contains("rate limit")
                                || msg.to_lowercase().contains("quota")
                            {
                                result.error_code = Some("quota_exceeded".into());
                            } else {
                                result.error_code = Some("engine_error".into());
                            }
                        }
                        _ => {}
                    }
                } else if !line.trim().is_empty() {
                    if !collected.is_empty() {
                        collected.push('\n');
                        cb.on_delta("\n");
                    }
                    collected.push_str(&line);
                    cb.on_delta(&line);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let status = child.wait().ok();
    let stderr_text = err_handle
        .and_then(|h| h.join().ok())
        .unwrap_or_default();
    result.final_text = collected;
    if !result.cancelled && result.error_message.is_none() {
        if let Some(s) = status {
            if !s.success() && result.final_text.trim().is_empty() {
                result.error_code = Some("exit_nonzero".into());
                result.error_message = Some(if stderr_text.trim().is_empty() {
                    format!("Codex 退出码：{s}")
                } else {
                    stderr_text.trim().to_string()
                });
            }
        }
    }
    result
}
