use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::agent_hub::path_probe::build_child_path;
use crate::agent_hub::types::AgentHubModel;

use super::{
    configure_process_group, extract_reasoning_headline, format_tool_label, kill_process_group,
    truncate_chars, EngineCallbacks, EngineTurnRequest, EngineTurnResult,
};

pub fn map_effort_to_pi_level(effort: Option<&str>) -> Option<&'static str> {
    match effort.map(|s| s.trim().to_lowercase()).as_deref() {
        Some("none") | Some("off") => Some("off"),
        Some("minimal") => Some("minimal"),
        Some("low") => Some("low"),
        Some("medium") => Some("medium"),
        Some("high") => Some("high"),
        Some("xhigh") => Some("xhigh"),
        _ => None,
    }
}

pub fn split_pi_model_id(model_id: &str) -> (Option<&str>, &str) {
    let trimmed = model_id.trim();
    if let Some((provider, id)) = trimmed.split_once('/') {
        let p = provider.trim();
        let i = id.trim();
        if !p.is_empty() && !i.is_empty() {
            return (Some(p), i);
        }
    }
    (None, trimmed)
}

fn read_u64_any(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
    keys.iter().find_map(|k| {
        let v = obj.get(*k)?;
        v.as_u64()
            .or_else(|| {
                v.as_f64()
                    .filter(|n| n.is_finite() && *n >= 0.0)
                    .map(|n| n as u64)
            })
            .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
    })
}

fn read_f64_any(v: &Value) -> Option<f64> {
    v.as_f64()
        .filter(|n| n.is_finite() && *n >= 0.0)
        .or_else(|| {
            v.as_str()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|n| n.is_finite() && *n >= 0.0)
        })
}

pub fn normalize_pi_usage(usage: &Value) -> Option<Value> {
    let obj = usage.as_object()?;
    let nested_tokens = obj.get("tokens").and_then(Value::as_object);
    let src = nested_tokens.unwrap_or(obj);

    let input = read_u64_any(src, &["input", "inputTokens", "input_tokens"]).unwrap_or(0);
    let output = read_u64_any(src, &["output", "outputTokens", "output_tokens"]).unwrap_or(0);
    let cache_read = read_u64_any(
        src,
        &[
            "cacheRead",
            "cache_read",
            "cacheReadInputTokens",
            "cache_read_input_tokens",
        ],
    );
    let cache_write = read_u64_any(
        src,
        &[
            "cacheWrite",
            "cache_write",
            "cacheCreationInputTokens",
            "cache_creation_input_tokens",
        ],
    );
    let explicit_total = read_u64_any(src, &["totalTokens", "total_tokens", "total"])
        .or_else(|| read_u64_any(obj, &["totalTokens", "total_tokens"]));

    let total = explicit_total
        .filter(|&n| n > 0)
        .unwrap_or_else(|| {
            input
                .saturating_add(output)
                .saturating_add(cache_read.unwrap_or(0))
                .saturating_add(cache_write.unwrap_or(0))
        });

    let cost_usd = obj
        .get("cost")
        .and_then(|c| {
            read_f64_any(c)
                .or_else(|| c.get("total").and_then(read_f64_any))
                .or_else(|| c.get("totalCostUsd").and_then(read_f64_any))
        })
        .or_else(|| obj.get("totalCostUsd").and_then(read_f64_any))
        .or_else(|| obj.get("total_cost_usd").and_then(read_f64_any));

    if total == 0 && input == 0 && output == 0 && cost_usd.is_none() {
        return None;
    }

    let mut map = serde_json::Map::new();
    map.insert("inputTokens".into(), json!(input));
    map.insert("outputTokens".into(), json!(output));
    if let Some(cr) = cache_read {
        map.insert("cacheReadInputTokens".into(), json!(cr));
    }
    if let Some(cw) = cache_write {
        map.insert("cacheCreationInputTokens".into(), json!(cw));
    }
    if total > 0 {
        map.insert("totalTokens".into(), json!(total));
    }
    if let Some(cost) = cost_usd {
        map.insert("totalCostUsd".into(), json!(cost));
    }
    if let Some(ctx) = read_u64_any(obj, &["contextWindow", "context_window"]) {
        if ctx > 0 {
            map.insert("contextWindow".into(), json!(ctx));
        }
    }
    Some(Value::Object(map))
}

fn pi_reasoning_efforts() -> Vec<String> {
    vec![
        "none".into(),
        "minimal".into(),
        "low".into(),
        "medium".into(),
        "high".into(),
        "xhigh".into(),
    ]
}

pub fn parse_pi_models_response(connection_id: &str, value: &Value) -> Vec<AgentHubModel> {
    let raw_arr = value
        .pointer("/data/models")
        .or_else(|| value.get("models"))
        .or_else(|| value.get("data"))
        .and_then(Value::as_array);
    let Some(arr) = raw_arr else {
        return Vec::new();
    };
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        let Some(raw_id) = item
            .get("id")
            .or_else(|| item.get("modelId"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let provider = item
            .get("provider")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let full_id = if let Some(p) = provider {
            if raw_id.contains('/') {
                raw_id.to_string()
            } else {
                format!("{p}/{raw_id}")
            }
        } else {
            raw_id.to_string()
        };
        if !seen.insert(full_id.clone()) {
            continue;
        }
        let display_name = item
            .get("name")
            .or_else(|| item.get("displayName"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|n| match provider {
                Some(p) if !n.to_lowercase().contains(&p.to_lowercase()) => format!("{n} ({p})"),
                _ => n.to_string(),
            })
            .unwrap_or_else(|| full_id.clone());
        let supports_reasoning = item
            .get("reasoning")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let desc = item
            .get("contextWindow")
            .and_then(Value::as_u64)
            .filter(|&n| n > 0)
            .map(|ctx| {
                if ctx >= 1_000_000 {
                    format!("上下文 {}M", ctx / 1_000_000)
                } else {
                    format!("上下文 {}k", ctx / 1000)
                }
            });
        out.push(AgentHubModel {
            id: full_id,
            display_name,
            description: desc,
            connection_id: connection_id.to_string(),
            agent_type: "pi".to_string(),
            provider_label: "Pi".to_string(),
            effort_levels: if supports_reasoning {
                pi_reasoning_efforts()
            } else {
                Vec::new()
            },
            supports_fast: false,
            is_default: out.is_empty(),
            source: "pi rpc".to_string(),
        });
    }
    out
}

pub fn parse_pi_list_models_output(connection_id: &str, text: &str) -> Vec<AgentHubModel> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.starts_with('=')
            || trimmed.starts_with("provider")
            || trimmed.starts_with("No models")
        {
            continue;
        }
        let cols: Vec<&str> = trimmed.split_whitespace().collect();
        if cols.is_empty() {
            continue;
        }
        let (full_id, display_name, reasoning) = if cols.len() >= 2 && !cols[0].contains('/') {
            let id = format!("{}/{}", cols[0], cols[1]);
            let name = format!("{} ({})", cols[1], cols[0]);
            let has_reasoning = cols.iter().any(|c| {
                let l = c.to_lowercase();
                l == "yes" || l == "true" || l == "thinking"
            });
            (id, name, has_reasoning)
        } else {
            let id = cols[0].to_string();
            if id.eq_ignore_ascii_case("model") {
                continue;
            }
            let has_reasoning = cols.iter().skip(1).any(|c| {
                let l = c.to_lowercase();
                l == "yes" || l == "true" || l == "thinking"
            });
            (id.clone(), id, has_reasoning)
        };
        if !seen.insert(full_id.clone()) {
            continue;
        }
        out.push(AgentHubModel {
            id: full_id,
            display_name,
            description: None,
            connection_id: connection_id.to_string(),
            agent_type: "pi".to_string(),
            provider_label: "Pi".to_string(),
            effort_levels: if reasoning {
                pi_reasoning_efforts()
            } else {
                Vec::new()
            },
            supports_fast: false,
            is_default: out.is_empty(),
            source: "pi --list-models".to_string(),
        });
    }
    out
}

pub fn probe_pi_models(binary: &Path, connection_id: &str) -> Vec<AgentHubModel> {
    let mut cmd = Command::new(binary);
    cmd.args(["--mode", "rpc", "--no-session"])
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut cmd);

    let mut models = Vec::new();
    if let Ok(mut child) = cmd.spawn() {
        let pid = child.id();
        if let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) {
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
            let req = json!({ "id": "models", "type": "get_available_models" });
            if let Ok(line) = serde_json::to_string(&req) {
                let _ = writeln!(stdin, "{line}");
                let _ = stdin.flush();
            }
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline {
                let wait = deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(120));
                let Ok(line) = rx.recv_timeout(wait) else {
                    continue;
                };
                let Ok(v) = serde_json::from_str::<Value>(&line) else {
                    continue;
                };
                if v.get("type").and_then(Value::as_str) == Some("response")
                    && (v.get("id").and_then(Value::as_str) == Some("models")
                        || v.get("command").and_then(Value::as_str) == Some("get_available_models"))
                {
                    if v.get("success").and_then(Value::as_bool) != Some(false) {
                        models = parse_pi_models_response(connection_id, &v);
                    }
                    break;
                }
            }
            drop(stdin);
        }
        kill_process_group(pid);
        let _ = child.kill();
        let _ = child.wait();
    }

    if !models.is_empty() {
        return models;
    }

    if let Some(out) = super::acp::run_cli_stdout(binary, &["--list-models"], 8) {
        return parse_pi_list_models_output(connection_id, &out);
    }
    Vec::new()
}

fn send_json_line(stdin: &mut std::process::ChildStdin, obj: &Value) {
    if let Ok(line) = serde_json::to_string(obj) {
        let _ = writeln!(stdin, "{line}");
        let _ = stdin.flush();
    }
}

pub fn build_pi_extension_ui_response(ev: &Value, decision: Option<&str>) -> Option<Value> {
    let method = ev.get("method").and_then(Value::as_str).unwrap_or("");
    let id = ev.get("id").and_then(Value::as_str).unwrap_or("");
    if id.is_empty() {
        return None;
    }
    match method {
        "confirm" => {
            let confirmed = matches!(
                decision,
                Some("allow" | "allow_once" | "allow_session" | "accept" | "acceptForSession")
            );
            Some(json!({
                "type": "extension_ui_response",
                "id": id,
                "confirmed": confirmed
            }))
        }
        "select" | "input" | "editor" => Some(json!({
            "type": "extension_ui_response",
            "id": id,
            "cancelled": true
        })),
        _ => None,
    }
}

fn extract_pi_tool_args_label(name: &str, args: &Value) -> String {
    let detail = if args.is_object() {
        args.clone()
    } else {
        json!({})
    };
    format_tool_label(name, &detail)
}

/// Pi (`@mariozechner/pi-coding-agent`) 无头 JSON-RPC stdio 引擎。
pub fn run_pi_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let mut cmd = Command::new(&req.binary_path);
    cmd.args(["--mode", "rpc"]);
    if let Some(sid) = req
        .resume_session_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && Path::new(s).is_file())
    {
        cmd.args(["--session", sid]);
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
            result.error_message = Some(format!("无法启动 Pi RPC：{e}"));
            return result;
        }
    };
    let pid = child.id();
    cb.on_process_started(pid);

    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => {
            result.error_code = Some("stdio_failed".into());
            result.error_message = Some("无法打开 Pi stdin".into());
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

    cb.on_activity("正在连接 Pi…");

    if let Some(raw_model) = req
        .model_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (provider, id) = split_pi_model_id(raw_model);
        if let Some(p) = provider {
            send_json_line(
                &mut stdin,
                &json!({
                    "id": "set_model",
                    "type": "set_model",
                    "provider": p,
                    "modelId": id
                }),
            );
        }
    }
    if let Some(level) = map_effort_to_pi_level(req.effort.as_deref()) {
        send_json_line(
            &mut stdin,
            &json!({
                "id": "set_thinking",
                "type": "set_thinking_level",
                "level": level
            }),
        );
    }
    send_json_line(&mut stdin, &json!({ "id": "init_state", "type": "get_state" }));

    let trimmed_prompt = req.prompt.trim_start();
    let is_compact_cmd = trimmed_prompt == "/compact" || trimmed_prompt.starts_with("/compact ");
    if is_compact_cmd {
        let focus = trimmed_prompt
            .strip_prefix("/compact")
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let mut obj = json!({ "id": "compact", "type": "compact" });
        if let Some(f) = focus {
            if let Some(map) = obj.as_object_mut() {
                map.insert("customInstructions".into(), json!(f));
            }
        }
        cb.on_compaction("started", &json!({ "source": "native", "trigger": "manual" }));
        cb.on_activity("正在按 Pi 原生规则压缩上下文…");
        send_json_line(&mut stdin, &obj);
    } else {
        cb.on_activity("正在思考…");
        send_json_line(
            &mut stdin,
            &json!({
                "id": "prompt",
                "type": "prompt",
                "message": req.prompt
            }),
        );
    }

    let mut collected = String::new();
    let mut collected_thinking = String::new();
    let mut saw_tool_since_last_text = false;
    let mut tool_titles: HashMap<String, String> = HashMap::new();
    let mut awaiting_stats_deadline: Option<Instant> = None;

    loop {
        if req.cancelled.load(Ordering::SeqCst) {
            result.cancelled = true;
            send_json_line(&mut stdin, &json!({ "id": "abort", "type": "abort" }));
            kill_process_group(pid);
            let _ = child.kill();
            break;
        }
        if let Some(deadline) = awaiting_stats_deadline {
            if Instant::now() >= deadline {
                break;
            }
        }
        let line = match rx.recv_timeout(Duration::from_millis(120)) {
            Ok(l) => l,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };
        let Ok(v) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let ev_type = v.get("type").and_then(Value::as_str).unwrap_or("");

        match ev_type {
            "response" => {
                let rid = v.get("id").and_then(Value::as_str).unwrap_or("");
                let ok = v.get("success").and_then(Value::as_bool).unwrap_or(true);
                match rid {
                    "init_state" if ok => {
                        if let Some(session_file) = v
                            .pointer("/data/sessionFile")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            result.native_session_id = Some(session_file.to_string());
                            cb.on_native_session(session_file);
                        }
                        if result.actual_model.is_none() {
                            let prov = v.pointer("/data/model/provider").and_then(Value::as_str);
                            let mid = v.pointer("/data/model/id").and_then(Value::as_str);
                            if let (Some(p), Some(m)) = (prov, mid) {
                                result.actual_model = Some(format!("{p}/{m}"));
                            } else if let Some(m) = mid {
                                result.actual_model = Some(m.to_string());
                            }
                        }
                    }
                    "compact" => {
                        if ok {
                            if let Some(summary) = v
                                .pointer("/data/summary")
                                .and_then(Value::as_str)
                                .filter(|s| !s.trim().is_empty())
                            {
                                collected = summary.to_string();
                            }
                            let mut detail = json!({ "source": "native", "trigger": "manual" });
                            if let Some(pt) = v
                                .pointer("/data/tokensBefore")
                                .and_then(Value::as_u64)
                            {
                                if let Some(map) = detail.as_object_mut() {
                                    map.insert("preTokens".into(), json!(pt));
                                }
                            }
                            cb.on_compaction("completed", &detail);
                        } else {
                            let msg = v
                                .get("error")
                                .and_then(Value::as_str)
                                .unwrap_or("Pi 上下文压缩失败");
                            result.error_code = Some("compact_failed".into());
                            result.error_message = Some(msg.to_string());
                        }
                        send_json_line(&mut stdin, &json!({ "id": "stats", "type": "get_session_stats" }));
                        awaiting_stats_deadline = Some(Instant::now() + Duration::from_millis(1500));
                    }
                    "prompt" if !ok => {
                        let msg = v
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("Pi 执行失败");
                        result.error_code = Some("engine_error".into());
                        result.error_message = Some(msg.to_string());
                        break;
                    }
                    "stats" => {
                        if ok {
                            if let Some(data) = v.get("data") {
                                if let Some(norm) = normalize_pi_usage(data) {
                                    result.usage_json = Some(norm);
                                }
                                if let Some(session_file) = data
                                    .get("sessionFile")
                                    .and_then(Value::as_str)
                                    .map(str::trim)
                                    .filter(|s| !s.is_empty())
                                {
                                    if result.native_session_id.is_none() {
                                        result.native_session_id = Some(session_file.to_string());
                                        cb.on_native_session(session_file);
                                    }
                                }
                            }
                        }
                        break;
                    }
                    _ => {}
                }
            }
            "message_update" => {
                let sub = v
                    .get("assistantMessageEvent")
                    .unwrap_or(&Value::Null);
                let sub_type = sub.get("type").and_then(Value::as_str).unwrap_or("");
                match sub_type {
                    "text_delta" => {
                        if let Some(delta) = sub.get("delta").and_then(Value::as_str) {
                            if !delta.is_empty() {
                                if saw_tool_since_last_text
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
                    "thinking_delta" => {
                        if let Some(delta) = sub.get("delta").and_then(Value::as_str) {
                            if !delta.is_empty() {
                                collected_thinking.push_str(delta);
                                cb.on_thinking(delta);
                                if let Some(headline) =
                                    extract_reasoning_headline(&collected_thinking)
                                {
                                    cb.on_activity(&headline);
                                } else {
                                    cb.on_activity("正在思考…");
                                }
                            }
                        }
                    }
                    "error" => {
                        let msg = sub
                            .get("error")
                            .or_else(|| sub.pointer("/error/errorMessage"))
                            .and_then(Value::as_str)
                            .unwrap_or("Pi 模型输出错误");
                        result.error_code = Some("engine_error".into());
                        result.error_message = Some(msg.to_string());
                    }
                    _ => {}
                }
            }
            "tool_execution_start" => {
                let tool_id = v
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let raw_name = v
                    .get("toolName")
                    .or_else(|| v.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                let args = v.get("args").unwrap_or(&Value::Null);
                let label = extract_pi_tool_args_label(raw_name, args);
                if !tool_id.is_empty() {
                    tool_titles.insert(tool_id.clone(), label.clone());
                }
                let dedup = (!tool_id.is_empty()).then(|| format!("pi:start:{tool_id}"));
                let detail = json!({ "toolCallId": tool_id, "name": raw_name, "args": args });
                saw_tool_since_last_text = true;
                cb.on_tool("started", &label, &detail, dedup.as_deref());
                cb.on_activity(&label);
            }
            "tool_execution_end" => {
                let tool_id = v
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let raw_name = v
                    .get("toolName")
                    .or_else(|| v.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("tool");
                let label = tool_titles
                    .get(&tool_id)
                    .cloned()
                    .unwrap_or_else(|| format_tool_label(raw_name, &Value::Null));
                let is_error = v.get("isError").and_then(Value::as_bool).unwrap_or(false);
                let phase = if is_error { "failed" } else { "completed" };
                let dedup = (!tool_id.is_empty()).then(|| format!("pi:{phase}:{tool_id}"));
                let detail = json!({
                    "toolCallId": tool_id,
                    "name": raw_name,
                    "isError": is_error,
                    "result": v.get("result")
                });
                cb.on_tool(phase, &label, &detail, dedup.as_deref());
                cb.on_activity(if is_error {
                    "工具执行失败，继续分析…"
                } else {
                    "正在继续思考…"
                });
            }
            "auto_compaction_start" => {
                cb.on_compaction("started", &json!({ "source": "native", "trigger": "auto" }));
                cb.on_activity("正在自动压缩上下文…");
            }
            "auto_compaction_end" => {
                let mut detail = json!({ "source": "native", "trigger": "auto" });
                if let Some(pt) = v.pointer("/result/tokensBefore").and_then(Value::as_u64) {
                    if let Some(map) = detail.as_object_mut() {
                        map.insert("preTokens".into(), json!(pt));
                    }
                }
                cb.on_compaction("completed", &detail);
                cb.on_activity("上下文压缩完成，继续处理…");
            }
            "message_end" => {
                if let Some(msg) = v.get("message") {
                    if msg.get("role").and_then(Value::as_str) == Some("assistant") {
                        if let Some(u) = msg.get("usage").and_then(normalize_pi_usage) {
                            result.usage_json = Some(u);
                        }
                        if let Some(m) = msg
                            .get("model")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        {
                            let prov = msg.get("provider").and_then(Value::as_str);
                            result.actual_model = Some(match prov {
                                Some(p) if !m.contains('/') => format!("{p}/{m}"),
                                _ => m.to_string(),
                            });
                        }
                        if collected.is_empty() {
                            if let Some(blocks) = msg.get("content").and_then(Value::as_array) {
                                let text = blocks
                                    .iter()
                                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                                    .filter_map(|b| b.get("text").and_then(Value::as_str))
                                    .collect::<Vec<_>>()
                                    .join("");
                                if !text.is_empty() {
                                    collected = text;
                                }
                            }
                        }
                        if let Some(err) = msg
                            .get("errorMessage")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                        {
                            result.error_code = Some("engine_error".into());
                            result.error_message = Some(truncate_chars(err, 400));
                        }
                    }
                }
            }
            "extension_ui_request" => {
                let ui_method = v.get("method").and_then(Value::as_str).unwrap_or("");
                let ui_id = v.get("id").and_then(Value::as_str).unwrap_or("");
                let resp = if ui_method == "confirm" {
                    let decision = if req.permission_mode == "bypassPermissions" {
                        "allow_session".to_string()
                    } else {
                        let title = v
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Pi 扩展请求确认");
                        let detail = json!({
                            "message": v.get("message").and_then(Value::as_str).unwrap_or(""),
                            "toolName": "pi_extension",
                        });
                        cb.on_permission(ui_id, title, &detail)
                    };
                    build_pi_extension_ui_response(&v, Some(&decision))
                } else {
                    build_pi_extension_ui_response(&v, None)
                };
                if let Some(payload) = resp {
                    send_json_line(&mut stdin, &payload);
                }
            }
            "agent_end" if awaiting_stats_deadline.is_none() => {
                send_json_line(
                    &mut stdin,
                    &json!({ "id": "stats", "type": "get_session_stats" }),
                );
                awaiting_stats_deadline = Some(Instant::now() + Duration::from_millis(1500));
            }
            _ => {}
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
        result.error_code = Some("pi_empty".into());
        result.error_message = Some(stderr_text.trim().to_string());
    }
    result
}
