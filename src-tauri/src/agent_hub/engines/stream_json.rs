use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent_hub::path_probe::build_child_path;
use crate::agent_hub::types::{AgentHubModel, AgentHubUsageSnapshot};

use super::{
    configure_process_group, extract_reasoning_headline, format_tool_label, kill_process_group,
    truncate_chars, EngineCallbacks, EngineTurnRequest, EngineTurnResult,
};

pub fn default_claude_models(connection_id: &str) -> Vec<AgentHubModel> {
    [
        ("claude-sonnet-4-6", "Claude Sonnet 4.6", true),
        ("claude-opus-4-6", "Claude Opus 4.6", false),
        ("claude-haiku-4-5", "Claude Haiku 4.5", false),
    ]
    .into_iter()
    .map(|(id, name, is_default)| AgentHubModel {
        id: id.to_string(),
        display_name: name.to_string(),
        description: Some("使用本机 Claude Code 原生别名/模型".to_string()),
        connection_id: connection_id.to_string(),
        agent_type: "claude".to_string(),
        provider_label: "Claude Code".to_string(),
        effort_levels: vec![
            "low".into(),
            "medium".into(),
            "high".into(),
            "xhigh".into(),
            "max".into(),
        ],
        supports_fast: false,
        is_default,
        source: "builtin-alias".to_string(),
    })
    .collect()
}

pub fn parse_grok_models_output(connection_id: &str, text: &str) -> Vec<AgentHubModel> {
    let mut models = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        let (is_default, rest) = if let Some(r) = trimmed.strip_prefix("* ") {
            (true, r)
        } else if let Some(r) = trimmed.strip_prefix("- ") {
            (false, r)
        } else {
            continue;
        };
        let id = rest
            .split_whitespace()
            .next()
            .unwrap_or("")
            .trim();
        if id.is_empty() {
            continue;
        }
        models.push(AgentHubModel {
            id: id.to_string(),
            display_name: id.to_string(),
            description: if is_default {
                Some("Grok 默认模型".into())
            } else {
                None
            },
            connection_id: connection_id.to_string(),
            agent_type: "grok".to_string(),
            provider_label: "Grok".to_string(),
            effort_levels: if id.contains("4.5") {
                vec!["low".into(), "medium".into(), "high".into()]
            } else {
                vec!["low".into(), "medium".into(), "high".into(), "xhigh".into()]
            },
            supports_fast: false,
            is_default,
            source: "grok models".to_string(),
        });
    }
    models
}

pub fn list_grok_models(binary: &Path, connection_id: &str) -> Vec<AgentHubModel> {
    let mut child = match Command::new(binary)
        .arg("models")
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let deadline = Instant::now() + Duration::from_secs(6);
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            if let Ok(out) = child.wait_with_output() {
                return parse_grok_models_output(
                    connection_id,
                    &String::from_utf8_lossy(&out.stdout),
                );
            }
            return Vec::new();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Vec::new();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn parse_grok_reset_at(value: &Value) -> Option<String> {
    for ptr in ["/weekly/resetsAt", "/resetsAt", "/resetAt", "/data/resetsAt"] {
        if let Some(v) = value.pointer(ptr) {
            if let Some(s) = v.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                return Some(s.to_string());
            }
            if let Some(n) = v.as_i64() {
                let dt = if n > 10_000_000_000 {
                    chrono::DateTime::from_timestamp_millis(n)
                } else {
                    chrono::DateTime::from_timestamp(n, 0)
                };
                if let Some(dt) = dt {
                    return Some(dt.to_rfc3339());
                }
            }
        }
    }
    None
}

pub fn parse_grok_usage_json(
    connection_id: &str,
    value: &Value,
) -> (Option<String>, Vec<AgentHubUsageSnapshot>) {
    let now = chrono::Utc::now().timestamp_millis();
    let plan = value
        .get("plan")
        .or_else(|| value.pointer("/data/plan"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut out = Vec::new();
    let pct = [
        "/weekly/usedPercent",
        "/usedPercent",
        "/usagePercent",
        "/limit/usedPercent",
        "/data/usedPercent",
        "/data/weekly/usedPercent",
    ]
    .iter()
    .find_map(|ptr| value.pointer(ptr))
    .and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
    })
    .filter(|n| n.is_finite())
    .map(|n| n.clamp(0.0, 100.0));
    if let Some(used) = pct {
        let period = value
            .get("period")
            .or_else(|| value.pointer("/data/period"))
            .and_then(Value::as_str)
            .unwrap_or("weekly");
        let (window_key, window_label) = match period {
            "5h" | "rolling" => ("primary", "5h"),
            "monthly" => ("monthly", "每月"),
            _ => ("weekly", "每周"),
        };
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:quota_used_percent:{window_key}"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "quota_used_percent".to_string(),
            window_key: window_key.to_string(),
            window_label: window_label.to_string(),
            value: Some(used),
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at: parse_grok_reset_at(value),
            source_kind: "grok usage".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }
    if let Some(bal) = value
        .pointer("/payAsYouGo/balance")
        .or_else(|| value.get("credits"))
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        })
        .filter(|n| n.is_finite())
    {
        let is_credits = value.pointer("/payAsYouGo/balance").is_none();
        out.push(AgentHubUsageSnapshot {
            id: format!(
                "{connection_id}:default:{}:balance",
                if is_credits { "credits" } else { "balance" }
            ),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: if is_credits { "credits" } else { "balance" }.to_string(),
            window_key: "balance".to_string(),
            window_label: if is_credits { "积分" } else { "按量余额" }.to_string(),
            value: Some(bal),
            unit: if is_credits { "积分" } else { "US$" }.to_string(),
            direction: "remaining".to_string(),
            reset_at: None,
            source_kind: "grok usage".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }
    (plan, out)
}

pub fn parse_grok_acp_billing_json(
    connection_id: &str,
    auth_meta: Option<&Value>,
    billing_result: &Value,
) -> (Option<String>, Vec<AgentHubUsageSnapshot>) {
    let now = chrono::Utc::now().timestamp_millis();
    let email = auth_meta
        .and_then(|m| m.get("email"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let tier = billing_result
        .get("subscription_tier")
        .or_else(|| auth_meta.and_then(|m| m.get("subscription_tier")))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let account_label = match (email, tier) {
        (Some(e), Some(t)) => Some(format!("{e} ({t})")),
        (Some(e), None) => Some(e.to_string()),
        (None, Some(t)) => Some(t.to_string()),
        (None, None) => None,
    };

    let cfg = billing_result.get("config").unwrap_or(billing_result);
    let mut out = Vec::new();
    let pct = cfg
        .get("creditUsagePercent")
        .and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        })
        .filter(|n| n.is_finite())
        .map(|n| n.clamp(0.0, 100.0));
    if let Some(used) = pct {
        let period_type = cfg
            .pointer("/currentPeriod/type")
            .and_then(Value::as_str)
            .unwrap_or("USAGE_PERIOD_TYPE_WEEKLY");
        let (window_key, window_label) = if period_type.contains("MONTHLY") {
            ("monthly", "每月")
        } else if period_type.contains("5H") || period_type.contains("ROLLING") {
            ("primary", "5h")
        } else {
            ("weekly", "每周")
        };
        let reset_at = cfg
            .pointer("/currentPeriod/end")
            .or_else(|| cfg.get("billingPeriodEnd"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string);
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:quota_used_percent:{window_key}"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "quota_used_percent".to_string(),
            window_key: window_key.to_string(),
            window_label: window_label.to_string(),
            value: Some(used),
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at,
            source_kind: "grok acp billing".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }
    if let Some(bal) = cfg
        .pointer("/prepaidBalance/val")
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite() && *v > 0.0)
    {
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:balance:prepaid"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "balance".to_string(),
            window_key: "prepaid".to_string(),
            window_label: "预付余额".to_string(),
            value: Some(bal),
            unit: "US$".to_string(),
            direction: "remaining".to_string(),
            reset_at: None,
            source_kind: "grok acp billing".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }
    (account_label, out)
}

/// 通过 `grok agent stdio` 官方 ACP 接口只读查询 `_x.ai/billing`（零推理、不创建临时会话、不复制本地凭证）。
pub fn probe_grok_acp_billing(
    binary: &Path,
    connection_id: &str,
) -> Result<(Option<String>, Vec<AgentHubUsageSnapshot>), String> {
    let mut cmd = Command::new(binary);
    cmd.args(["agent", "stdio"])
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动 grok agent stdio 进程".to_string())?;
    let pid = child.id();
    let Some(mut stdin) = child.stdin.take() else {
        kill_process_group(pid);
        let _ = child.kill();
        let _ = child.wait();
        return Err("无法打开 grok agent stdio stdin".into());
    };
    let Some(stdout) = child.stdout.take() else {
        drop(stdin);
        kill_process_group(pid);
        let _ = child.kill();
        let _ = child.wait();
        return Err("无法打开 grok agent stdio stdout".into());
    };

    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });

    let deadline = Instant::now() + Duration::from_secs(8);
    let send_and_wait = |stdin: &mut std::process::ChildStdin,
                         id: i64,
                         method: &str,
                         params: Value|
     -> Result<Value, String> {
        let msg = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": method,
            "params": params
        });
        let line = serde_json::to_string(&msg).map_err(|e| e.to_string())?;
        writeln!(stdin, "{line}").map_err(|_| format!("写入 grok ACP {method} 失败"))?;
        stdin
            .flush()
            .map_err(|_| format!("刷新 grok ACP {method} 失败"))?;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Err("grok ACP 用量查询超时".into());
            }
            let wait = (deadline - now).min(Duration::from_millis(250));
            match rx.recv_timeout(wait) {
                Ok(raw) => {
                    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
                        continue;
                    };
                    if val.get("id").and_then(Value::as_i64) == Some(id) {
                        return Ok(val);
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("grok ACP 进程意外关闭".into());
                }
            }
        }
    };

    let outcome = (|| -> Result<(Option<String>, Vec<AgentHubUsageSnapshot>), String> {
        let init_resp = send_and_wait(
            &mut stdin,
            1,
            "initialize",
            json!({ "protocolVersion": 1, "clientCapabilities": {} }),
        )?;
        if let Some(err) = init_resp.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("初始化失败");
            return Err(format!("grok ACP 初始化失败：{msg}"));
        }

        let auth_resp = send_and_wait(
            &mut stdin,
            2,
            "authenticate",
            json!({ "methodId": "cached_token" }),
        )?;
        if let Some(err) = auth_resp.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("认证失败");
            return Err(format!("grok ACP 登录态校验失败（请确认已执行 grok login）：{msg}"));
        }
        let auth_meta = auth_resp.pointer("/result/_meta").cloned();

        let billing_resp = send_and_wait(&mut stdin, 3, "_x.ai/billing", json!({}))?;
        if let Some(err) = billing_resp.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("账单接口不可用");
            return Err(format!("grok ACP 账单用量查询失败：{msg}"));
        }
        let billing_result = billing_resp.get("result").cloned().unwrap_or(Value::Null);
        let (label, snaps) =
            parse_grok_acp_billing_json(connection_id, auth_meta.as_ref(), &billing_result);
        if snaps.is_empty() {
            return Err("grok ACP _x.ai/billing 未返回可识别的额度字段".into());
        }
        Ok((label, snaps))
    })();

    drop(stdin);
    kill_process_group(pid);
    let _ = child.kill();
    let _ = child.wait();
    outcome
}

/// 优先通过 `grok agent stdio` 的 `_x.ai/billing` 读取实时套餐余量；失败时再回退 `grok usage --json`。
pub fn probe_grok_usage(
    binary: &Path,
    connection_id: &str,
) -> Result<(Option<String>, Vec<AgentHubUsageSnapshot>), String> {
    let acp_err = match probe_grok_acp_billing(binary, connection_id) {
        Ok(res) => return Ok(res),
        Err(e) => e,
    };
    let mut child = Command::new(binary)
        .args(["usage", "--json"])
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| acp_err.clone())?;
    let deadline = Instant::now() + Duration::from_secs(6);
    let out = loop {
        if let Ok(Some(_)) = child.try_wait() {
            break child
                .wait_with_output()
                .map_err(|_| acp_err.clone())?;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(acp_err);
        }
        std::thread::sleep(Duration::from_millis(25));
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let lower = stderr.to_lowercase();
        if lower.contains("can't show your plan's usage") {
            return Err(acp_err);
        }
        let first_line = stderr
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("grok usage 执行失败");
        let masked = crate::agent_hub::context::mask_secrets(first_line);
        let short: String = masked.chars().take(180).collect();
        return Err(format!("{acp_err}；回退命令失败：{short}"));
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let value = serde_json::from_str::<Value>(&stdout)
        .map_err(|_| format!("{acp_err}；grok usage 返回格式无法解析"))?;
    let (plan, snaps) = parse_grok_usage_json(connection_id, &value);
    if snaps.is_empty() {
        return Err(format!("{acp_err}；grok usage 未返回可识别的套餐余量字段"));
    }
    Ok((plan, snaps))
}

pub fn claude_permission_args(stage: &str, permission_mode: &str) -> Vec<&'static str> {
    if stage == "planning" || permission_mode == "plan" {
        return vec!["--permission-mode", "plan"];
    }
    match permission_mode {
        "bypassPermissions" => vec![
            "--permission-mode",
            "bypassPermissions",
            "--dangerously-skip-permissions",
        ],
        "auto" => vec!["--permission-mode", "auto"],
        "acceptEdits" => vec!["--permission-mode", "acceptEdits"],
        _ => vec!["--permission-mode", "manual"],
    }
}

pub fn grok_permission_args(stage: &str, permission_mode: &str) -> Vec<&'static str> {
    if stage == "planning" || permission_mode == "plan" {
        return vec!["--permission-mode", "plan"];
    }
    match permission_mode {
        "bypassPermissions" => vec!["--permission-mode", "bypassPermissions", "--always-approve"],
        "acceptEdits" => vec!["--permission-mode", "auto"],
        _ => vec!["--permission-mode", "acceptEdits"],
    }
}

pub fn format_claude_permission_request(request: &Value) -> (String, Value) {
    let tool_name = request
        .get("tool_name")
        .or_else(|| request.get("toolName"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("tool");
    let input = request.get("input").unwrap_or(&Value::Null);
    let command = input
        .get("command")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let file_path = input
        .get("file_path")
        .or_else(|| input.get("path"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let reason = request
        .get("decision_reason")
        .or_else(|| request.get("reason"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let title = if let Some(cmd) = command {
        format!("Claude 请求授权：执行命令 {}", truncate_chars(cmd, 72))
    } else if let Some(fp) = file_path {
        format!("Claude 请求授权：{tool_name} {}", truncate_chars(fp, 72))
    } else {
        format!("Claude 请求授权：{tool_name}")
    };

    let mut detail = serde_json::Map::new();
    detail.insert("toolName".into(), json!(tool_name));
    if let Some(cmd) = command {
        detail.insert("command".into(), json!(cmd));
    }
    if let Some(fp) = file_path {
        detail.insert("file_path".into(), json!(fp));
    }
    if let Some(r) = reason {
        detail.insert("reason".into(), json!(r));
    }
    (title, Value::Object(detail))
}

pub fn build_claude_control_response(
    request_id: &str,
    request: &Value,
    decision: &str,
) -> Value {
    let subtype = request
        .get("subtype")
        .and_then(Value::as_str)
        .unwrap_or("");
    let is_allow = matches!(
        decision,
        "allow" | "allow_once" | "allow_session" | "accept" | "acceptForSession"
    );
    let is_session = matches!(decision, "allow_session" | "acceptForSession");

    let body = match subtype {
        "hook_callback" => json!({ "continue": true }),
        "elicitation" => {
            if is_allow {
                let mut content = serde_json::Map::new();
                if let Some(props) = request
                    .pointer("/requested_schema/properties")
                    .or_else(|| request.pointer("/requestedSchema/properties"))
                    .and_then(Value::as_object)
                {
                    for (key, schema) in props {
                        if let Some(default_val) = schema.get("default") {
                            content.insert(key.clone(), default_val.clone());
                        }
                    }
                }
                json!({ "action": "accept", "content": Value::Object(content) })
            } else {
                json!({ "action": "decline" })
            }
        }
        "can_use_tool" => {
            if is_allow {
                let updated_input = request
                    .get("input")
                    .cloned()
                    .unwrap_or_else(|| json!({}));
                let mut resp = json!({
                    "behavior": "allow",
                    "updatedInput": updated_input
                });
                if is_session {
                    if let Some(suggestions) = request
                        .get("permission_suggestions")
                        .and_then(Value::as_array)
                        .filter(|arr| !arr.is_empty())
                    {
                        if let Some(map) = resp.as_object_mut() {
                            map.insert("updatedPermissions".into(), json!(suggestions));
                        }
                    }
                }
                resp
            } else {
                json!({
                    "behavior": "deny",
                    "message": "用户拒绝了此次授权"
                })
            }
        }
        _ => {
            return json!({
                "type": "control_response",
                "response": {
                    "subtype": "error",
                    "request_id": request_id,
                    "error": format!("Unsupported control request subtype: {subtype}")
                }
            });
        }
    };

    json!({
        "type": "control_response",
        "response": {
            "subtype": "success",
            "request_id": request_id,
            "response": body
        }
    })
}

pub fn run_stream_json_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let mut cmd = Command::new(&req.binary_path);
    let is_grok = req.agent_type == "grok";

    cmd.arg("-p")
        .arg("--output-format")
        .arg("stream-json")
        .arg("--include-partial-messages");
    if !is_grok {
        cmd.arg("--input-format")
            .arg("stream-json")
            .arg("--verbose")
            .arg("--permission-prompts")
            .arg("host");
    }
    if let Some(model) = req.model_id.as_deref().filter(|s| !s.is_empty()) {
        cmd.args([if is_grok { "-m" } else { "--model" }, model]);
    }
    if let Some(effort) = req.effort.as_deref().filter(|s| !s.is_empty()) {
        cmd.args([
            if is_grok {
                "--reasoning-effort"
            } else {
                "--effort"
            },
            effort,
        ]);
    }
    let perm_args = if is_grok {
        grok_permission_args(&req.stage, &req.permission_mode)
    } else {
        claude_permission_args(&req.stage, &req.permission_mode)
    };
    cmd.args(perm_args);
    for dir in &req.additional_dirs {
        cmd.arg("--add-dir").arg(dir);
    }
    if let Some(sid) = req.resume_session_id.as_deref().filter(|s| !s.is_empty()) {
        cmd.args([if is_grok { "-r" } else { "--resume" }, sid]);
    }
    cmd.current_dir(&req.workspace_path)
        .env("PATH", build_child_path(&req.binary_path))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            result.error_code = Some("spawn_failed".into());
            result.error_message = Some(format!("无法启动 {}：{e}", req.agent_type));
            return result;
        }
    };
    let pid = child.id();
    cb.on_process_started(pid);

    let mut claude_stdin: Option<std::process::ChildStdin> = if is_grok {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(req.prompt.as_bytes());
            let _ = stdin.flush();
        }
        None
    } else if let Some(mut stdin) = child.stdin.take() {
        // 先完成 SDK initialize 握手，确保 Claude 插件、Hooks 与 MCP 完整就绪。
        let init_ctrl = json!({
            "type": "control_request",
            "request_id": "perch_init",
            "request": { "subtype": "initialize" }
        });
        if let Ok(line) = serde_json::to_string(&init_ctrl) {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
        let init_msg = json!({
            "type": "user",
            "message": {
                "role": "user",
                "content": req.prompt
            }
        });
        if let Ok(line) = serde_json::to_string(&init_msg) {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
        Some(stdin)
    } else {
        None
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

    fn is_stream_json_subagent_tool(name: &str) -> bool {
        matches!(
            name.trim().to_lowercase().as_str(),
            "agent" | "task" | "subagent" | "dispatch_agent"
        )
    }

    fn extract_stream_json_subagent_name(block: &Value) -> String {
        for ptr in [
            "/input/name",
            "/input/subagent_type",
            "/input/description",
            "/name",
        ] {
            if let Some(s) = block
                .pointer(ptr)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| {
                    !t.is_empty()
                        && !t.eq_ignore_ascii_case("agent")
                        && !t.eq_ignore_ascii_case("task")
                })
            {
                return truncate_chars(s, 36);
            }
        }
        "子代理".to_string()
    }

    struct StreamBlockState {
        kind: String,
        id: String,
        name: String,
        input_json_buf: String,
    }

    struct StreamJsonState {
        collected: String,
        collected_thinking: String,
        saw_result_text: bool,
        streamed_text_this_msg: bool,
        streamed_thinking_this_msg: bool,
        need_paragraph_break: bool,
        saw_tool_since_last_text: bool,
        active_blocks: std::collections::HashMap<u64, StreamBlockState>,
        tool_labels_by_id: std::collections::HashMap<String, String>,
        subagent_names_by_tool_id: std::collections::HashMap<String, String>,
        started_tool_ids: std::collections::HashSet<String>,
    }

    impl StreamJsonState {
        fn subagent_label_for_parent(&self, parent_tool_use_id: &str) -> String {
            self.subagent_names_by_tool_id
                .get(parent_tool_use_id)
                .cloned()
                .unwrap_or_else(|| "子代理".to_string())
        }

        fn handle_stream_event(
            &mut self,
            ev: &Value,
            parent_tool_use_id: Option<&str>,
            cb: &dyn EngineCallbacks,
        ) {
            let ev_kind = ev.get("type").and_then(Value::as_str).unwrap_or("");
            if let Some(parent_id) = parent_tool_use_id {
                // 子代理内部流事件不混入主线程正文、思考和顶层工具列表，仅更新实时活动摘要。
                if ev_kind == "content_block_start" {
                    if let Some(block) = ev.get("content_block") {
                        if block.get("type").and_then(Value::as_str) == Some("tool_use") {
                            let name = block
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("tool");
                            let label = format_tool_label(name, block);
                            let who = self.subagent_label_for_parent(parent_id);
                            cb.on_activity(&format!("[{who}] {label}"));
                        }
                    }
                }
                return;
            }
            match ev_kind {
                "message_start" => {
                    self.streamed_text_this_msg = false;
                    self.streamed_thinking_this_msg = false;
                    self.active_blocks.clear();
                    cb.on_activity("正在思考…");
                }
                "content_block_start" => {
                    let index = ev.get("index").and_then(Value::as_u64).unwrap_or(0);
                    let Some(block) = ev.get("content_block") else {
                        return;
                    };
                    let btype = block.get("type").and_then(Value::as_str).unwrap_or("");
                    if btype == "thinking" {
                        self.active_blocks.insert(
                            index,
                            StreamBlockState {
                                kind: "thinking".into(),
                                id: String::new(),
                                name: String::new(),
                                input_json_buf: String::new(),
                            },
                        );
                        cb.on_activity("正在思考…");
                    } else if btype == "text" {
                        if (self.saw_tool_since_last_text || !self.collected.is_empty())
                            && !self.collected.is_empty()
                            && !self.collected.ends_with("\n\n")
                        {
                            self.need_paragraph_break = true;
                        }
                        self.active_blocks.insert(
                            index,
                            StreamBlockState {
                                kind: "text".into(),
                                id: String::new(),
                                name: String::new(),
                                input_json_buf: String::new(),
                            },
                        );
                    } else if btype == "tool_use" {
                        let id = block
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let name = block
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("tool")
                            .to_string();
                        let label = format_tool_label(&name, block);
                        if !id.is_empty() {
                            if is_stream_json_subagent_tool(&name) {
                                self.subagent_names_by_tool_id
                                    .insert(id.clone(), extract_stream_json_subagent_name(block));
                            }
                            self.tool_labels_by_id.insert(id.clone(), label.clone());
                            if self.started_tool_ids.insert(id.clone()) {
                                let dedup = format!("sj:start:{id}");
                                self.saw_tool_since_last_text = true;
                                cb.on_tool("started", &label, block, Some(&dedup));
                            }
                        } else {
                            self.saw_tool_since_last_text = true;
                            cb.on_tool("started", &label, block, None);
                        }
                        cb.on_activity(&label);
                        self.active_blocks.insert(
                            index,
                            StreamBlockState {
                                kind: "tool_use".into(),
                                id,
                                name,
                                input_json_buf: String::new(),
                            },
                        );
                    }
                }
                "content_block_delta" => {
                    let index = ev.get("index").and_then(Value::as_u64).unwrap_or(0);
                    let Some(delta) = ev.get("delta") else {
                        return;
                    };
                    let dtype = delta.get("type").and_then(Value::as_str).unwrap_or("");
                    if dtype == "thinking_delta" || delta.get("thinking").is_some() {
                        if let Some(thinking) = delta.get("thinking").and_then(Value::as_str) {
                            if !thinking.is_empty() {
                                self.streamed_thinking_this_msg = true;
                                self.collected_thinking.push_str(thinking);
                                cb.on_thinking(thinking);
                                if let Some(headline) =
                                    extract_reasoning_headline(&self.collected_thinking)
                                {
                                    cb.on_activity(&headline);
                                } else {
                                    cb.on_activity("正在思考…");
                                }
                            }
                        }
                    } else if dtype == "text_delta" || delta.get("text").is_some() {
                        if let Some(text) = delta.get("text").and_then(Value::as_str) {
                            if !text.is_empty() {
                                self.streamed_text_this_msg = true;
                                if self.need_paragraph_break
                                    || (self.saw_tool_since_last_text
                                        && !self.collected.is_empty()
                                        && !self.collected.ends_with('\n'))
                                {
                                    self.collected.push_str("\n\n");
                                    cb.on_delta("\n\n");
                                    self.need_paragraph_break = false;
                                }
                                self.saw_tool_since_last_text = false;
                                self.collected.push_str(text);
                                cb.on_delta(text);
                                cb.on_activity("正在输出回复…");
                            }
                        }
                    } else if dtype == "input_json_delta" {
                        if let Some(part) = delta.get("partial_json").and_then(Value::as_str) {
                            if let Some(state) = self.active_blocks.get_mut(&index) {
                                if state.input_json_buf.len() + part.len() <= 64 * 1024 {
                                    state.input_json_buf.push_str(part);
                                }
                            }
                        }
                    }
                }
                "content_block_stop" => {
                    let index = ev.get("index").and_then(Value::as_u64).unwrap_or(0);
                    if let Some(state) = self.active_blocks.remove(&index) {
                        if state.kind == "tool_use" && !state.input_json_buf.is_empty() {
                            if let Ok(input_val) =
                                serde_json::from_str::<Value>(&state.input_json_buf)
                            {
                                let enriched = json!({
                                    "id": state.id,
                                    "name": state.name,
                                    "input": input_val,
                                });
                                let label = format_tool_label(&state.name, &enriched);
                                if !state.id.is_empty() {
                                    if is_stream_json_subagent_tool(&state.name) {
                                        self.subagent_names_by_tool_id.insert(
                                            state.id.clone(),
                                            extract_stream_json_subagent_name(&enriched),
                                        );
                                    }
                                    self.tool_labels_by_id.insert(state.id.clone(), label.clone());
                                }
                                cb.on_tool("updated", &label, &enriched, None);
                                cb.on_activity(&label);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let mut st = StreamJsonState {
        collected: String::new(),
        collected_thinking: String::new(),
        saw_result_text: false,
        streamed_text_this_msg: false,
        streamed_thinking_this_msg: false,
        need_paragraph_break: false,
        saw_tool_since_last_text: false,
        active_blocks: std::collections::HashMap::new(),
        tool_labels_by_id: std::collections::HashMap::new(),
        subagent_names_by_tool_id: std::collections::HashMap::new(),
        started_tool_ids: std::collections::HashSet::new(),
    };
    let mut is_compacting = false;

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
                    if let Some(sid) = v.get("session_id").and_then(Value::as_str) {
                        if !sid.is_empty() && result.native_session_id.as_deref() != Some(sid) {
                            result.native_session_id = Some(sid.to_string());
                            cb.on_native_session(sid);
                        }
                    }
                    let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
                    match kind {
                        "control_request" => {
                            if let Some(req_id) = v
                                .get("request_id")
                                .and_then(Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                            {
                                let inner = v.get("request").unwrap_or(&Value::Null);
                                let subtype = inner
                                    .get("subtype")
                                    .and_then(Value::as_str)
                                    .unwrap_or("");
                                let decision = if subtype == "hook_callback" {
                                    "allow_once".to_string()
                                } else if subtype == "can_use_tool" || subtype == "elicitation" {
                                    if req.permission_mode == "bypassPermissions" {
                                        "allow_session".to_string()
                                    } else {
                                        let (title, detail) =
                                            format_claude_permission_request(inner);
                                        cb.on_permission(req_id, &title, &detail)
                                    }
                                } else {
                                    "deny".to_string()
                                };
                                let resp =
                                    build_claude_control_response(req_id, inner, &decision);
                                if let Some(ref mut stdin) = claude_stdin {
                                    if let Ok(resp_line) = serde_json::to_string(&resp) {
                                        let _ = writeln!(stdin, "{resp_line}");
                                        let _ = stdin.flush();
                                    }
                                }
                            }
                        }
                        "system" => {
                            if let Some(model) = v.get("model").and_then(Value::as_str) {
                                if !model.is_empty() {
                                    result.actual_model = Some(model.to_string());
                                }
                            }
                            let subtype = v.get("subtype").and_then(Value::as_str).unwrap_or("");
                            if subtype == "compact_boundary" {
                                is_compacting = false;
                                let meta = v
                                    .get("compact_metadata")
                                    .or_else(|| v.get("compactMetadata"))
                                    .cloned()
                                    .unwrap_or_else(|| json!({}));
                                let trigger = meta
                                    .get("trigger")
                                    .and_then(Value::as_str)
                                    .unwrap_or("auto");
                                let pre_tokens = meta
                                    .get("pre_tokens")
                                    .or_else(|| meta.get("preTokens"))
                                    .and_then(Value::as_u64);
                                let mut detail = json!({
                                    "source": "native",
                                    "trigger": trigger,
                                });
                                if let Some(pt) = pre_tokens {
                                    if let Some(obj) = detail.as_object_mut() {
                                        obj.insert("preTokens".into(), json!(pt));
                                    }
                                }
                                cb.on_compaction("completed", &detail);
                                cb.on_activity("上下文压缩完成，继续处理…");
                            } else if matches!(
                                subtype,
                                "task_started" | "task_progress" | "task_notification"
                            ) {
                                let tool_use_id = v
                                    .get("tool_use_id")
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty());
                                let task_id = v
                                    .get("task_id")
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("task");
                                let desc = v
                                    .get("description")
                                    .or_else(|| v.get("summary"))
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("子代理任务");
                                let status_str = v
                                    .get("status")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_lowercase();
                                let kind_str = if subtype == "task_notification" {
                                    if matches!(status_str.as_str(), "failed" | "error" | "stopped") {
                                        "interrupted"
                                    } else {
                                        "completed"
                                    }
                                } else {
                                    "started"
                                };
                                let label = if let Some(tid) = tool_use_id {
                                    st.subagent_names_by_tool_id
                                        .entry(tid.to_string())
                                        .or_insert_with(|| truncate_chars(desc, 36))
                                        .clone()
                                } else {
                                    truncate_chars(desc, 36)
                                };
                                let summary = match kind_str {
                                    "completed" => format!("{label} 已完成"),
                                    "interrupted" => format!("{label} 已中断"),
                                    _ => format!("{label} 开始工作"),
                                };
                                cb.on_activity(&summary);
                                let sub_detail = json!({
                                    "id": tool_use_id.unwrap_or(task_id),
                                    "type": "subAgentActivity",
                                    "kind": kind_str,
                                    "taskId": task_id,
                                    "status": status_str,
                                    "description": desc,
                                    "_perchSubagents": [{
                                        "threadId": tool_use_id.unwrap_or(task_id),
                                        "nickname": label,
                                        "status": kind_str,
                                        "message": v.get("summary").or_else(|| v.get("description")),
                                    }],
                                });
                                if tool_use_id.is_some() {
                                    cb.on_tool("updated", &summary, &sub_detail, None);
                                } else {
                                    let phase = match kind_str {
                                        "completed" => "completed",
                                        "interrupted" => "failed",
                                        _ => "started",
                                    };
                                    let dedup = format!("sj:task:{phase}:{task_id}");
                                    cb.on_tool(phase, &summary, &sub_detail, Some(&dedup));
                                }
                            } else if subtype == "status" {
                                let status_str = v
                                    .get("status")
                                    .and_then(Value::as_str)
                                    .unwrap_or("")
                                    .to_lowercase();
                                if status_str.contains("compact") {
                                    if !is_compacting {
                                        is_compacting = true;
                                        cb.on_compaction(
                                            "started",
                                            &json!({ "source": "native", "trigger": "auto" }),
                                        );
                                    }
                                    cb.on_activity("正在压缩上下文…");
                                } else if is_compacting {
                                    is_compacting = false;
                                    cb.on_compaction(
                                        "completed",
                                        &json!({ "source": "native", "trigger": "auto" }),
                                    );
                                    cb.on_activity("上下文压缩完成，继续处理…");
                                } else {
                                    cb.on_activity("已连接，正在思考…");
                                }
                            } else {
                                cb.on_activity("已连接，正在思考…");
                            }
                        }
                        "stream_event" => {
                            let parent_id = v
                                .get("parent_tool_use_id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty());
                            if let Some(inner) = v.get("event") {
                                st.handle_stream_event(inner, parent_id, cb);
                            }
                        }
                        "message_start"
                        | "content_block_start"
                        | "content_block_delta"
                        | "content_block_stop" => {
                            let parent_id = v
                                .get("parent_tool_use_id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty());
                            st.handle_stream_event(&v, parent_id, cb);
                        }
                        "assistant" => {
                            let parent_id = v
                                .get("parent_tool_use_id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty());
                            if parent_id.is_none() {
                                if let Some(model) =
                                    v.pointer("/message/model").and_then(Value::as_str)
                                {
                                    result.actual_model = Some(model.to_string());
                                }
                            }
                            if let Some(blocks) =
                                v.pointer("/message/content").and_then(Value::as_array)
                            {
                                if let Some(pid_tool) = parent_id {
                                    let who = st.subagent_label_for_parent(pid_tool);
                                    for block in blocks {
                                        if block.get("type").and_then(Value::as_str)
                                            == Some("tool_use")
                                        {
                                            let name = block
                                                .get("name")
                                                .and_then(Value::as_str)
                                                .unwrap_or("tool");
                                            let label = format_tool_label(name, block);
                                            cb.on_activity(&format!("[{who}] {label}"));
                                        }
                                    }
                                    continue;
                                }
                                for block in blocks {
                                    let btype =
                                        block.get("type").and_then(Value::as_str).unwrap_or("");
                                    if btype == "thinking" {
                                        if !st.streamed_thinking_this_msg {
                                            if let Some(thinking) =
                                                block.get("thinking").and_then(Value::as_str)
                                            {
                                                if !thinking.is_empty() {
                                                    if !st.collected_thinking.is_empty() {
                                                        st.collected_thinking.push_str("\n\n");
                                                        cb.on_thinking("\n\n");
                                                    }
                                                    st.collected_thinking.push_str(thinking);
                                                    cb.on_thinking(thinking);
                                                    if let Some(headline) =
                                                        extract_reasoning_headline(thinking)
                                                    {
                                                        cb.on_activity(&headline);
                                                    }
                                                }
                                            }
                                        }
                                    } else if btype == "text" {
                                        if !st.streamed_text_this_msg {
                                            if let Some(text) =
                                                block.get("text").and_then(Value::as_str)
                                            {
                                                if !text.is_empty() {
                                                    if !st.collected.is_empty()
                                                        && !st.collected.ends_with('\n')
                                                    {
                                                        st.collected.push_str("\n\n");
                                                        cb.on_delta("\n\n");
                                                    }
                                                    st.saw_tool_since_last_text = false;
                                                    st.collected.push_str(text);
                                                    cb.on_delta(text);
                                                }
                                            }
                                        }
                                    } else if btype == "tool_use" {
                                        let id = block
                                            .get("id")
                                            .and_then(Value::as_str)
                                            .unwrap_or("")
                                            .to_string();
                                        let name = block
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("tool");
                                        let label = format_tool_label(name, block);
                                        if !id.is_empty() {
                                            if is_stream_json_subagent_tool(name) {
                                                st.subagent_names_by_tool_id.insert(
                                                    id.clone(),
                                                    extract_stream_json_subagent_name(block),
                                                );
                                            }
                                            st.tool_labels_by_id.insert(id.clone(), label.clone());
                                            if st.started_tool_ids.insert(id.clone()) {
                                                let dedup = format!("sj:start:{id}");
                                                st.saw_tool_since_last_text = true;
                                                cb.on_tool("started", &label, block, Some(&dedup));
                                            } else {
                                                cb.on_tool("updated", &label, block, None);
                                            }
                                        } else {
                                            st.saw_tool_since_last_text = true;
                                            cb.on_tool("started", &label, block, None);
                                        }
                                        cb.on_activity(&label);
                                    }
                                }
                            }
                        }
                        "user" => {
                            let parent_id = v
                                .get("parent_tool_use_id")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty());
                            if parent_id.is_some() {
                                continue;
                            }
                            if let Some(blocks) =
                                v.pointer("/message/content").and_then(Value::as_array)
                            {
                                for block in blocks {
                                    if block.get("type").and_then(Value::as_str)
                                        == Some("tool_result")
                                    {
                                        let tool_id = block
                                            .get("tool_use_id")
                                            .and_then(Value::as_str)
                                            .unwrap_or("");
                                        let label = if !tool_id.is_empty() {
                                            st.tool_labels_by_id
                                                .get(tool_id)
                                                .cloned()
                                                .unwrap_or_else(|| "工具调用".to_string())
                                        } else {
                                            "工具调用".to_string()
                                        };
                                        let is_error = block
                                            .get("is_error")
                                            .and_then(Value::as_bool)
                                            .unwrap_or(false);
                                        let phase = if is_error { "failed" } else { "completed" };
                                        let dedup = (!tool_id.is_empty())
                                            .then(|| format!("sj:done:{tool_id}"));
                                        cb.on_tool(phase, &label, block, dedup.as_deref());
                                        cb.on_activity("正在整理结果并继续思考…");
                                    }
                                }
                            }
                        }
                        "result" => {
                            st.saw_result_text = true;
                            if let Some(text) = v.get("result").and_then(Value::as_str) {
                                if st.collected.is_empty() && !text.is_empty() {
                                    st.collected.push_str(text);
                                    cb.on_delta(text);
                                }
                            }
                            let mut usage = v.get("usage").cloned().unwrap_or_else(|| json!({}));
                            if let Some(cost) = v.get("total_cost_usd").and_then(Value::as_f64) {
                                if let Some(obj) = usage.as_object_mut() {
                                    obj.insert("totalCostUsd".into(), json!(cost));
                                }
                            }
                            if let Some(model_usage) = v.get("modelUsage").and_then(Value::as_object)
                            {
                                if let Some(first_mu) = model_usage.values().find_map(Value::as_object)
                                {
                                    if let Some(obj) = usage.as_object_mut() {
                                        for (src_key, dst_key) in [
                                            ("contextWindow", "contextWindow"),
                                            ("inputTokens", "input_tokens"),
                                            ("outputTokens", "output_tokens"),
                                            ("cacheReadInputTokens", "cache_read_input_tokens"),
                                            ("cacheCreationInputTokens", "cache_creation_input_tokens"),
                                        ] {
                                            if !obj.contains_key(dst_key) {
                                                if let Some(val) = first_mu.get(src_key) {
                                                    if !val.is_null() {
                                                        obj.insert(dst_key.into(), val.clone());
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            result.usage_json = Some(usage);
                            if v.get("is_error").and_then(Value::as_bool) == Some(true) {
                                let msg = v
                                    .get("result")
                                    .and_then(Value::as_str)
                                    .unwrap_or("执行失败");
                                result.error_message = Some(msg.to_string());
                                result.error_code = Some(
                                    if msg.to_lowercase().contains("limit")
                                        || msg.to_lowercase().contains("quota")
                                    {
                                        "quota_exceeded"
                                    } else {
                                        "engine_error"
                                    }
                                    .into(),
                                );
                            }
                            if !is_grok {
                                drop(claude_stdin.take());
                                break;
                            }
                        }
                        _ => {}
                    }
                } else if !line.trim().is_empty() && !st.saw_result_text {
                    if !st.collected.is_empty() {
                        st.collected.push('\n');
                        cb.on_delta("\n");
                    }
                    st.collected.push_str(&line);
                    cb.on_delta(&line);
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    let status = child.wait().ok();
    let stderr_text = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    result.final_text = st.collected;
    result.thinking_text = st.collected_thinking;
    if !result.cancelled && result.error_message.is_none() {
        if let Some(s) = status {
            if !s.success() && result.final_text.trim().is_empty() {
                result.error_code = Some("exit_nonzero".into());
                result.error_message = Some(if stderr_text.trim().is_empty() {
                    format!("{} 退出码：{s}", req.agent_type)
                } else {
                    stderr_text.trim().to_string()
                });
            }
        }
    }
    result
}
