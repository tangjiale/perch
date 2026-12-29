pub mod acp;
pub mod codex;
pub mod fake;
pub mod pi;
pub mod stream_json;

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::Value;

#[derive(Debug, Clone, Default)]
pub struct EngineTurnResult {
    pub native_session_id: Option<String>,
    pub native_turn_id: Option<String>,
    pub final_text: String,
    pub thinking_text: String,
    pub actual_model: Option<String>,
    pub usage_json: Option<Value>,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub cancelled: bool,
}

#[derive(Clone)]
pub struct EngineTurnRequest {
    #[allow(dead_code)]
    pub run_id: String,
    #[allow(dead_code)]
    pub conversation_id: String,
    pub connection_id: String,
    pub agent_type: String,
    pub binary_path: std::path::PathBuf,
    pub workspace_path: std::path::PathBuf,
    pub additional_dirs: Vec<std::path::PathBuf>,
    pub prompt: String,
    pub resume_session_id: Option<String>,
    pub model_id: Option<String>,
    pub effort: Option<String>,
    #[allow(dead_code)]
    pub fast_mode: bool,
    pub permission_mode: String,
    pub stage: String,
    pub cancelled: Arc<AtomicBool>,
}

pub trait EngineCallbacks: Send + Sync {
    fn on_process_started(&self, pid: u32);
    fn on_delta(&self, text: &str);
    fn on_thinking(&self, text: &str);
    fn on_activity(&self, summary: &str);
    fn on_compaction(&self, _phase: &str, _detail: &Value) {}
    fn on_tool(&self, phase: &str, name: &str, detail: &Value, dedup_key: Option<&str>);
    fn on_status(&self, status: &str);
    fn on_permission(&self, request_id: &str, title: &str, detail: &Value) -> String;
    fn on_native_session(&self, session_id: &str);
}

pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let single_line = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = single_line.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

pub fn truncate_utf8_prefix(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

#[allow(dead_code)]
pub fn utf8_safe_suffix(full: &str, prev_len: usize) -> Option<&str> {
    if full.len() <= prev_len {
        return None;
    }
    let mut start = prev_len;
    while start < full.len() && !full.is_char_boundary(start) {
        start += 1;
    }
    let slice = &full[start..];
    (!slice.is_empty()).then_some(slice)
}

pub fn extract_tool_call_id(detail: &Value) -> Option<String> {
    for key in ["id", "tool_use_id", "toolCallId"] {
        if let Some(s) = detail
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(s.to_string());
        }
    }
    None
}

fn strip_shell_wrapper(cmd: &str) -> &str {
    let trimmed = cmd.trim();
    for prefix in [
        "/bin/zsh -lc ",
        "/bin/bash -lc ",
        "/bin/sh -lc ",
        "/bin/zsh -c ",
        "/bin/bash -c ",
        "/bin/sh -c ",
        "zsh -lc ",
        "bash -lc ",
        "sh -lc ",
        "zsh -c ",
        "bash -c ",
        "sh -c ",
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            let unquoted = rest.trim();
            if unquoted.len() >= 2
                && ((unquoted.starts_with('\'') && unquoted.ends_with('\''))
                    || (unquoted.starts_with('"') && unquoted.ends_with('"')))
            {
                return unquoted[1..unquoted.len() - 1].trim();
            }
            return unquoted;
        }
    }
    trimmed
}

fn path_basename(raw: &str) -> &str {
    raw.trim()
        .rsplit(['/', '\\'])
        .find(|s| !s.is_empty())
        .unwrap_or(raw.trim())
}

fn pick_str<'a>(detail: &'a Value, pointers: &[&str]) -> Option<&'a str> {
    pointers.iter().find_map(|ptr| {
        detail
            .pointer(ptr)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    })
}

pub fn format_tool_label(raw_name: &str, detail: &Value) -> String {
    let trimmed_name = raw_name.trim();
    let lower = trimmed_name.to_lowercase();

    if matches!(
        lower.as_str(),
        "command_execution" | "bash" | "shell" | "run_command" | "execute_command" | "terminal"
    ) {
        if let Some(cmd) = pick_str(
            detail,
            &[
                "/command",
                "/input/command",
                "/rawInput/command",
                "/input/cmd",
                "/rawInput/cmd",
            ],
        ) {
            let clean = strip_shell_wrapper(cmd);
            return format!("执行命令: {}", truncate_chars(clean, 90));
        }
        return "执行命令".to_string();
    }

    if lower == "file_change" {
        if let Some(changes) = detail.get("changes").and_then(Value::as_array) {
            let names: Vec<&str> = changes
                .iter()
                .filter_map(|c| c.get("path").and_then(Value::as_str))
                .map(path_basename)
                .filter(|s| !s.is_empty())
                .collect();
            if names.len() == 1 {
                return format!("修改文件: {}", truncate_chars(names[0], 70));
            }
            if names.len() > 1 {
                let preview = names.iter().take(2).copied().collect::<Vec<_>>().join(", ");
                return format!(
                    "修改 {} 个文件: {}",
                    names.len(),
                    truncate_chars(&preview, 64)
                );
            }
        }
        if let Some(path) = pick_str(detail, &["/path", "/file_path"]) {
            return format!("修改文件: {}", truncate_chars(path_basename(path), 70));
        }
        return "修改文件".to_string();
    }

    if matches!(lower.as_str(), "read" | "read_file" | "view_file") {
        if let Some(p) = pick_str(
            detail,
            &[
                "/input/file_path",
                "/input/path",
                "/input/Path",
                "/rawInput/file_path",
                "/rawInput/path",
                "/file_path",
                "/path",
            ],
        ) {
            return format!("读取文件: {}", truncate_chars(path_basename(p), 70));
        }
        return "读取文件".to_string();
    }

    if matches!(
        lower.as_str(),
        "edit" | "edit_file" | "multiedit" | "apply_patch"
    ) {
        if let Some(p) = pick_str(
            detail,
            &[
                "/input/file_path",
                "/input/path",
                "/input/Path",
                "/rawInput/file_path",
                "/rawInput/path",
                "/file_path",
                "/path",
            ],
        ) {
            return format!("编辑文件: {}", truncate_chars(path_basename(p), 70));
        }
        return "编辑文件".to_string();
    }

    if matches!(lower.as_str(), "write" | "write_file" | "create_file") {
        if let Some(p) = pick_str(
            detail,
            &[
                "/input/file_path",
                "/input/path",
                "/input/Path",
                "/rawInput/file_path",
                "/rawInput/path",
                "/file_path",
                "/path",
            ],
        ) {
            return format!("写入文件: {}", truncate_chars(path_basename(p), 70));
        }
        return "写入文件".to_string();
    }

    if matches!(
        lower.as_str(),
        "grep" | "glob" | "search" | "batch_search" | "ripgrep" | "find_files"
    ) {
        if let Some(q) = pick_str(
            detail,
            &[
                "/input/pattern",
                "/input/query",
                "/rawInput/pattern",
                "/rawInput/query",
                "/pattern",
                "/query",
            ],
        ) {
            return format!("搜索: {}", truncate_chars(q, 70));
        }
        return "搜索代码".to_string();
    }

    if lower == "mcp_tool_call" {
        let server = pick_str(detail, &["/server", "/server_name"]);
        let tool = pick_str(detail, &["/tool", "/tool_name", "/name"]);
        return match (server, tool) {
            (Some(s), Some(t)) => format!("MCP: {}/{}", truncate_chars(s, 30), truncate_chars(t, 50)),
            (None, Some(t)) => format!("MCP: {}", truncate_chars(t, 60)),
            _ => "MCP 工具调用".to_string(),
        };
    }

    if matches!(lower.as_str(), "web_search" | "websearch" | "search_web") {
        if let Some(q) = pick_str(detail, &["/query", "/input/query", "/rawInput/query"]) {
            return format!("搜索网页: {}", truncate_chars(q, 70));
        }
        return "搜索网页".to_string();
    }

    if lower == "todo_list" || lower == "todowrite" {
        if let Some(items) = detail
            .get("items")
            .or_else(|| detail.pointer("/input/todos"))
            .and_then(Value::as_array)
        {
            let total = items.len();
            let done = items
                .iter()
                .filter(|item| {
                    item.get("completed").and_then(Value::as_bool) == Some(true)
                        || item
                            .get("status")
                            .and_then(Value::as_str)
                            .is_some_and(|s| s.eq_ignore_ascii_case("completed"))
                })
                .count();
            return format!("更新任务清单 ({done}/{total})");
        }
        return "更新任务清单".to_string();
    }

    if let Some(title) = pick_str(detail, &["/title", "/input/description", "/description"]) {
        if !title.eq_ignore_ascii_case("tool") {
            return truncate_chars(title, 84);
        }
    }

    if trimmed_name.is_empty() || lower == "tool" {
        "工具调用".to_string()
    } else {
        truncate_chars(trimmed_name, 84)
    }
}

pub fn extract_reasoning_headline(text: &str) -> Option<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    // 优先提取最后一段 Markdown 粗体标题（例如 Codex 的 **Inspecting files**）
    let mut last_bold: Option<String> = None;
    let mut search_from = 0;
    while let Some(rel_start) = trimmed[search_from..].find("**") {
        let start = search_from + rel_start + 2;
        if let Some(rel_end) = trimmed[start..].find("**") {
            let candidate = trimmed[start..start + rel_end].trim();
            if !candidate.is_empty() && !candidate.contains('\n') {
                last_bold = Some(truncate_chars(candidate, 80));
            }
            search_from = start + rel_end + 2;
        } else {
            break;
        }
    }
    if last_bold.is_some() {
        return last_bold;
    }
    let last_line = trimmed
        .lines()
        .rev()
        .map(|l| l.trim().trim_matches('*').trim())
        .find(|l| !l.is_empty())?;
    Some(truncate_chars(last_line, 80))
}

#[cfg(unix)]
pub fn kill_process_group(pid: u32) {
    // 使用负数 PID 终止由 process_group(0) 创建的整个进程组，防止子孙进程残留。
    if pid > 0 {
        unsafe {
            libc::killpg(pid as libc::pid_t, libc::SIGTERM);
        }
    }
}

#[cfg(not(unix))]
pub fn kill_process_group(_pid: u32) {}

#[cfg(unix)]
pub fn configure_process_group(cmd: &mut std::process::Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(not(unix))]
pub fn configure_process_group(_cmd: &mut std::process::Command) {}
