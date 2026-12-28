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
    configure_process_group, kill_process_group, EngineCallbacks, EngineTurnRequest,
    EngineTurnResult,
};

fn strip_agy_effort_suffix(id: &str, display_name: &str) -> (String, String, Option<&'static str>) {
    let lower = id.to_lowercase();
    let suffix_match = [
        ("-xhigh", "xhigh", "(xhigh)"),
        ("-medium", "medium", "(medium)"),
        ("-high", "high", "(high)"),
        ("-low", "low", "(low)"),
    ]
    .into_iter()
    .find(|(suf, _, _)| lower.ends_with(suf));
    let Some((id_suf, effort, label_suf)) = suffix_match else {
        return (id.to_string(), display_name.to_string(), None);
    };
    let base_id = id[..id.len() - id_suf.len()].to_string();
    let trimmed_name = display_name.trim();
    let clean_name = if trimmed_name.to_lowercase().ends_with(label_suf) {
        trimmed_name[..trimmed_name.len() - label_suf.len()]
            .trim()
            .to_string()
    } else {
        trimmed_name.to_string()
    };
    (base_id, clean_name, Some(effort))
}

pub fn resolve_agy_model_id(model_id: &str, effort: Option<&str>) -> String {
    let lower = model_id.to_lowercase();
    if lower.contains("orchestrator")
        || lower.ends_with("-low")
        || lower.ends_with("-medium")
        || lower.ends_with("-high")
        || lower.ends_with("-xhigh")
    {
        return model_id.to_string();
    }
    let eff = match effort.map(str::to_lowercase).as_deref() {
        Some("low") => "low",
        Some("medium") => "medium",
        Some("high") => "high",
        Some("xhigh") => "xhigh",
        _ => "high",
    };
    format!("{model_id}-{eff}")
}

pub fn parse_agy_models_output(connection_id: &str, text: &str) -> Vec<AgentHubModel> {
    let effort_order = ["low", "medium", "high", "xhigh"];
    let mut out: Vec<AgentHubModel> = Vec::new();
    let mut index_by_base: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with("Fetching") {
            continue;
        }
        let mut parts = trimmed.splitn(2, '\t');
        let id = parts.next().unwrap_or("").trim();
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        let display_name = parts
            .next()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id);
        let (base_id, clean_name, effort) = strip_agy_effort_suffix(id, display_name);
        if let Some(&idx) = index_by_base.get(&base_id) {
            if let Some(eff) = effort {
                let eff_s = eff.to_string();
                if !out[idx].effort_levels.contains(&eff_s) {
                    out[idx].effort_levels.push(eff_s);
                    out[idx].effort_levels.sort_by_key(|e| {
                        effort_order
                            .iter()
                            .position(|x| x == e)
                            .unwrap_or(effort_order.len())
                    });
                }
            }
            continue;
        }
        let idx = out.len();
        index_by_base.insert(base_id.clone(), idx);
        let effort_levels = effort.map(|e| vec![e.to_string()]).unwrap_or_default();
        out.push(AgentHubModel {
            id: base_id,
            display_name: clean_name,
            description: None,
            connection_id: connection_id.to_string(),
            agent_type: "antigravity".to_string(),
            provider_label: "Antigravity".to_string(),
            effort_levels,
            supports_fast: false,
            is_default: idx == 0,
            source: "agy models".to_string(),
        });
    }
    out
}

pub fn parse_opencode_models_output(connection_id: &str, text: &str) -> Vec<AgentHubModel> {
    let mut out = Vec::new();
    for line in text.lines().take(120) {
        let id = line.trim();
        if id.is_empty() || id.contains(' ') {
            continue;
        }
        out.push(AgentHubModel {
            id: id.to_string(),
            display_name: id.to_string(),
            description: None,
            connection_id: connection_id.to_string(),
            agent_type: "opencode".to_string(),
            provider_label: "OpenCode".to_string(),
            effort_levels: Vec::new(),
            supports_fast: false,
            is_default: out.is_empty(),
            source: "opencode models".to_string(),
        });
    }
    out
}

fn format_deepseek_display_name(id: &str) -> String {
    id.split('-')
        .map(|part| {
            if part.eq_ignore_ascii_case("deepseek") {
                "DeepSeek".to_string()
            } else if part.starts_with('v')
                && part.len() > 1
                && part[1..].chars().all(|c| c.is_ascii_digit() || c == '.')
            {
                part.to_ascii_uppercase()
            } else {
                let mut chars = part.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn deepseek_model_rank(id: &str) -> u8 {
    let lower = id.to_lowercase();
    if lower == "deepseek-flash" {
        0
    } else if lower == "deepseek-v4-pro" {
        1
    } else if lower.starts_with("deepseek-v4") {
        2
    } else {
        3
    }
}

pub fn parse_deepseek_models_json(
    connection_id: &str,
    agent_type: &str,
    provider_label: &str,
    value: &Value,
) -> Vec<AgentHubModel> {
    let Some(arr) = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
    else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut ids = Vec::new();
    for item in arr {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if seen.insert(id.to_string()) {
            ids.push(id.to_string());
        }
    }
    ids.sort_by(|a, b| {
        deepseek_model_rank(a)
            .cmp(&deepseek_model_rank(b))
            .then_with(|| a.cmp(b))
    });
    ids.into_iter()
        .enumerate()
        .map(|(idx, id)| {
            AgentHubModel {
                display_name: format_deepseek_display_name(&id),
                description: Some("DeepSeek 官方模型".into()),
                connection_id: connection_id.to_string(),
                agent_type: agent_type.to_string(),
                provider_label: provider_label.to_string(),
                effort_levels: vec!["low".into(), "medium".into(), "high".into()],
                supports_fast: false,
                is_default: idx == 0,
                source: "deepseek models api".to_string(),
                id,
            }
        })
        .collect()
}

pub fn default_deepseek_models(
    connection_id: &str,
    agent_type: &str,
    provider_label: &str,
    description: &str,
) -> Vec<AgentHubModel> {
    [
        ("deepseek-flash", "DeepSeek Flash", true),
        ("deepseek-v4-pro", "DeepSeek V4 Pro", false),
    ]
    .into_iter()
    .map(|(id, name, is_default)| AgentHubModel {
        id: id.to_string(),
        display_name: name.to_string(),
        description: Some(description.to_string()),
        connection_id: connection_id.to_string(),
        agent_type: agent_type.to_string(),
        provider_label: provider_label.to_string(),
        effort_levels: vec!["low".into(), "medium".into(), "high".into()],
        supports_fast: false,
        is_default,
        source: "deepseek-official-default".to_string(),
    })
    .collect()
}

pub fn default_dsh_models(connection_id: &str) -> Vec<AgentHubModel> {
    default_deepseek_models(
        connection_id,
        "dsh",
        "DSH Harness",
        "使用本机 DSH Harness 官方 DeepSeek 模型",
    )
}

fn format_glm_display_name(id: &str) -> String {
    id.split('-')
        .map(|part| {
            if part.eq_ignore_ascii_case("glm") {
                "GLM".to_string()
            } else {
                let mut chars = part.chars();
                match chars.next() {
                    Some(c) => format!("{}{}", c.to_ascii_uppercase(), chars.as_str()),
                    None => String::new(),
                }
            }
        })
        .collect::<Vec<_>>()
        .join("-")
}

fn glm_model_rank(id: &str) -> u8 {
    let lower = id.to_lowercase();
    if lower.starts_with("glm-5") {
        0
    } else if lower.starts_with("glm-4.7") {
        1
    } else if lower.starts_with("glm-4.6") {
        2
    } else if lower.starts_with("glm-4.5") {
        3
    } else if lower.starts_with("glm-4") {
        4
    } else {
        5
    }
}

pub fn parse_glm_models_json(
    connection_id: &str,
    host: &str,
    value: &Value,
) -> Vec<AgentHubModel> {
    let raw_arr = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(arr) = raw_arr else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut all_ids = Vec::new();
    for item in arr {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if seen.insert(id.to_string()) {
            all_ids.push(id.to_string());
        }
    }
    let blocked = [
        "embedding",
        "rerank",
        "cogview",
        "cogvideo",
        "charglm",
        "emohaa",
        "realtime",
        "asr",
        "tts",
    ];
    let mut ids: Vec<String> = all_ids
        .iter()
        .filter(|id| {
            let l = id.to_lowercase();
            !blocked.iter().any(|b| l.contains(b))
        })
        .cloned()
        .collect();
    if ids.is_empty() {
        ids = all_ids;
    }
    ids.sort_by(|a, b| glm_model_rank(a).cmp(&glm_model_rank(b)).then_with(|| b.cmp(a)));
    ids.into_iter()
        .enumerate()
        .map(|(idx, id)| {
            AgentHubModel {
                display_name: format_glm_display_name(&id),
                description: Some(format!("智谱 Coding Plan（经 {host} 执行）")),
                connection_id: connection_id.to_string(),
                agent_type: "glm_coding_plan".to_string(),
                provider_label: "GLM Coding Plan".to_string(),
                effort_levels: vec!["low".into(), "medium".into(), "high".into()],
                supports_fast: false,
                is_default: idx == 0,
                source: "glm models api".to_string(),
                id,
            }
        })
        .collect()
}

pub fn default_glm_coding_models(connection_id: &str, host: &str) -> Vec<AgentHubModel> {
    [
        ("glm-5", "GLM-5", true),
        ("glm-4.7", "GLM-4.7", false),
        ("glm-4.6", "GLM-4.6", false),
        ("glm-4.5", "GLM-4.5", false),
        ("glm-4.5-air", "GLM-4.5-Air", false),
    ]
    .into_iter()
    .map(|(id, name, is_default)| AgentHubModel {
        id: id.to_string(),
        display_name: name.to_string(),
        description: Some(format!("智谱 Coding Plan（经 {host} 执行）")),
        connection_id: connection_id.to_string(),
        agent_type: "glm_coding_plan".to_string(),
        provider_label: "GLM Coding Plan".to_string(),
        effort_levels: vec!["low".into(), "medium".into(), "high".into()],
        supports_fast: false,
        is_default,
        source: "glm-coding-default".to_string(),
    })
    .collect()
}

pub fn parse_agy_usage_json(
    connection_id: &str,
    account_key: &str,
    value: &Value,
) -> Vec<AgentHubUsageSnapshot> {
    let now = Utc::now().timestamp_millis();
    let Some(groups) = value
        .pointer("/command/data/groups")
        .or_else(|| value.pointer("/data/groups"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for group in groups {
        let gname = group.get("name").and_then(Value::as_str).unwrap_or("Quota");
        let short_group = if gname.to_lowercase().contains("gemini") {
            "Gemini"
        } else if gname.to_lowercase().contains("claude") {
            "Claude/GPT"
        } else {
            gname
        };
        let Some(buckets) = group.get("buckets").and_then(Value::as_array) else {
            continue;
        };
        for bucket in buckets {
            let Some(id) = bucket.get("id").and_then(Value::as_str) else {
                continue;
            };
            let window = bucket.get("window").and_then(Value::as_str).unwrap_or("");
            let wlabel = if window == "weekly" {
                format!("{short_group} 周")
            } else if window == "5h" {
                format!("{short_group} 5h")
            } else {
                bucket
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .to_string()
            };
            let used_percent = bucket
                .get("remaining_fraction")
                .and_then(Value::as_f64)
                .map(|rem| ((1.0 - rem.clamp(0.0, 1.0)) * 100.0).round());
            let reset_at = bucket
                .get("reset_time")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            out.push(AgentHubUsageSnapshot {
                id: format!("{connection_id}:{account_key}:quota_used_percent:{id}"),
                connection_id: connection_id.to_string(),
                account_key: account_key.to_string(),
                metric_kind: "quota_used_percent".to_string(),
                window_key: id.to_string(),
                window_label: wlabel,
                value: used_percent,
                unit: "%".to_string(),
                direction: "used".to_string(),
                reset_at,
                source_kind: "agy usage".to_string(),
                confidence: "official".to_string(),
                status: if used_percent.is_some() {
                    "fresh"
                } else {
                    "unavailable"
                }
                .to_string(),
                observed_at: now,
            });
        }
    }
    out
}

pub fn run_cli_stdout(binary: &Path, args: &[&str], timeout_secs: u64) -> Option<String> {
    let mut child = Command::new(binary)
        .args(args)
        .env("PATH", build_child_path(binary))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            let out = child.wait_with_output().ok()?;
            if !out.status.success() {
                return None;
            }
            return Some(String::from_utf8_lossy(&out.stdout).to_string());
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

pub fn list_models_for_acp_agent(
    binary: &Path,
    connection_id: &str,
    agent_type: &str,
) -> Vec<AgentHubModel> {
    match agent_type {
        "antigravity" => run_cli_stdout(binary, &["models"], 10)
            .map(|t| parse_agy_models_output(connection_id, &t))
            .unwrap_or_default(),
        "opencode" => run_cli_stdout(binary, &["models"], 10)
            .map(|t| parse_opencode_models_output(connection_id, &t))
            .unwrap_or_default(),
        "dsh" => default_dsh_models(connection_id),
        _ => Vec::new(),
    }
}

pub fn probe_agy_usage(binary: &Path, connection_id: &str) -> Vec<AgentHubUsageSnapshot> {
    let Some(stdout) = run_cli_stdout(binary, &["usage", "--json"], 12) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&stdout) else {
        return Vec::new();
    };
    parse_agy_usage_json(connection_id, "default", &value)
}

pub fn parse_opencode_stats_json(
    connection_id: &str,
    value: &Value,
) -> Vec<AgentHubUsageSnapshot> {
    let now = Utc::now().timestamp_millis();
    let cost = value.get("cost").and_then(Value::as_f64);
    if let Some(c) = cost {
        return vec![AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:daily_spend:today"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "daily_spend".to_string(),
            window_key: "today".to_string(),
            window_label: "今日".to_string(),
            value: Some(c),
            unit: "US$".to_string(),
            direction: "used".to_string(),
            reset_at: None,
            source_kind: "opencode stats".to_string(),
            confidence: "native_reported".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        }];
    }
    Vec::new()
}

pub fn probe_opencode_stats(binary: &Path, connection_id: &str) -> Vec<AgentHubUsageSnapshot> {
    let Some(stdout) = run_cli_stdout(binary, &["stats", "--days", "0", "--json"], 8) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&stdout) else {
        return Vec::new();
    };
    parse_opencode_stats_json(connection_id, &value)
}

pub fn parse_glm_quota_json(connection_id: &str, value: &Value) -> Vec<AgentHubUsageSnapshot> {
    let now = Utc::now().timestamp_millis();
    let Some(limits) = value
        .pointer("/data/limits")
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for item in limits {
        let limit_type = item.get("type").and_then(Value::as_str).unwrap_or("");
        let unit_code = item.get("unit").and_then(Value::as_i64).unwrap_or(0);
        let pct = item.get("percentage").and_then(Value::as_f64);
        let reset_at = item
            .get("nextResetTime")
            .and_then(Value::as_i64)
            .and_then(|ms| chrono::DateTime::from_timestamp_millis(ms).map(|dt| dt.to_rfc3339()));
        let (metric_kind, window_key, window_label) = match (limit_type, unit_code) {
            ("TOKENS_LIMIT", 3) => ("quota_used_percent", "primary", "5h"),
            ("TOKENS_LIMIT", 6) => ("quota_used_percent", "secondary", "每周"),
            ("TIME_LIMIT", _) | (_, 5) => ("mcp_quota_percent", "mcp", "MCP"),
            _ => continue,
        };
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:{metric_kind}:{window_key}"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: metric_kind.to_string(),
            window_key: window_key.to_string(),
            window_label: window_label.to_string(),
            value: pct,
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at,
            source_kind: "glm quota api".to_string(),
            confidence: "official".to_string(),
            status: if pct.is_some() { "fresh" } else { "unavailable" }.to_string(),
            observed_at: now,
        });
    }
    out
}

fn parse_number_value(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
        .filter(|n| n.is_finite())
}

fn parse_reset_timestamp(obj: &Value, now: chrono::DateTime<Utc>) -> Option<String> {
    for key in ["resetsAt", "resetAt", "reset_at"] {
        if let Some(v) = obj.get(key) {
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
    for key in ["resetInSec", "resetInSeconds", "reset_in_sec"] {
        if let Some(sec) = obj.get(key).and_then(Value::as_i64).filter(|s| *s > 0) {
            return Some((now + chrono::Duration::seconds(sec)).to_rfc3339());
        }
    }
    None
}

pub fn parse_opencode_go_usage_json(
    connection_id: &str,
    value: &Value,
) -> Vec<AgentHubUsageSnapshot> {
    let now_dt = Utc::now();
    let now = now_dt.timestamp_millis();
    let root = value
        .pointer("/data/go")
        .or_else(|| value.get("go"))
        .or_else(|| value.get("data"))
        .or_else(|| value.get("usage"))
        .unwrap_or(value);
    let mut out = Vec::new();
    let windows: &[(&[&str], &str, &str)] = &[
        (&["rollingUsage", "rolling", "fiveHour", "5h"], "primary", "5h"),
        (&["weeklyUsage", "weekly"], "secondary", "每周"),
        (&["monthlyUsage", "monthly"], "monthly", "每月"),
    ];
    for (keys, window_key, window_label) in windows {
        let Some(obj) = keys.iter().find_map(|k| root.get(*k)).filter(|v| v.is_object()) else {
            continue;
        };
        let pct = ["usagePercent", "usedPercent", "percent", "percentage"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(parse_number_value))
            .map(|p| p.clamp(0.0, 100.0))
            .or_else(|| {
                obj.get("remainingFraction")
                    .and_then(parse_number_value)
                    .map(|rem| ((1.0 - rem.clamp(0.0, 1.0)) * 100.0).round())
            });
        let Some(value_pct) = pct else {
            continue;
        };
        let reset_at = parse_reset_timestamp(obj, now_dt);
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:quota_used_percent:{window_key}"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "quota_used_percent".to_string(),
            window_key: (*window_key).to_string(),
            window_label: (*window_label).to_string(),
            value: Some(value_pct),
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at,
            source_kind: "opencode go api".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }
    let balance_val = ["zenBalance", "zen_balance", "balance", "credits"]
        .iter()
        .find_map(|k| root.get(*k).or_else(|| value.get(*k)))
        .and_then(|v| {
            parse_number_value(v).or_else(|| {
                v.get("amount")
                    .or_else(|| v.get("balance"))
                    .and_then(parse_number_value)
            })
        });
    if let Some(bal) = balance_val {
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:balance:zen"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "balance".to_string(),
            window_key: "zen".to_string(),
            window_label: "Zen 余额".to_string(),
            value: Some(bal),
            unit: "US$".to_string(),
            direction: "remaining".to_string(),
            reset_at: None,
            source_kind: "opencode go api".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }
    out
}

pub fn parse_opencode_cli_usage_limits(
    connection_id: &str,
    value: &Value,
) -> (Option<String>, Vec<AgentHubUsageSnapshot>) {
    let workspace_name = value
        .pointer("/data/workspace/name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut snaps = parse_opencode_go_usage_json(connection_id, value);
    for s in &mut snaps {
        s.source_kind = "opencode api".to_string();
    }
    (workspace_name, snaps)
}

pub fn probe_opencode_go_cli_usage(
    binary: &Path,
    connection_id: &str,
) -> Result<(Option<String>, Vec<AgentHubUsageSnapshot>), String> {
    let stdout = run_cli_stdout(binary, &["api", "experimental.usage.limits"], 10).ok_or_else(
        || "本机 opencode CLI 未返回 OpenCode Go 额度，请确认 opencode 后台服务正常且已登录".to_string(),
    )?;
    let value = serde_json::from_str::<Value>(&stdout)
        .map_err(|_| "opencode api experimental.usage.limits 返回格式无法解析".to_string())?;
    let (workspace_name, snaps) = parse_opencode_cli_usage_limits(connection_id, &value);
    if snaps.is_empty() {
        return Err("本机 opencode CLI 当前未检测到 OpenCode Go 订阅额度".into());
    }
    Ok((workspace_name, snaps))
}

fn acp_args(agent_type: &str) -> &'static [&'static str] {
    match agent_type {
        "dsh" => &["--profile", "acp"],
        "opencode" | "antigravity" => &["acp"],
        _ => &["acp"],
    }
}

/// 通用 ACP (Agent Client Protocol) JSON-RPC stdio 引擎，覆盖 OpenCode、DSH、Antigravity。
pub fn run_acp_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let mut cmd = Command::new(&req.binary_path);
    cmd.args(acp_args(&req.agent_type))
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
            result.error_message = Some(format!("无法启动 {} ACP：{e}", req.agent_type));
            return result;
        }
    };
    let pid = child.id();
    cb.on_process_started(pid);
    let mut stdin = match child.stdin.take() {
        Some(s) => s,
        None => {
            result.error_code = Some("stdio_failed".into());
            result.error_message = Some("无法打开 ACP stdin".into());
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

    let send_rpc = |stdin: &mut std::process::ChildStdin, obj: &Value| {
        if let Ok(line) = serde_json::to_string(obj) {
            let _ = writeln!(stdin, "{line}");
            let _ = stdin.flush();
        }
    };

    // 1. initialize
    send_rpc(
        &mut stdin,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {},
                "clientInfo": { "name": "perch", "version": env!("CARGO_PKG_VERSION") }
            }
        }),
    );

    let cwd_str = req.workspace_path.to_string_lossy().to_string();
    let mut active_session_id: Option<String> = None;
    let mut sent_prompt = false;
    let mut tried_resume = false;
    let mut collected = String::new();
    let mut next_id = 2i64;
    let mut session_req_id: Option<i64> = None;
    let mut prompt_req_id: Option<i64> = None;

    loop {
        if req.cancelled.load(Ordering::SeqCst) {
            result.cancelled = true;
            if let Some(ref sid) = active_session_id {
                send_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "method": "session/cancel",
                        "params": { "sessionId": sid }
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

        // 处理服务端发来的权限请求
        if let Some(method) = v.get("method").and_then(Value::as_str) {
            if method == "session/update" {
                let update = v.pointer("/params/update").unwrap_or(&Value::Null);
                let u_type = update
                    .get("sessionUpdate")
                    .or_else(|| update.get("type"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if u_type == "agent_message_chunk" {
                    if let Some(text) = update
                        .pointer("/content/text")
                        .or_else(|| update.get("text"))
                        .and_then(Value::as_str)
                    {
                        collected.push_str(text);
                        cb.on_delta(text);
                    }
                } else if u_type == "tool_call" || u_type == "tool_call_update" {
                    let phase = if u_type == "tool_call" {
                        "started"
                    } else {
                        "completed"
                    };
                    let title = update
                        .get("title")
                        .or_else(|| update.get("name"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool");
                    let dedup = update
                        .get("toolCallId")
                        .and_then(Value::as_str)
                        .map(|id| format!("acp:{phase}:{id}"));
                    cb.on_tool(phase, title, update, dedup.as_deref());
                }
                continue;
            }
            if method == "session/request_permission" {
                if let Some(rpc_id) = v.get("id") {
                    let req_id_str = rpc_id.to_string();
                    let title = v
                        .pointer("/params/toolCall/title")
                        .and_then(Value::as_str)
                        .unwrap_or("Agent 请求权限");
                    let decision = if req.permission_mode == "bypassPermissions" {
                        "allow_once".to_string()
                    } else {
                        cb.on_permission(&req_id_str, title, v.get("params").unwrap_or(&Value::Null))
                    };
                    let outcome = if decision == "allow" || decision == "allow_once" {
                        let first_allow = v
                            .pointer("/params/options")
                            .and_then(Value::as_array)
                            .and_then(|arr| {
                                arr.iter().find(|o| {
                                    o.get("kind")
                                        .and_then(Value::as_str)
                                        .is_some_and(|k| k.contains("allow"))
                                })
                            })
                            .and_then(|o| o.get("optionId"))
                            .cloned()
                            .unwrap_or_else(|| json!("allow_once"));
                        json!({ "outcome": "selected", "optionId": first_allow })
                    } else {
                        json!({ "outcome": "cancelled" })
                    };
                    send_rpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": rpc_id,
                            "result": { "outcome": outcome }
                        }),
                    );
                }
                continue;
            }
        }

        // 处理响应
        let Some(resp_id) = v.get("id").and_then(Value::as_i64) else {
            continue;
        };
        if resp_id == 1 {
            if let Some(err) = v.get("error") {
                result.error_code = Some("acp_init_failed".into());
                result.error_message = Some(err.to_string());
                break;
            }
            let rid = next_id;
            next_id += 1;
            session_req_id = Some(rid);
            if let Some(resume_id) = req.resume_session_id.as_deref().filter(|s| !s.is_empty()) {
                tried_resume = true;
                send_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rid,
                        "method": "session/resume",
                        "params": {
                            "sessionId": resume_id,
                            "cwd": cwd_str,
                            "mcpServers": []
                        }
                    }),
                );
            } else {
                send_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rid,
                        "method": "session/new",
                        "params": { "cwd": cwd_str, "mcpServers": [] }
                    }),
                );
            }
        } else if Some(resp_id) == session_req_id {
            if v.get("error").is_some() && tried_resume {
                // 原生 ACP 不支持 session/resume 时安全回退 session/new
                tried_resume = false;
                let rid = next_id;
                next_id += 1;
                session_req_id = Some(rid);
                send_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rid,
                        "method": "session/new",
                        "params": { "cwd": cwd_str, "mcpServers": [] }
                    }),
                );
                continue;
            }
            if let Some(err) = v.get("error") {
                result.error_code = Some("acp_session_failed".into());
                result.error_message = Some(err.to_string());
                break;
            }
            let sid = v
                .pointer("/result/sessionId")
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| req.resume_session_id.clone());
            if let Some(ref s) = sid {
                result.native_session_id = Some(s.clone());
                cb.on_native_session(s);
                active_session_id = Some(s.clone());
            }
            if let (Some(ref s), Some(model)) = (&active_session_id, req.model_id.as_deref()) {
                if !model.is_empty() {
                    let effective_model = if req.agent_type == "antigravity" {
                        resolve_agy_model_id(model, req.effort.as_deref())
                    } else {
                        model.to_string()
                    };
                    let cid = next_id;
                    next_id += 1;
                    send_rpc(
                        &mut stdin,
                        &json!({
                            "jsonrpc": "2.0",
                            "id": cid,
                            "method": "session/set_config_option",
                            "params": { "sessionId": s, "configId": "model", "value": effective_model }
                        }),
                    );
                }
            }
            if let (Some(ref s), false) = (&active_session_id, sent_prompt) {
                sent_prompt = true;
                let pid_req = next_id;
                next_id += 1;
                prompt_req_id = Some(pid_req);
                send_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": pid_req,
                        "method": "session/prompt",
                        "params": {
                            "sessionId": s,
                            "prompt": [{ "type": "text", "text": req.prompt }]
                        }
                    }),
                );
            }
        } else if Some(resp_id) == prompt_req_id {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("ACP 执行失败");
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
            } else if let Some(usage) = v.pointer("/result/usage") {
                result.usage_json = Some(usage.clone());
            }
            break;
        }
    }

    drop(stdin);
    kill_process_group(pid);
    let _ = child.kill();
    let _ = child.wait();
    let stderr_text = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
    result.final_text = collected;
    if !result.cancelled && result.error_message.is_none() && result.final_text.trim().is_empty() && !stderr_text.trim().is_empty() {
        result.error_code = Some("acp_empty".into());
        result.error_message = Some(stderr_text.trim().to_string());
    }
    result
}
