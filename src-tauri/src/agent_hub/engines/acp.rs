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
        "kimi" => {
            let (local_models, _, _) = read_local_kimi_config(connection_id);
            if !local_models.is_empty() {
                local_models
            } else {
                default_kimi_models(connection_id)
            }
        }
        _ => Vec::new(),
    }
}

pub fn default_kimi_models(connection_id: &str) -> Vec<AgentHubModel> {
    [
        ("kimi-for-coding", "Kimi For Coding", true),
        ("kimi-k2.5", "Kimi K2.5", false),
        ("kimi-k2-thinking", "Kimi K2 Thinking", false),
    ]
    .into_iter()
    .map(|(id, name, is_default)| AgentHubModel {
        id: id.to_string(),
        display_name: name.to_string(),
        description: Some("Kimi Code 官方编码模型".into()),
        connection_id: connection_id.to_string(),
        agent_type: "kimi".to_string(),
        provider_label: "Kimi Code".to_string(),
        effort_levels: vec!["low".into(), "medium".into(), "high".into()],
        supports_fast: false,
        is_default,
        source: "kimi-official-default".to_string(),
    })
    .collect()
}

fn unquote_toml_str(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        trimmed[1..trimmed.len() - 1].to_string()
    } else {
        trimmed.to_string()
    }
}

fn parse_kimi_section_name(line: &str, prefix: &str) -> Option<String> {
    let inner = line.strip_prefix('[')?.strip_suffix(']')?.trim();
    let rest = inner.strip_prefix(prefix)?;
    let name = unquote_toml_str(rest);
    (!name.is_empty()).then_some(name)
}

fn parse_toml_string_array(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) else {
        return Vec::new();
    };
    inner
        .split(',')
        .map(unquote_toml_str)
        .filter(|s| !s.is_empty())
        .collect()
}

/// 轻量解析本机 `~/.kimi-code/config.toml`（兼容 `~/.kimi/config.toml`）：
/// 提取模型列表（含 `support_efforts` / `max_context_size`）、API Key 与站点 Base URL。
pub fn parse_kimi_config_toml(
    connection_id: &str,
    content: &str,
) -> (Vec<AgentHubModel>, Option<String>, Option<String>) {
    enum Section {
        Top,
        Model(String),
        Provider(String),
        Other,
    }

    let mut section = Section::Top;
    let mut default_model: Option<String> = None;
    let mut model_order: Vec<String> = Vec::new();
    let mut model_names: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    let mut model_efforts: std::collections::HashMap<String, Vec<String>> =
        std::collections::HashMap::new();
    let mut model_ctx: std::collections::HashMap<String, u64> = std::collections::HashMap::new();
    let mut providers: std::collections::HashMap<String, (Option<String>, Option<String>)> =
        std::collections::HashMap::new();
    let mut provider_order: Vec<String> = Vec::new();

    for raw_line in content.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if let Some(mkey) = parse_kimi_section_name(trimmed, "models.") {
                if !model_order.contains(&mkey) {
                    model_order.push(mkey.clone());
                }
                section = Section::Model(mkey);
            } else if let Some(pkey) = parse_kimi_section_name(trimmed, "providers.") {
                if !provider_order.contains(&pkey) {
                    provider_order.push(pkey.clone());
                }
                section = Section::Provider(pkey);
            } else {
                section = Section::Other;
            }
            continue;
        }
        let Some((k_raw, v_raw)) = trimmed.split_once('=') else {
            continue;
        };
        let key = k_raw.trim();
        let raw_val = v_raw.trim();
        let val_no_comment = {
            if raw_val.starts_with('[') {
                if let Some(end) = raw_val.find(']') {
                    &raw_val[..end + 1]
                } else {
                    raw_val
                }
            } else if raw_val.starts_with('"') || raw_val.starts_with('\'') {
                let q = raw_val.chars().next().unwrap();
                if let Some(end) = raw_val[1..].find(q) {
                    &raw_val[..end + 2]
                } else {
                    raw_val
                }
            } else {
                raw_val.split('#').next().unwrap_or(raw_val).trim()
            }
        };
        match &section {
            Section::Top => {
                if key == "default_model" {
                    let val = unquote_toml_str(val_no_comment);
                    if !val.is_empty() {
                        default_model = Some(val);
                    }
                }
            }
            Section::Model(mkey) => {
                if key == "display_name" || (key == "model" && !model_names.contains_key(mkey)) {
                    let val = unquote_toml_str(val_no_comment);
                    if !val.is_empty() {
                        model_names.insert(mkey.clone(), val);
                    }
                } else if key == "support_efforts" {
                    let efforts = parse_toml_string_array(val_no_comment);
                    if !efforts.is_empty() {
                        model_efforts.insert(mkey.clone(), efforts);
                    }
                } else if key == "max_context_size" {
                    if let Ok(ctx) = val_no_comment.trim().parse::<u64>() {
                        if ctx > 0 {
                            model_ctx.insert(mkey.clone(), ctx);
                        }
                    }
                }
            }
            Section::Provider(pkey) => {
                let val = unquote_toml_str(val_no_comment);
                if val.is_empty() {
                    continue;
                }
                let entry = providers.entry(pkey.clone()).or_insert((None, None));
                if key == "api_key" && entry.0.is_none() {
                    entry.0 = Some(val);
                } else if key == "base_url" && entry.1.is_none() {
                    entry.1 = Some(val);
                }
            }
            Section::Other => {}
        }
    }

    // 优先匹配 default_model 前缀对应的 provider（如 moonshot-cn/kimi-k3.1-pro -> [providers.moonshot-cn]）。
    let preferred_provider = default_model
        .as_deref()
        .and_then(|dm| dm.split_once('/').map(|(p, _)| p.to_string()));
    let mut final_key: Option<String> = None;
    let mut final_base: Option<String> = None;
    if let Some(ref pref) = preferred_provider {
        if let Some((k, b)) = providers.get(pref) {
            final_key = k.clone();
            final_base = b.clone();
        }
    }
    if final_key.is_none() || final_base.is_none() {
        for pkey in &provider_order {
            let lower = pkey.to_lowercase();
            if lower.contains("kimi") || lower.contains("moonshot") {
                if let Some((k, b)) = providers.get(pkey) {
                    if final_key.is_none() {
                        final_key = k.clone();
                    }
                    if final_base.is_none() {
                        final_base = b.clone();
                    }
                }
            }
        }
    }
    if final_key.is_none() || final_base.is_none() {
        for pkey in &provider_order {
            if let Some((k, b)) = providers.get(pkey) {
                if final_key.is_none() {
                    final_key = k.clone();
                }
                if final_base.is_none() {
                    final_base = b.clone();
                }
            }
        }
    }

    let models = model_order
        .into_iter()
        .enumerate()
        .map(|(idx, id)| {
            let display_name = model_names
                .get(&id)
                .cloned()
                .unwrap_or_else(|| id.clone());
            let is_default = default_model
                .as_deref()
                .map(|dm| dm == id)
                .unwrap_or(idx == 0);
            let effort_levels = model_efforts
                .get(&id)
                .cloned()
                .unwrap_or_else(|| vec!["low".into(), "medium".into(), "high".into()]);
            let description = model_ctx
                .get(&id)
                .map(|&ctx| {
                    if ctx >= 1_000_000 {
                        format!("上下文 {}M", ctx / 1_000_000)
                    } else {
                        format!("上下文 {}k", ctx / 1000)
                    }
                })
                .or_else(|| Some("来自本机 Kimi Code 配置".into()));
            AgentHubModel {
                id,
                display_name,
                description,
                connection_id: connection_id.to_string(),
                agent_type: "kimi".to_string(),
                provider_label: "Kimi Code".to_string(),
                effort_levels,
                supports_fast: false,
                is_default,
                source: "kimi config.toml".to_string(),
            }
        })
        .collect();
    (models, final_key, final_base)
}

pub fn read_local_kimi_config(
    connection_id: &str,
) -> (Vec<AgentHubModel>, Option<String>, Option<String>) {
    let mut candidates = Vec::new();
    if let Some(custom_home) = std::env::var_os("KIMI_CODE_HOME") {
        let p = std::path::PathBuf::from(custom_home).join("config.toml");
        if p.is_file() {
            candidates.push(p);
        }
    }
    if let Some(home) = dirs::home_dir() {
        candidates.push(home.join(".kimi-code").join("config.toml"));
        candidates.push(home.join(".kimi").join("config.toml"));
    }
    for path in candidates {
        if let Ok(text) = std::fs::read_to_string(&path) {
            let parsed = parse_kimi_config_toml(connection_id, &text);
            if !parsed.0.is_empty() || parsed.1.is_some() || parsed.2.is_some() {
                return parsed;
            }
        }
    }
    (Vec::new(), None, None)
}

pub fn parse_moonshot_balance_json(
    connection_id: &str,
    value: &Value,
    currency: &str,
) -> Vec<AgentHubUsageSnapshot> {
    let now = Utc::now().timestamp_millis();
    if let Some(code) = value.get("code").and_then(Value::as_i64) {
        if code != 0 {
            return Vec::new();
        }
    }
    if value.get("status").and_then(Value::as_bool) == Some(false) {
        return Vec::new();
    }
    let Some(bal) = value
        .pointer("/data/available_balance")
        .or_else(|| value.get("available_balance"))
        .and_then(parse_number_value)
    else {
        return Vec::new();
    };
    let cur = currency.trim().to_uppercase();
    let unit = if cur == "USD" { "US$" } else { "¥" };
    let cur_key = if cur == "USD" { "USD" } else { "CNY" };
    vec![AgentHubUsageSnapshot {
        id: format!("{connection_id}:default:balance:{cur_key}"),
        connection_id: connection_id.to_string(),
        account_key: "default".to_string(),
        metric_kind: "balance".to_string(),
        window_key: cur_key.to_string(),
        window_label: format!("余额 ({cur_key})"),
        value: Some(bal),
        unit: unit.to_string(),
        direction: "remaining".to_string(),
        reset_at: None,
        source_kind: "moonshot api".to_string(),
        confidence: "official".to_string(),
        status: "fresh".to_string(),
        observed_at: now,
    }]
}

pub fn parse_kimi_models_json(connection_id: &str, value: &Value) -> Vec<AgentHubModel> {
    let raw_arr = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(Value::as_array)
        .or_else(|| value.as_array());
    let Some(arr) = raw_arr else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for item in arr {
        let Some(id) = item
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        if !seen.insert(id.to_string()) {
            continue;
        }
        let display_name = item
            .get("display_name")
            .or_else(|| item.get("displayName"))
            .or_else(|| item.get("name"))
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(id)
            .to_string();
        let desc = item
            .get("context_length")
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
            id: id.to_string(),
            display_name,
            description: desc.or_else(|| Some("Kimi Code 官方模型".into())),
            connection_id: connection_id.to_string(),
            agent_type: "kimi".to_string(),
            provider_label: "Kimi Code".to_string(),
            effort_levels: vec!["low".into(), "medium".into(), "high".into()],
            supports_fast: false,
            is_default: out.is_empty(),
            source: "kimi models api".to_string(),
        });
    }
    out
}

pub fn parse_kimi_usage_json(
    connection_id: &str,
    value: &Value,
) -> (Option<String>, Vec<AgentHubUsageSnapshot>) {
    let now_dt = Utc::now();
    let now = now_dt.timestamp_millis();
    let account_label = value
        .pointer("/user/membership/level")
        .or_else(|| value.pointer("/user/plan"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|lvl| {
            let email = value
                .pointer("/user/email")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            match email {
                Some(e) => format!("{e} ({lvl})"),
                None => lvl.to_string(),
            }
        });

    let compute_used_pct = |obj: &Value| -> Option<f64> {
        if let Some(p) = ["usedPercent", "used_percent", "percentage"]
            .iter()
            .find_map(|k| obj.get(*k).and_then(parse_number_value))
        {
            return Some(p.clamp(0.0, 100.0).round());
        }
        let limit = obj.get("limit").and_then(parse_number_value)?;
        if limit <= 0.0 {
            return None;
        }
        if let Some(used) = obj.get("used").and_then(parse_number_value) {
            return Some((used / limit * 100.0).clamp(0.0, 100.0).round());
        }
        if let Some(rem) = obj.get("remaining").and_then(parse_number_value) {
            return Some(((limit - rem).max(0.0) / limit * 100.0).clamp(0.0, 100.0).round());
        }
        None
    };

    let mut out = Vec::new();
    if let Some(limits) = value.get("limits").and_then(Value::as_array) {
        for (idx, item) in limits.iter().enumerate() {
            let detail = item.get("detail").unwrap_or(item);
            let Some(pct) = compute_used_pct(detail) else {
                continue;
            };
            let duration = item.pointer("/window/duration").and_then(Value::as_i64);
            let unit = item
                .pointer("/window/timeUnit")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_uppercase();
            let (window_key, window_label) = match (duration, unit.as_str()) {
                (Some(300), "TIME_UNIT_MINUTE") | (Some(5), "TIME_UNIT_HOUR") => {
                    ("primary".to_string(), "5h".to_string())
                }
                (Some(7), "TIME_UNIT_DAY") | (Some(10080), "TIME_UNIT_MINUTE") => {
                    ("secondary".to_string(), "每周".to_string())
                }
                (Some(d), "TIME_UNIT_MINUTE") if d > 0 => {
                    if d % 60 == 0 {
                        (format!("win_{d}m"), format!("{}h", d / 60))
                    } else {
                        (format!("win_{d}m"), format!("{d}m"))
                    }
                }
                (Some(d), "TIME_UNIT_DAY") if d > 0 => {
                    (format!("win_{d}d"), format!("{d}天"))
                }
                _ => (
                    if idx == 0 {
                        "primary".to_string()
                    } else {
                        format!("limit_{idx}")
                    },
                    if idx == 0 {
                        "5h".to_string()
                    } else {
                        format!("窗口{}", idx + 1)
                    },
                ),
            };
            let reset_at = parse_reset_timestamp(detail, now_dt)
                .or_else(|| parse_reset_timestamp(item, now_dt))
                .or_else(|| {
                    detail
                        .get("resetTime")
                        .or_else(|| item.get("resetTime"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                });
            out.push(AgentHubUsageSnapshot {
                id: format!("{connection_id}:default:quota_used_percent:{window_key}"),
                connection_id: connection_id.to_string(),
                account_key: "default".to_string(),
                metric_kind: "quota_used_percent".to_string(),
                window_key,
                window_label,
                value: Some(pct),
                unit: "%".to_string(),
                direction: "used".to_string(),
                reset_at,
                source_kind: "kimi code api".to_string(),
                confidence: "official".to_string(),
                status: "fresh".to_string(),
                observed_at: now,
            });
        }
    }

    if let Some(usage_obj) = value.get("usage").filter(|v| v.is_object()) {
        if let Some(pct) = compute_used_pct(usage_obj) {
            let has_secondary = out.iter().any(|s| s.window_key == "secondary");
            if !has_secondary {
                let reset_at = parse_reset_timestamp(usage_obj, now_dt).or_else(|| {
                    usage_obj
                        .get("resetTime")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                });
                out.push(AgentHubUsageSnapshot {
                    id: format!("{connection_id}:default:quota_used_percent:secondary"),
                    connection_id: connection_id.to_string(),
                    account_key: "default".to_string(),
                    metric_kind: "quota_used_percent".to_string(),
                    window_key: "secondary".to_string(),
                    window_label: "每周".to_string(),
                    value: Some(pct),
                    unit: "%".to_string(),
                    direction: "used".to_string(),
                    reset_at,
                    source_kind: "kimi code api".to_string(),
                    confidence: "official".to_string(),
                    status: "fresh".to_string(),
                    observed_at: now,
                });
            }
        }
    }

    (account_label, out)
}

pub fn default_minimax_models(connection_id: &str, host: &str) -> Vec<AgentHubModel> {
    [
        ("MiniMax-M2.7", "MiniMax M2.7", true),
        ("MiniMax-M2.7-highspeed", "MiniMax M2.7 Highspeed", false),
        ("MiniMax-M2.5", "MiniMax M2.5", false),
        ("MiniMax-M2.5-highspeed", "MiniMax M2.5 Highspeed", false),
        ("MiniMax-M2.1", "MiniMax M2.1", false),
    ]
    .into_iter()
    .map(|(id, name, is_default)| AgentHubModel {
        id: id.to_string(),
        display_name: name.to_string(),
        description: Some(format!("MiniMax Coding Plan（经 {host} 执行）")),
        connection_id: connection_id.to_string(),
        agent_type: "minimax".to_string(),
        provider_label: "MiniMax".to_string(),
        effort_levels: vec!["low".into(), "medium".into(), "high".into()],
        supports_fast: false,
        is_default,
        source: "minimax-coding-default".to_string(),
    })
    .collect()
}

fn format_minimax_reset(obj: &Value, end_key: &str, remains_key: &str, now_dt: chrono::DateTime<Utc>) -> Option<String> {
    if let Some(ms) = obj.get(end_key).and_then(parse_number_value).map(|v| v as i64) {
        let dt = if ms > 10_000_000_000 {
            chrono::DateTime::from_timestamp_millis(ms)
        } else {
            chrono::DateTime::from_timestamp(ms, 0)
        };
        if let Some(dt) = dt {
            return Some(dt.to_rfc3339());
        }
    }
    if let Some(remains_ms) = obj.get(remains_key).and_then(parse_number_value).map(|v| v as i64) {
        if remains_ms > 0 {
            return Some((now_dt + chrono::Duration::milliseconds(remains_ms)).to_rfc3339());
        }
    }
    parse_reset_timestamp(obj, now_dt)
}

/// 解析 MiniMax Coding Plan `/coding_plan/remains` 及 `mmx quota --output json` 响应。
/// 注意：`current_interval_usage_count` / `current_weekly_usage_count` 实际语义为“剩余额度”。
pub fn parse_minimax_quota_json(
    connection_id: &str,
    value: &Value,
) -> Vec<AgentHubUsageSnapshot> {
    let now_dt = Utc::now();
    let now = now_dt.timestamp_millis();
    let entry = if let Some(arr) = value
        .get("model_remains")
        .or_else(|| value.pointer("/data/model_remains"))
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        arr.iter()
            .find(|item| {
                item.get("model_name")
                    .and_then(Value::as_str)
                    .map(|n| {
                        let l = n.to_lowercase();
                        l.contains("minimax-m") || l.contains("general")
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(&arr[0])
    } else {
        value.get("data").filter(|v| v.is_object()).unwrap_or(value)
    };

    let mut out = Vec::new();
    let explicit_5h = ["used_percent", "usedPercent", "percentage"]
        .iter()
        .find_map(|k| entry.get(*k).and_then(parse_number_value))
        .map(|p| p.clamp(0.0, 100.0).round())
        .or_else(|| {
            ["remaining_percent", "remainingPercent"]
                .iter()
                .find_map(|k| entry.get(*k).and_then(parse_number_value))
                .map(|r| (100.0 - r.clamp(0.0, 100.0)).round())
        });

    let primary_pct = explicit_5h.or_else(|| {
        let total = entry
            .get("current_interval_total_count")
            .and_then(parse_number_value)?;
        if total <= 0.0 {
            return None;
        }
        let remaining = entry
            .get("current_interval_usage_count")
            .and_then(parse_number_value)?;
        let used = (total - remaining).max(0.0);
        Some((used / total * 100.0).clamp(0.0, 100.0).round())
    });

    if let Some(pct) = primary_pct {
        let reset_at = format_minimax_reset(entry, "end_time", "remains_time", now_dt);
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:quota_used_percent:primary"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "quota_used_percent".to_string(),
            window_key: "primary".to_string(),
            window_label: "5h".to_string(),
            value: Some(pct),
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at,
            source_kind: "minimax quota api".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }

    let weekly_pct = ["weekly_used_percent", "weeklyUsedPercent"]
        .iter()
        .find_map(|k| entry.get(*k).and_then(parse_number_value))
        .map(|p| p.clamp(0.0, 100.0).round())
        .or_else(|| {
            let total = entry
                .get("current_weekly_total_count")
                .and_then(parse_number_value)?;
            if total <= 0.0 {
                return None;
            }
            let remaining = entry
                .get("current_weekly_usage_count")
                .and_then(parse_number_value)?;
            let used = (total - remaining).max(0.0);
            Some((used / total * 100.0).clamp(0.0, 100.0).round())
        });

    if let Some(pct) = weekly_pct {
        let reset_at = format_minimax_reset(entry, "weekly_end_time", "weekly_remains_time", now_dt);
        out.push(AgentHubUsageSnapshot {
            id: format!("{connection_id}:default:quota_used_percent:secondary"),
            connection_id: connection_id.to_string(),
            account_key: "default".to_string(),
            metric_kind: "quota_used_percent".to_string(),
            window_key: "secondary".to_string(),
            window_label: "每周".to_string(),
            value: Some(pct),
            unit: "%".to_string(),
            direction: "used".to_string(),
            reset_at,
            source_kind: "minimax quota api".to_string(),
            confidence: "official".to_string(),
            status: "fresh".to_string(),
            observed_at: now,
        });
    }

    // 兼容 `mmx quota --output json` 中可能出现的 windows / limits 数组格式。
    if out.is_empty() {
        if let Some(arr) = value
            .get("windows")
            .or_else(|| value.get("limits"))
            .or_else(|| value.pointer("/data/windows"))
            .or_else(|| value.pointer("/data/limits"))
            .and_then(Value::as_array)
        {
            for (idx, item) in arr.iter().enumerate() {
                let pct = ["used_percent", "usedPercent", "percentage", "percent"]
                    .iter()
                    .find_map(|k| item.get(*k).and_then(parse_number_value))
                    .map(|p| p.clamp(0.0, 100.0).round())
                    .or_else(|| {
                        ["remaining_percent", "remainingPercent"]
                            .iter()
                            .find_map(|k| item.get(*k).and_then(parse_number_value))
                            .map(|r| (100.0 - r.clamp(0.0, 100.0)).round())
                    });
                let Some(value_pct) = pct else {
                    continue;
                };
                let label = item
                    .get("label")
                    .or_else(|| item.get("window"))
                    .or_else(|| item.get("name"))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(if idx == 0 { "5h" } else { "每周" });
                let lower = label.to_lowercase();
                let (wkey, wlabel) = if lower.contains("5h") || lower.contains("five") || lower.contains("interval") {
                    ("primary".to_string(), "5h".to_string())
                } else if lower.contains("week") || lower.contains("周") {
                    ("secondary".to_string(), "每周".to_string())
                } else {
                    (format!("win_{idx}"), label.to_string())
                };
                out.push(AgentHubUsageSnapshot {
                    id: format!("{connection_id}:default:quota_used_percent:{wkey}"),
                    connection_id: connection_id.to_string(),
                    account_key: "default".to_string(),
                    metric_kind: "quota_used_percent".to_string(),
                    window_key: wkey,
                    window_label: wlabel,
                    value: Some(value_pct),
                    unit: "%".to_string(),
                    direction: "used".to_string(),
                    reset_at: parse_reset_timestamp(item, now_dt),
                    source_kind: "mmx cli".to_string(),
                    confidence: "official".to_string(),
                    status: "fresh".to_string(),
                    observed_at: now,
                });
            }
        }
    }

    out
}

pub fn probe_minimax_cli_quota(
    binary: &Path,
    connection_id: &str,
) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let attempts: &[&[&str]] = &[&["quota", "--output", "json"], &["quota", "--json"]];
    for args in attempts {
        if let Some(stdout) = run_cli_stdout(binary, args, 10) {
            if let Ok(value) = serde_json::from_str::<Value>(&stdout) {
                let mut snaps = parse_minimax_quota_json(connection_id, &value);
                if !snaps.is_empty() {
                    for s in &mut snaps {
                        s.source_kind = "mmx cli".to_string();
                    }
                    return Ok(snaps);
                }
            }
        }
    }
    Err("本机 mmx CLI 未返回可解析的 MiniMax 额度，请确认已执行 mmx auth login 或在设置中填写 API Key".into())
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

pub fn acp_command_args(
    agent_type: &str,
    stage: &str,
    permission_mode: &str,
    additional_dirs: &[std::path::PathBuf],
) -> Vec<String> {
    if agent_type == "dsh" {
        return vec!["--profile".to_string(), "acp".to_string()];
    }
    let mut args = vec!["acp".to_string()];
    if agent_type == "antigravity" {
        for dir in additional_dirs {
            let s = dir.to_string_lossy().to_string();
            if !s.is_empty() {
                args.push("--add-dir".to_string());
                args.push(s);
            }
        }
        if stage != "planning" && permission_mode == "bypassPermissions" {
            args.push("--dangerously-skip-permissions".to_string());
        }
    }
    args
}

pub fn format_acp_permission_request(params: &Value) -> (String, Value) {
    let tool_call = params.get("toolCall").unwrap_or(&Value::Null);
    let raw_input = tool_call.get("rawInput").unwrap_or(&Value::Null);
    let kind = tool_call
        .get("kind")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let command = raw_input
        .get("command")
        .or_else(|| raw_input.get("cmd"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let file_path = raw_input
        .get("file_path")
        .or_else(|| raw_input.get("path"))
        .or_else(|| raw_input.get("url"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let reason = params
        .get("reason")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let title = tool_call
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| command.map(|c| format!("执行命令：{}", truncate_chars(c, 72))))
        .or_else(|| file_path.map(|p| format!("访问路径：{}", truncate_chars(p, 72))))
        .unwrap_or_else(|| "Agent 请求权限".to_string());

    let mut detail = serde_json::Map::new();
    if let Some(k) = kind {
        detail.insert("kind".into(), json!(k));
    }
    if let Some(c) = command {
        detail.insert("command".into(), json!(c));
    }
    if let Some(fp) = file_path {
        detail.insert("file_path".into(), json!(fp));
    }
    if let Some(r) = reason {
        detail.insert("reason".into(), json!(r));
    }
    (title, Value::Object(detail))
}

fn merge_usage_json(target: &mut Option<Value>, incoming: &Value) {
    let Some(in_obj) = incoming.as_object() else {
        return;
    };
    if in_obj.is_empty() {
        return;
    }
    match target {
        Some(Value::Object(map)) => {
            for (k, v) in in_obj {
                if !v.is_null() {
                    map.insert(k.clone(), v.clone());
                }
            }
        }
        _ => {
            *target = Some(Value::Object(in_obj.clone()));
        }
    }
}

/// 通用 ACP (Agent Client Protocol) JSON-RPC stdio 引擎，覆盖 OpenCode、DSH、Antigravity。
pub fn run_acp_turn(req: &EngineTurnRequest, cb: &dyn EngineCallbacks) -> EngineTurnResult {
    let mut result = EngineTurnResult::default();
    let args = acp_command_args(
        &req.agent_type,
        &req.stage,
        &req.permission_mode,
        &req.additional_dirs,
    );
    let mut cmd = Command::new(&req.binary_path);
    cmd.args(&args)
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
    cb.on_activity("正在连接 Agent…");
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
    let mut collected_thinking = String::new();
    let mut saw_tool_since_last_text = false;
    let mut tool_titles: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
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
                        if saw_tool_since_last_text
                            && !text.is_empty()
                            && !collected.is_empty()
                            && !collected.ends_with('\n')
                        {
                            collected.push_str("\n\n");
                            cb.on_delta("\n\n");
                        }
                        if !text.is_empty() {
                            saw_tool_since_last_text = false;
                        }
                        collected.push_str(text);
                        cb.on_delta(text);
                        cb.on_activity("正在输出回复…");
                    }
                } else if u_type == "agent_thought_chunk" {
                    if let Some(text) = update
                        .pointer("/content/text")
                        .or_else(|| update.get("text"))
                        .and_then(Value::as_str)
                    {
                        if !text.is_empty() {
                            collected_thinking.push_str(text);
                            cb.on_thinking(text);
                            if let Some(headline) = extract_reasoning_headline(&collected_thinking)
                            {
                                cb.on_activity(&headline);
                            } else {
                                cb.on_activity("正在思考…");
                            }
                        }
                    }
                } else if u_type == "tool_call" {
                    let tool_id = update
                        .get("toolCallId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let raw_title = update
                        .get("title")
                        .or_else(|| update.get("name"))
                        .or_else(|| update.get("kind"))
                        .and_then(Value::as_str)
                        .unwrap_or("tool");
                    let label = format_tool_label(raw_title, update);
                    if !tool_id.is_empty() {
                        tool_titles.insert(tool_id.clone(), label.clone());
                    }
                    let dedup = (!tool_id.is_empty()).then(|| format!("acp:start:{tool_id}"));
                    saw_tool_since_last_text = true;
                    cb.on_tool("started", &label, update, dedup.as_deref());
                    cb.on_activity(&label);
                } else if u_type == "tool_call_update" {
                    let tool_id = update
                        .get("toolCallId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let status_str = update
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase();
                    let phase = match status_str.as_str() {
                        "completed" | "done" | "succeeded" => "completed",
                        "failed" | "error" | "cancelled" | "canceled" => "failed",
                        _ => "updated",
                    };
                    let fallback_title = (!tool_id.is_empty())
                        .then(|| tool_titles.get(&tool_id).cloned())
                        .flatten()
                        .unwrap_or_else(|| "tool".to_string());
                    let raw_title = update
                        .get("title")
                        .or_else(|| update.get("name"))
                        .and_then(Value::as_str)
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or(&fallback_title);
                    let label = format_tool_label(raw_title, update);
                    if !tool_id.is_empty() {
                        tool_titles.insert(tool_id.clone(), label.clone());
                    }
                    let dedup = (phase != "updated" && !tool_id.is_empty())
                        .then(|| format!("acp:{phase}:{tool_id}"));
                    cb.on_tool(phase, &label, update, dedup.as_deref());
                    if phase == "completed" || phase == "failed" {
                        cb.on_activity("正在继续思考…");
                    } else {
                        cb.on_activity(&label);
                    }
                } else if u_type == "plan" {
                    if let Some(entries) = update.get("entries").and_then(Value::as_array) {
                        let total = entries.len();
                        let done = entries
                            .iter()
                            .filter(|e| {
                                e.get("status")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| s.eq_ignore_ascii_case("completed"))
                            })
                            .count();
                        let active_content = entries
                            .iter()
                            .find(|e| {
                                e.get("status")
                                    .and_then(Value::as_str)
                                    .is_some_and(|s| s.eq_ignore_ascii_case("in_progress"))
                            })
                            .and_then(|e| e.get("content").and_then(Value::as_str));
                        let summary = if let Some(content) = active_content {
                            format!("执行计划 ({done}/{total}): {}", truncate_chars(content, 72))
                        } else if total > 0 {
                            format!("更新执行计划 ({done}/{total})")
                        } else {
                            "更新执行计划".to_string()
                        };
                        cb.on_activity(&summary);
                    }
                } else if u_type.to_lowercase().contains("compact")
                    || (u_type == "status"
                        && update
                            .get("status")
                            .or_else(|| update.get("message"))
                            .and_then(Value::as_str)
                            .is_some_and(|s| {
                                let l = s.to_lowercase();
                                l.contains("compact")
                                    || l.contains("compress")
                                    || l.contains("summariz")
                            }))
                {
                    let status_val = update
                        .get("status")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_lowercase();
                    let done = u_type.to_lowercase().contains("compacted")
                        || u_type.to_lowercase().contains("completed")
                        || matches!(status_val.as_str(), "completed" | "done" | "succeeded");
                    let phase = if done { "completed" } else { "started" };
                    let mut detail = json!({ "source": "native", "trigger": "auto" });
                    if let Some(pt) = update
                        .get("pre_tokens")
                        .or_else(|| update.get("preTokens"))
                        .and_then(Value::as_u64)
                    {
                        if let Some(obj) = detail.as_object_mut() {
                            obj.insert("preTokens".into(), json!(pt));
                        }
                    }
                    cb.on_compaction(phase, &detail);
                    cb.on_activity(if done {
                        "上下文压缩完成，继续处理…"
                    } else {
                        "正在压缩上下文…"
                    });
                } else if u_type == "usage_update" {
                    let usage_val = update.get("usage").unwrap_or(update);
                    merge_usage_json(&mut result.usage_json, usage_val);
                } else {
                    if let Some(usage_val) = update
                        .get("usage")
                        .or_else(|| update.get("usageMetadata"))
                        .or_else(|| update.get("tokenUsage"))
                    {
                        merge_usage_json(&mut result.usage_json, usage_val);
                    }
                }
                continue;
            }
            if method == "session/request_permission" {
                if let Some(rpc_id) = v.get("id") {
                    let req_id_str = rpc_id.to_string();
                    let params = v.get("params").unwrap_or(&Value::Null);
                    let decision = if req.permission_mode == "bypassPermissions" {
                        "allow_session".to_string()
                    } else {
                        let (title, detail) = format_acp_permission_request(params);
                        cb.on_permission(&req_id_str, &title, &detail)
                    };
                    let outcome = if decision == "allow"
                        || decision == "allow_once"
                        || decision == "allow_session"
                    {
                        let prefer_always = decision == "allow_session";
                        let first_allow = v
                            .pointer("/params/options")
                            .and_then(Value::as_array)
                            .and_then(|arr| {
                                if prefer_always {
                                    arr.iter().find(|o| {
                                        o.get("kind")
                                            .and_then(Value::as_str)
                                            .is_some_and(|k| k.contains("allow_always"))
                                    })
                                } else {
                                    None
                                }
                                .or_else(|| {
                                    arr.iter().find(|o| {
                                        o.get("kind")
                                            .and_then(Value::as_str)
                                            .is_some_and(|k| k.contains("allow"))
                                    })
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
            if let Some(rpc_id) = v.get("id") {
                send_rpc(
                    &mut stdin,
                    &json!({
                        "jsonrpc": "2.0",
                        "id": rpc_id,
                        "error": {
                            "code": -32601,
                            "message": format!("Unsupported ACP request: {method}")
                        }
                    }),
                );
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
            if let Some(ref s) = active_session_id {
                if let Some(modes) = v
                    .pointer("/result/modes/availableModes")
                    .and_then(Value::as_array)
                {
                    let target_mode = if req.stage == "planning" || req.permission_mode == "plan" {
                        modes.iter().find_map(|m| {
                            let id = m.get("id").and_then(Value::as_str)?;
                            let l = id.to_lowercase();
                            (l == "plan" || l.contains("plan")).then_some(id)
                        })
                    } else if req.permission_mode == "bypassPermissions" {
                        modes.iter().find_map(|m| {
                            let id = m.get("id").and_then(Value::as_str)?;
                            let l = id.to_lowercase();
                            (l.contains("bypass")
                                || l.contains("full")
                                || l.contains("yolo")
                                || l.contains("danger"))
                            .then_some(id)
                        })
                    } else if req.permission_mode == "acceptEdits" {
                        modes.iter().find_map(|m| {
                            let id = m.get("id").and_then(Value::as_str)?;
                            let l = id.to_lowercase();
                            ((l.contains("auto") || l.contains("accept"))
                                && !l.contains("read")
                                && !l.contains("plan"))
                            .then_some(id)
                        })
                    } else {
                        None
                    };
                    if let Some(mode_id) = target_mode {
                        let mid = next_id;
                        next_id += 1;
                        send_rpc(
                            &mut stdin,
                            &json!({
                                "jsonrpc": "2.0",
                                "id": mid,
                                "method": "session/set_mode",
                                "params": { "sessionId": s, "modeId": mode_id }
                            }),
                        );
                    }
                }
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
                cb.on_activity("正在思考…");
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
            } else {
                for ptr in [
                    "/result/usage",
                    "/result/_meta/usage",
                    "/result/tokenUsage",
                    "/result/usageMetadata",
                ] {
                    if let Some(usage) = v.pointer(ptr) {
                        merge_usage_json(&mut result.usage_json, usage);
                    }
                }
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
    result.thinking_text = collected_thinking;
    if !result.cancelled && result.error_message.is_none() && result.final_text.trim().is_empty() && !stderr_text.trim().is_empty() {
        result.error_code = Some("acp_empty".into());
        result.error_message = Some(stderr_text.trim().to_string());
    }
    result
}
