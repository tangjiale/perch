use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent_hub::path_probe::build_child_path;
use crate::agent_hub::types::{AgentHubModel, AgentHubUsageSnapshot};

use super::{
    configure_process_group, kill_process_group, EngineCallbacks, EngineTurnRequest,
    EngineTurnResult,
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

pub fn run_stream_json_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let mut cmd = Command::new(&req.binary_path);
    let is_grok = req.agent_type == "grok";

    cmd.arg("-p").arg("--output-format").arg("stream-json");
    if !is_grok {
        cmd.arg("--verbose");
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
    let perm_mode = if req.stage == "planning" {
        "plan"
    } else {
        match req.permission_mode.as_str() {
            "plan" => "plan",
            "acceptEdits" => "acceptEdits",
            "auto" => "auto",
            "bypassPermissions" => "bypassPermissions",
            _ => "acceptEdits",
        }
    };
    cmd.args(["--permission-mode", perm_mode]);
    if !is_grok {
        for dir in &req.additional_dirs {
            cmd.arg("--add-dir").arg(dir);
        }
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

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(req.prompt.as_bytes());
        let _ = stdin.flush();
    }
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

    let mut collected = String::new();
    let mut saw_result_text = false;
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
                        "assistant" => {
                            if let Some(model) = v.pointer("/message/model").and_then(Value::as_str)
                            {
                                result.actual_model = Some(model.to_string());
                            }
                            if let Some(blocks) =
                                v.pointer("/message/content").and_then(Value::as_array)
                            {
                                for block in blocks {
                                    let btype =
                                        block.get("type").and_then(Value::as_str).unwrap_or("");
                                    if btype == "text" {
                                        if let Some(text) = block.get("text").and_then(Value::as_str)
                                        {
                                            if !text.is_empty() {
                                                if !collected.is_empty() {
                                                    collected.push_str("\n\n");
                                                    cb.on_delta("\n\n");
                                                }
                                                collected.push_str(text);
                                                cb.on_delta(text);
                                            }
                                        }
                                    } else if btype == "tool_use" {
                                        let name = block
                                            .get("name")
                                            .and_then(Value::as_str)
                                            .unwrap_or("tool");
                                        let dedup = block
                                            .get("id")
                                            .and_then(Value::as_str)
                                            .map(|id| format!("sj:start:{id}"));
                                        cb.on_tool("started", name, block, dedup.as_deref());
                                    }
                                }
                            }
                        }
                        "content_block_delta" => {
                            if let Some(text) = v.pointer("/delta/text").and_then(Value::as_str) {
                                collected.push_str(text);
                                cb.on_delta(text);
                            }
                        }
                        "user" => {
                            if let Some(blocks) =
                                v.pointer("/message/content").and_then(Value::as_array)
                            {
                                for block in blocks {
                                    if block.get("type").and_then(Value::as_str)
                                        == Some("tool_result")
                                    {
                                        let dedup = block
                                            .get("tool_use_id")
                                            .and_then(Value::as_str)
                                            .map(|id| format!("sj:done:{id}"));
                                        cb.on_tool(
                                            "completed",
                                            "tool_result",
                                            block,
                                            dedup.as_deref(),
                                        );
                                    }
                                }
                            }
                        }
                        "result" => {
                            saw_result_text = true;
                            if let Some(text) = v.get("result").and_then(Value::as_str) {
                                if collected.is_empty() && !text.is_empty() {
                                    collected.push_str(text);
                                    cb.on_delta(text);
                                }
                            }
                            let mut usage = v.get("usage").cloned().unwrap_or_else(|| json!({}));
                            if let Some(cost) = v.get("total_cost_usd").and_then(Value::as_f64) {
                                if let Some(obj) = usage.as_object_mut() {
                                    obj.insert("totalCostUsd".into(), json!(cost));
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
                        }
                        _ => {}
                    }
                } else if !line.trim().is_empty() && !saw_result_text {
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
    let stderr_text = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    result.final_text = collected;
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
