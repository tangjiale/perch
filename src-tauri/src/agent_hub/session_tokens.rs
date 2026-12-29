use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use chrono::Utc;
use serde_json::Value;

use super::context::estimate_text_tokens;
use super::path_probe::build_child_path;
use super::types::{
    AgentHubAgentTokenBreakdown, AgentHubConnection, AgentHubConversationTokenStats,
    AgentHubMessage, AgentHubNativeBinding, AgentHubRun,
};

#[derive(Debug, Clone, Default)]
pub struct NativeSessionUsage {
    pub total_tokens: u64,
    pub input_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub output_tokens: u64,
    pub thought_tokens: u64,
    pub latest_context_tokens: u64,
    pub cost_usd: Option<f64>,
}

fn read_u64_key(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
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

fn read_f64_key(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|k| {
        let v = obj.get(*k)?;
        v.as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)
            .or_else(|| {
                v.as_str()
                    .and_then(|s| s.trim().parse::<f64>().ok())
                    .filter(|n| n.is_finite() && *n >= 0.0)
            })
    })
}

fn is_safe_session_id(sid: &str) -> bool {
    let trimmed = sid.trim();
    !trimmed.is_empty()
        && !trimmed.contains('/')
        && !trimmed.contains('\\')
        && !trimmed.contains("..")
}

pub fn parse_usage_object(usage: &Value, agent_type: &str) -> Option<NativeSessionUsage> {
    let obj = usage.as_object()?;
    let raw_input = read_u64_key(
        obj,
        &[
            "inputTokens",
            "input_tokens",
            "promptTokens",
            "prompt_tokens",
            "promptTokenCount",
            "prompt_token_count",
        ],
    );
    let cache_read = read_u64_key(
        obj,
        &[
            "cache_read_input_tokens",
            "cacheReadInputTokens",
            "cachedInputTokens",
            "cached_input_tokens",
            "cachedReadTokens",
            "cached_read_tokens",
            "cachedContentTokenCount",
            "cached_content_token_count",
            "prompt_cache_hit_tokens",
        ],
    );
    let cache_write = read_u64_key(
        obj,
        &[
            "cache_creation_input_tokens",
            "cacheCreationInputTokens",
            "cachedWriteTokens",
            "cached_write_tokens",
            "cacheCreationTokens",
        ],
    );
    let output = read_u64_key(
        obj,
        &[
            "outputTokens",
            "output_tokens",
            "completionTokens",
            "completion_tokens",
            "candidatesTokenCount",
            "candidates_token_count",
        ],
    )
    .unwrap_or(0);
    let thought = read_u64_key(
        obj,
        &[
            "thoughtTokens",
            "thought_tokens",
            "thoughtsTokenCount",
            "reasoningTokens",
            "reasoning_tokens",
            "reasoning_output_tokens",
        ],
    )
    .unwrap_or(0);
    let explicit_total = read_u64_key(
        obj,
        &[
            "totalTokens",
            "total_tokens",
            "totalTokenCount",
            "total_token_count",
            "used",
        ],
    )
    .filter(|&n| n > 0);
    let cost_usd = read_f64_key(obj, &["totalCostUsd", "total_cost_usd", "costUsd", "cost_usd", "cost"])
        .filter(|&n| n > 0.0);

    let has_anthropic_keys = obj.contains_key("cache_read_input_tokens")
        || obj.contains_key("cacheReadInputTokens")
        || obj.contains_key("cache_creation_input_tokens")
        || obj.contains_key("cacheCreationInputTokens")
        || agent_type.eq_ignore_ascii_case("claude");

    let input_tokens = match raw_input {
        Some(inp) if has_anthropic_keys || cache_read.is_some_and(|c| inp < c) => inp
            .saturating_add(cache_read.unwrap_or(0))
            .saturating_add(cache_write.unwrap_or(0)),
        Some(inp) => inp,
        None if cache_read.is_some() || cache_write.is_some() => {
            cache_read.unwrap_or(0).saturating_add(cache_write.unwrap_or(0))
        }
        None => {
            let total = explicit_total?;
            if obj.get("used").is_some() {
                total
            } else {
                total.saturating_sub(output).saturating_sub(thought)
            }
        }
    };

    let total_tokens = explicit_total.unwrap_or_else(|| {
        input_tokens.saturating_add(output).saturating_add(thought)
    });

    if total_tokens == 0 && input_tokens == 0 {
        return None;
    }

    Some(NativeSessionUsage {
        total_tokens,
        input_tokens,
        cached_input_tokens: cache_read,
        cache_write_tokens: cache_write,
        output_tokens: output,
        thought_tokens: thought,
        latest_context_tokens: total_tokens,
        cost_usd,
    })
}

/// 解析 Codex `~/.codex/sessions/.../*.jsonl`，取最后一条 `token_count` 的累计与最近上下文。
pub fn parse_codex_session_jsonl(content: &str) -> Option<NativeSessionUsage> {
    let mut best_total: Option<NativeSessionUsage> = None;
    let mut last_ctx: u64 = 0;

    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("token_count") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let payload = v.get("payload").unwrap_or(&v);
        if payload.get("type").and_then(Value::as_str) != Some("token_count") {
            continue;
        }
        let Some(info) = payload.get("info") else {
            continue;
        };
        if let Some(last_usage) = info.get("last_token_usage") {
            if let Some(parsed) = parse_usage_object(last_usage, "codex") {
                last_ctx = parsed.total_tokens;
            }
        }
        if let Some(total_usage) = info.get("total_token_usage") {
            if let Some(parsed) = parse_usage_object(total_usage, "codex") {
                best_total = Some(parsed);
            }
        }
    }

    let mut out = best_total?;
    if last_ctx > 0 {
        out.latest_context_tokens = last_ctx;
    }
    Some(out)
}

/// 解析 Claude Code `~/.claude/projects/.../<sessionId>.jsonl`，按 `message.id` 去重流式分片。
pub fn parse_claude_session_jsonl(content: &str) -> Option<NativeSessionUsage> {
    let mut by_msg_id: HashMap<String, NativeSessionUsage> = HashMap::new();
    let mut anon_items: Vec<NativeSessionUsage> = Vec::new();
    let mut order: Vec<String> = Vec::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if !trimmed.contains("\"usage\"") {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(msg) = v.get("message") else {
            continue;
        };
        let Some(usage) = msg.get("usage") else {
            continue;
        };
        let Some(parsed) = parse_usage_object(usage, "claude") else {
            continue;
        };
        if let Some(mid) = msg
            .get("id")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            match by_msg_id.get_mut(mid) {
                Some(existing) => {
                    if parsed.total_tokens >= existing.total_tokens {
                        *existing = parsed;
                    }
                }
                None => {
                    order.push(mid.to_string());
                    by_msg_id.insert(mid.to_string(), parsed);
                }
            }
        } else {
            anon_items.push(parsed);
        }
    }

    if by_msg_id.is_empty() && anon_items.is_empty() {
        return None;
    }

    let mut acc = NativeSessionUsage::default();
    let mut has_cache_read = false;
    let mut has_cache_write = false;
    let mut cache_read_sum = 0u64;
    let mut cache_write_sum = 0u64;

    let mut add_item = |item: &NativeSessionUsage| {
        acc.total_tokens = acc.total_tokens.saturating_add(item.total_tokens);
        acc.input_tokens = acc.input_tokens.saturating_add(item.input_tokens);
        acc.output_tokens = acc.output_tokens.saturating_add(item.output_tokens);
        acc.thought_tokens = acc.thought_tokens.saturating_add(item.thought_tokens);
        if let Some(cr) = item.cached_input_tokens {
            has_cache_read = true;
            cache_read_sum = cache_read_sum.saturating_add(cr);
        }
        if let Some(cw) = item.cache_write_tokens {
            has_cache_write = true;
            cache_write_sum = cache_write_sum.saturating_add(cw);
        }
        acc.latest_context_tokens = item.input_tokens.saturating_add(item.output_tokens);
    };

    for mid in &order {
        if let Some(item) = by_msg_id.get(mid) {
            add_item(item);
        }
    }
    for item in &anon_items {
        add_item(item);
    }

    acc.cached_input_tokens = has_cache_read.then_some(cache_read_sum);
    acc.cache_write_tokens = has_cache_write.then_some(cache_write_sum);
    (acc.total_tokens > 0).then_some(acc)
}

/// 解析 `opencode session export <id>` JSON 输出。
pub fn parse_opencode_session_export_json(value: &Value) -> Option<NativeSessionUsage> {
    let msgs = value
        .get("messages")
        .or_else(|| value.pointer("/data/messages"))
        .and_then(Value::as_array)?;

    let mut acc = NativeSessionUsage::default();
    let mut has_cache_read = false;
    let mut has_cache_write = false;
    let mut cache_read_sum = 0u64;
    let mut cache_write_sum = 0u64;
    let mut cost_sum = 0.0_f64;
    let mut has_cost = false;

    for m in msgs {
        let info = m.get("info").unwrap_or(m);
        if let Some(cost) = info
            .as_object()
            .and_then(|o| read_f64_key(o, &["cost", "totalCostUsd"]))
            .filter(|&c| c > 0.0)
        {
            has_cost = true;
            cost_sum += cost;
        }
        let Some(tokens) = info.get("tokens").and_then(Value::as_object) else {
            continue;
        };
        let input = read_u64_key(tokens, &["input"]).unwrap_or(0);
        let output = read_u64_key(tokens, &["output"]).unwrap_or(0);
        let reasoning = read_u64_key(tokens, &["reasoning"]).unwrap_or(0);
        let cache_obj = tokens.get("cache").and_then(Value::as_object);
        let cr = cache_obj.and_then(|c| read_u64_key(c, &["read"]));
        let cw = cache_obj.and_then(|c| read_u64_key(c, &["write"]));

        if let Some(v) = cr {
            has_cache_read = true;
            cache_read_sum = cache_read_sum.saturating_add(v);
        }
        if let Some(v) = cw {
            has_cache_write = true;
            cache_write_sum = cache_write_sum.saturating_add(v);
        }

        let msg_input = input
            .saturating_add(cr.unwrap_or(0))
            .saturating_add(cw.unwrap_or(0));
        let msg_total = msg_input.saturating_add(output).saturating_add(reasoning);
        if msg_total > 0 {
            acc.input_tokens = acc.input_tokens.saturating_add(msg_input);
            acc.output_tokens = acc.output_tokens.saturating_add(output);
            acc.thought_tokens = acc.thought_tokens.saturating_add(reasoning);
            acc.total_tokens = acc.total_tokens.saturating_add(msg_total);
            acc.latest_context_tokens = msg_total;
        }
    }

    if acc.total_tokens == 0 {
        return None;
    }
    acc.cached_input_tokens = has_cache_read.then_some(cache_read_sum);
    acc.cache_write_tokens = has_cache_write.then_some(cache_write_sum);
    acc.cost_usd = has_cost.then_some(cost_sum);
    Some(acc)
}

/// 解析 `grok usage --json <sessionId>` 输出。
pub fn parse_grok_session_usage_json(value: &Value) -> Option<NativeSessionUsage> {
    if let Some(totals) = value
        .get("totals")
        .or_else(|| value.get("total"))
        .or_else(|| value.get("usage"))
    {
        if let Some(mut parsed) = parse_usage_object(totals, "grok") {
            if parsed.cost_usd.is_none() {
                parsed.cost_usd = value
                    .as_object()
                    .and_then(|o| read_f64_key(o, &["totalCostUsd", "total_cost_usd", "costUsd", "cost"]))
                    .filter(|&c| c > 0.0);
            }
            return Some(parsed);
        }
    }
    if let Some(parsed) = parse_usage_object(value, "grok") {
        return Some(parsed);
    }
    let turns = value.get("turns").and_then(Value::as_array)?;
    let mut acc = NativeSessionUsage::default();
    let mut has_cache = false;
    let mut cache_sum = 0u64;
    let mut cost_sum = 0.0_f64;
    let mut has_cost = false;
    for t in turns {
        let u = t.get("usage").unwrap_or(t);
        if let Some(parsed) = parse_usage_object(u, "grok") {
            acc.total_tokens = acc.total_tokens.saturating_add(parsed.total_tokens);
            acc.input_tokens = acc.input_tokens.saturating_add(parsed.input_tokens);
            acc.output_tokens = acc.output_tokens.saturating_add(parsed.output_tokens);
            acc.thought_tokens = acc.thought_tokens.saturating_add(parsed.thought_tokens);
            if let Some(cr) = parsed.cached_input_tokens {
                has_cache = true;
                cache_sum = cache_sum.saturating_add(cr);
            }
            if let Some(c) = parsed.cost_usd {
                has_cost = true;
                cost_sum += c;
            }
            acc.latest_context_tokens = parsed.total_tokens;
        }
    }
    if acc.total_tokens == 0 {
        return None;
    }
    acc.cached_input_tokens = has_cache.then_some(cache_sum);
    acc.cost_usd = has_cost.then_some(cost_sum);
    Some(acc)
}

fn find_file_bounded(
    dir: &Path,
    max_depth: usize,
    predicate: &dyn Fn(&str) -> bool,
) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                if predicate(name) {
                    return Some(path);
                }
            }
        } else if max_depth > 0 && path.is_dir() {
            if let Some(found) = find_file_bounded(&path, max_depth - 1, predicate) {
                return Some(found);
            }
        }
    }
    None
}

fn read_text_file_lines(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    // 防止异常超大日志文件拖慢主界面
    if meta.len() > 64 * 1024 * 1024 {
        return None;
    }
    let reader = BufReader::new(file);
    let mut out = String::new();
    for line in reader.lines().map_while(Result::ok) {
        if line.contains("token_count") || line.contains("\"usage\"") {
            out.push_str(&line);
            out.push('\n');
        }
    }
    (!out.is_empty()).then_some(out)
}

fn read_codex_session_usage(session_id: &str) -> Option<NativeSessionUsage> {
    if !is_safe_session_id(session_id) {
        return None;
    }
    let base = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".codex"))
        })?;
    let sessions_dir = base.join("sessions");
    if !sessions_dir.is_dir() {
        return None;
    }
    let suffix = format!("{session_id}.jsonl");
    let found = find_file_bounded(&sessions_dir, 4, &|name| name.ends_with(&suffix))?;
    let filtered = read_text_file_lines(&found)?;
    parse_codex_session_jsonl(&filtered)
}

fn read_claude_session_usage(session_id: &str) -> Option<NativeSessionUsage> {
    if !is_safe_session_id(session_id) {
        return None;
    }
    let base = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(|h| PathBuf::from(h).join(".claude"))
        })?;
    let projects_dir = base.join("projects");
    if !projects_dir.is_dir() {
        return None;
    }
    let target = format!("{session_id}.jsonl");
    let found = find_file_bounded(&projects_dir, 2, &|name| name == target)?;
    let filtered = read_text_file_lines(&found)?;
    parse_claude_session_jsonl(&filtered)
}

fn run_cli_json_timeout(binary: &Path, args: &[&str], timeout_secs: u64) -> Option<Value> {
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
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                return None;
            }
            let out = child.wait_with_output().ok()?;
            return serde_json::from_slice::<Value>(&out.stdout).ok();
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// 解析 Pi 会话 JSONL（提取 assistant 消息里的 usage 或 session stats）。
pub fn parse_pi_session_jsonl(content: &str) -> Option<NativeSessionUsage> {
    let mut acc = NativeSessionUsage::default();
    let mut has_cache_read = false;
    let mut has_cache_write = false;
    let mut has_cost = false;
    let mut cache_read_sum = 0u64;
    let mut cache_write_sum = 0u64;
    let mut cost_sum = 0.0f64;

    for raw in content.lines() {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        let msg = v.get("message").unwrap_or(&v);
        if msg.get("role").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(usage) = msg.get("usage") else {
            continue;
        };
        let Some(norm) = super::engines::pi::normalize_pi_usage(usage) else {
            continue;
        };
        let Some(parsed) = parse_usage_object(&norm, "pi") else {
            continue;
        };
        acc.total_tokens = acc.total_tokens.saturating_add(parsed.total_tokens);
        acc.input_tokens = acc.input_tokens.saturating_add(parsed.input_tokens);
        acc.output_tokens = acc.output_tokens.saturating_add(parsed.output_tokens);
        acc.thought_tokens = acc.thought_tokens.saturating_add(parsed.thought_tokens);
        if let Some(cr) = parsed.cached_input_tokens {
            has_cache_read = true;
            cache_read_sum = cache_read_sum.saturating_add(cr);
        }
        if let Some(cw) = parsed.cache_write_tokens {
            has_cache_write = true;
            cache_write_sum = cache_write_sum.saturating_add(cw);
        }
        if let Some(c) = parsed.cost_usd {
            has_cost = true;
            cost_sum += c;
        }
        acc.latest_context_tokens = parsed.input_tokens.saturating_add(parsed.output_tokens);
    }

    if acc.total_tokens == 0 {
        return None;
    }
    acc.cached_input_tokens = has_cache_read.then_some(cache_read_sum);
    acc.cache_write_tokens = has_cache_write.then_some(cache_write_sum);
    acc.cost_usd = has_cost.then_some(cost_sum);
    Some(acc)
}

fn read_pi_session_usage(session_id: &str) -> Option<NativeSessionUsage> {
    let trimmed = session_id.trim();
    if trimmed.is_empty() || !trimmed.ends_with(".jsonl") {
        return None;
    }
    let path = Path::new(trimmed);
    let canon = std::fs::canonicalize(path).ok()?;
    if !canon.is_file() {
        return None;
    }
    if let Some(home) = dirs::home_dir() {
        let pi_root = std::fs::canonicalize(home.join(".pi")).ok();
        let allowed = pi_root.as_ref().is_some_and(|r| canon.starts_with(r));
        if !allowed {
            return None;
        }
    }
    let content = std::fs::read_to_string(&canon).ok()?;
    parse_pi_session_jsonl(&content)
}

pub fn fetch_native_session_usage(
    agent_type: &str,
    session_id: &str,
    binary: Option<&Path>,
) -> Option<NativeSessionUsage> {
    if agent_type == "pi" {
        return read_pi_session_usage(session_id);
    }
    if !is_safe_session_id(session_id) {
        return None;
    }
    match agent_type {
        "codex" => read_codex_session_usage(session_id),
        "claude" | "glm_coding_plan" | "minimax" => read_claude_session_usage(session_id),
        "grok" => {
            let bin = binary?;
            let val = run_cli_json_timeout(bin, &["usage", "--json", session_id], 4)?;
            parse_grok_session_usage_json(&val)
        }
        "opencode" => {
            let bin = binary?;
            let val = run_cli_json_timeout(bin, &["session", "export", session_id], 4)?;
            parse_opencode_session_export_json(&val)
        }
        _ => None,
    }
}

#[derive(Default)]
struct AgentAcc {
    connection_id: String,
    agent_type: String,
    display_name: String,
    total_tokens: u64,
    input_tokens: u64,
    cached_sum: u64,
    has_cached: bool,
    cache_write_sum: u64,
    has_cache_write: bool,
    output_tokens: u64,
    thought_tokens: u64,
    latest_context_tokens: u64,
    latest_context_ts: i64,
    handoff_tokens: u64,
    cost_sum: f64,
    has_cost: bool,
    session_ids: HashSet<String>,
    run_count: usize,
    has_native: bool,
    has_run_usage: bool,
}

pub fn compute_conversation_token_stats(
    conversation_id: &str,
    bindings: &[AgentHubNativeBinding],
    runs: &[AgentHubRun],
    messages: &[AgentHubMessage],
    connections: &[AgentHubConnection],
    native_resolver: impl Fn(&AgentHubNativeBinding, Option<&Path>) -> Option<NativeSessionUsage>,
) -> AgentHubConversationTokenStats {
    let conn_map: HashMap<&str, &AgentHubConnection> = connections
        .iter()
        .map(|c| (c.id.as_str(), c))
        .collect();

    let mut acc_by_agent: HashMap<(String, String), AgentAcc> = HashMap::new();
    let mut covered_binding_ids: HashSet<String> = HashSet::new();
    let mut seen_native_sessions: HashSet<(String, String)> = HashSet::new();

    let display_for = |conn_id: &str, agent_type: &str| -> String {
        if let Some(c) = conn_map.get(conn_id) {
            return c.display_name.clone();
        }
        match agent_type {
            "codex" => "Codex",
            "claude" => "Claude Code",
            "antigravity" => "Antigravity",
            "grok" => "Grok",
            "opencode" => "OpenCode",
            "dsh" => "DSH Harness",
            "kimi" => "Kimi Code",
            "pi" => "Pi",
            "glm_coding_plan" => "GLM Coding Plan",
            "minimax" => "MiniMax",
            _ => agent_type,
        }
        .to_string()
    };

    // 1. 优先拉取每个绑定原生会话的真实累计消耗（避免同会话被多条 run 重复累加）
    for binding in bindings {
        let conn = conn_map.get(binding.connection_id.as_str());
        let agent_type = conn
            .map(|c| c.agent_type.as_str())
            .unwrap_or(binding.connection_id.as_str());
        let binary_path = conn
            .and_then(|c| c.resolved_path.as_deref())
            .map(Path::new);
        let dedup_key = (binding.connection_id.clone(), binding.native_session_id.clone());
        if !seen_native_sessions.insert(dedup_key) {
            covered_binding_ids.insert(binding.id.clone());
            continue;
        }
        if let Some(native) = native_resolver(binding, binary_path) {
            covered_binding_ids.insert(binding.id.clone());
            let entry = acc_by_agent
                .entry((binding.connection_id.clone(), agent_type.to_string()))
                .or_insert_with(|| AgentAcc {
                    connection_id: binding.connection_id.clone(),
                    agent_type: agent_type.to_string(),
                    display_name: display_for(&binding.connection_id, agent_type),
                    ..Default::default()
                });
            entry.total_tokens = entry.total_tokens.saturating_add(native.total_tokens);
            entry.input_tokens = entry.input_tokens.saturating_add(native.input_tokens);
            if let Some(cr) = native.cached_input_tokens {
                entry.has_cached = true;
                entry.cached_sum = entry.cached_sum.saturating_add(cr);
            }
            if let Some(cw) = native.cache_write_tokens {
                entry.has_cache_write = true;
                entry.cache_write_sum = entry.cache_write_sum.saturating_add(cw);
            }
            entry.output_tokens = entry.output_tokens.saturating_add(native.output_tokens);
            entry.thought_tokens = entry.thought_tokens.saturating_add(native.thought_tokens);
            if let Some(cost) = native.cost_usd {
                entry.has_cost = true;
                entry.cost_sum += cost;
            }
            if binding.last_seen_at >= entry.latest_context_ts && native.latest_context_tokens > 0 {
                entry.latest_context_ts = binding.last_seen_at;
                entry.latest_context_tokens = native.latest_context_tokens;
            }
            entry.session_ids.insert(binding.native_session_id.clone());
            entry.has_native = true;
        }
    }

    // 2. 统计交接包带入的上下文估算量，以及未被原生会话覆盖的 run.usage
    let mut handoff_overhead_tokens: u64 = 0;
    let mut active_context_tokens: u64 = 0;
    let mut active_context_ts: i64 = -1;

    for run in runs {
        let entry = acc_by_agent
            .entry((run.connection_id.clone(), run.agent_type.clone()))
            .or_insert_with(|| AgentAcc {
                connection_id: run.connection_id.clone(),
                agent_type: run.agent_type.clone(),
                display_name: display_for(&run.connection_id, &run.agent_type),
                ..Default::default()
            });
        entry.run_count += 1;

        if let Some(handoff) = run.handoff.as_ref().and_then(Value::as_object) {
            if handoff.get("mode").and_then(Value::as_str) == Some("handoff") {
                if let Some(est) = read_u64_key(handoff, &["estimatedTokens"]) {
                    entry.handoff_tokens = entry.handoff_tokens.saturating_add(est);
                    handoff_overhead_tokens = handoff_overhead_tokens.saturating_add(est);
                }
            }
        }

        let covered_by_native = run
            .binding_id
            .as_deref()
            .is_some_and(|bid| covered_binding_ids.contains(bid));

        let ts = run.ended_at.unwrap_or(run.started_at);
        if let Some(usage) = run.usage.as_ref() {
            if let Some(parsed) = parse_usage_object(usage, &run.agent_type) {
                if ts >= active_context_ts && parsed.latest_context_tokens > 0 {
                    active_context_ts = ts;
                    active_context_tokens = parsed.latest_context_tokens;
                }
                if !covered_by_native {
                    entry.total_tokens = entry.total_tokens.saturating_add(parsed.total_tokens);
                    entry.input_tokens = entry.input_tokens.saturating_add(parsed.input_tokens);
                    if let Some(cr) = parsed.cached_input_tokens {
                        entry.has_cached = true;
                        entry.cached_sum = entry.cached_sum.saturating_add(cr);
                    }
                    if let Some(cw) = parsed.cache_write_tokens {
                        entry.has_cache_write = true;
                        entry.cache_write_sum = entry.cache_write_sum.saturating_add(cw);
                    }
                    entry.output_tokens = entry.output_tokens.saturating_add(parsed.output_tokens);
                    entry.thought_tokens = entry.thought_tokens.saturating_add(parsed.thought_tokens);
                    if let Some(cost) = parsed.cost_usd {
                        entry.has_cost = true;
                        entry.cost_sum += cost;
                    }
                    if ts >= entry.latest_context_ts && parsed.latest_context_tokens > 0 {
                        entry.latest_context_ts = ts;
                        entry.latest_context_tokens = parsed.latest_context_tokens;
                    }
                    entry.has_run_usage = true;
                }
            }
        }
    }

    // 3. 若某会话没有任何实测 native / run 用量，使用会话正文估算兜底
    let has_any_measured = acc_by_agent
        .values()
        .any(|a| a.total_tokens > 0 && (a.has_native || a.has_run_usage));
    if !has_any_measured && !messages.is_empty() {
        let mut msg_est: u64 = 0;
        let mut out_est: u64 = 0;
        let mut in_est: u64 = 0;
        for m in messages {
            let t = estimate_text_tokens(&m.content);
            msg_est = msg_est.saturating_add(t);
            if m.role == "assistant" {
                out_est = out_est.saturating_add(t);
            } else if m.role == "user" {
                in_est = in_est.saturating_add(t);
            }
        }
        if msg_est > 0 {
            let fallback_run = runs.iter().rev().find(|r| r.stage != "compacting");
            let (conn_id, agent_type) = match fallback_run {
                Some(r) => (r.connection_id.clone(), r.agent_type.clone()),
                None => ("session".to_string(), "session".to_string()),
            };
            let entry = acc_by_agent
                .entry((conn_id.clone(), agent_type.clone()))
                .or_insert_with(|| AgentAcc {
                    connection_id: conn_id.clone(),
                    agent_type: agent_type.clone(),
                    display_name: display_for(&conn_id, &agent_type),
                    ..Default::default()
                });
            entry.total_tokens = msg_est;
            entry.input_tokens = in_est;
            entry.output_tokens = out_est;
            entry.latest_context_tokens = msg_est;
        }
    }

    let mut by_agent: Vec<AgentHubAgentTokenBreakdown> = acc_by_agent
        .into_values()
        .filter(|a| a.total_tokens > 0 || a.run_count > 0 || !a.session_ids.is_empty())
        .map(|a| {
            let source = if a.has_native {
                "native_session"
            } else if a.has_run_usage {
                "run_usage"
            } else {
                "estimated"
            };
            AgentHubAgentTokenBreakdown {
                connection_id: a.connection_id,
                agent_type: a.agent_type,
                display_name: a.display_name,
                total_tokens: a.total_tokens,
                input_tokens: a.input_tokens,
                cached_input_tokens: a.has_cached.then_some(a.cached_sum),
                cache_write_tokens: a.has_cache_write.then_some(a.cache_write_sum),
                output_tokens: a.output_tokens,
                thought_tokens: a.thought_tokens,
                latest_context_tokens: a.latest_context_tokens,
                handoff_tokens: a.handoff_tokens,
                cost_usd: a.has_cost.then_some(a.cost_sum),
                session_count: a.session_ids.len(),
                run_count: a.run_count,
                source: source.to_string(),
            }
        })
        .collect();

    by_agent.sort_by_key(|b| std::cmp::Reverse(b.total_tokens));

    let total_tokens: u64 = by_agent.iter().map(|a| a.total_tokens).sum();
    let total_input_tokens: u64 = by_agent.iter().map(|a| a.input_tokens).sum();
    let total_output_tokens: u64 = by_agent.iter().map(|a| a.output_tokens).sum();
    let mut cached_total = 0u64;
    let mut any_cached = false;
    let mut cost_total = 0.0_f64;
    let mut any_cost = false;
    for a in &by_agent {
        if let Some(c) = a.cached_input_tokens {
            any_cached = true;
            cached_total = cached_total.saturating_add(c);
        }
        if let Some(cost) = a.cost_usd {
            any_cost = true;
            cost_total += cost;
        }
        if active_context_tokens == 0 && a.latest_context_tokens > 0 {
            active_context_tokens = a.latest_context_tokens;
        }
    }

    let agent_count = by_agent.iter().filter(|a| a.total_tokens > 0).count().max(
        usize::from(!by_agent.is_empty()),
    );

    AgentHubConversationTokenStats {
        conversation_id: conversation_id.to_string(),
        total_tokens,
        total_input_tokens,
        total_cached_tokens: any_cached.then_some(cached_total),
        total_output_tokens,
        total_cost_usd: any_cost.then_some(cost_total),
        handoff_overhead_tokens,
        active_context_tokens,
        agent_count,
        by_agent,
        updated_at: Utc::now().timestamp_millis(),
    }
}
