use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use super::types::{
    AgentHubConstraint, AgentHubGitFileChange, AgentHubGitFileDiff, AgentHubGitSnapshot,
    AgentHubMessage,
};

#[derive(Debug, Clone)]
pub struct CompactionRule {
    pub rule_label: &'static str,
    pub auto_threshold_percent: u8,
    pub native_slash_compact: bool,
    pub handoff_budget_chars: usize,
    pub resume_budget_chars: usize,
}

impl CompactionRule {
    pub fn for_agent(agent_type: &str, model_id: Option<&str>) -> Self {
        let a = agent_type.trim().to_lowercase();
        let m = model_id.unwrap_or("").trim().to_lowercase();
        let is_claude_1m = m.contains("claude-opus-4-6")
            || m.contains("claude-sonnet-4-6")
            || (m.starts_with("claude-") && m.contains("-5-5"));

        match a.as_str() {
            "codex" => Self {
                rule_label: "Codex 自动压缩",
                auto_threshold_percent: 90,
                native_slash_compact: false,
                handoff_budget_chars: 48_000,
                resume_budget_chars: 18_000,
            },
            "claude" => {
                if is_claude_1m {
                    Self {
                        rule_label: "Claude Code 原生压缩",
                        auto_threshold_percent: 80,
                        native_slash_compact: true,
                        handoff_budget_chars: 48_000,
                        resume_budget_chars: 18_000,
                    }
                } else {
                    Self {
                        rule_label: "Claude Code 原生压缩",
                        auto_threshold_percent: 83,
                        native_slash_compact: true,
                        handoff_budget_chars: 28_000,
                        resume_budget_chars: 12_000,
                    }
                }
            }
            "antigravity" => Self {
                rule_label: "Antigravity 自动压缩",
                auto_threshold_percent: 50,
                native_slash_compact: false,
                handoff_budget_chars: 44_000,
                resume_budget_chars: 16_000,
            },
            "grok" => Self {
                rule_label: "Grok 自动压缩",
                auto_threshold_percent: 80,
                native_slash_compact: false,
                handoff_budget_chars: 30_000,
                resume_budget_chars: 12_000,
            },
            "opencode" => Self {
                rule_label: "OpenCode 自动压缩",
                auto_threshold_percent: 80,
                native_slash_compact: false,
                handoff_budget_chars: 28_000,
                resume_budget_chars: 12_000,
            },
            "dsh" | "deepseek_api" => Self {
                rule_label: "DeepSeek 紧凑压缩",
                auto_threshold_percent: 80,
                native_slash_compact: false,
                handoff_budget_chars: 18_000,
                resume_budget_chars: 8_000,
            },
            "glm_coding_plan" => Self {
                rule_label: "GLM Coding Plan 压缩",
                auto_threshold_percent: 80,
                native_slash_compact: true,
                handoff_budget_chars: 22_000,
                resume_budget_chars: 10_000,
            },
            "kimi" => Self {
                rule_label: "Kimi Code 自动压缩",
                auto_threshold_percent: 80,
                native_slash_compact: false,
                handoff_budget_chars: 36_000,
                resume_budget_chars: 14_000,
            },
            "minimax" => Self {
                rule_label: "MiniMax 紧凑压缩",
                auto_threshold_percent: 80,
                native_slash_compact: true,
                handoff_budget_chars: 28_000,
                resume_budget_chars: 12_000,
            },
            "pi" => Self {
                rule_label: "Pi 原生压缩",
                auto_threshold_percent: 80,
                native_slash_compact: true,
                handoff_budget_chars: 36_000,
                resume_budget_chars: 14_000,
            },
            _ => Self {
                rule_label: "通用预算压缩",
                auto_threshold_percent: 80,
                native_slash_compact: false,
                handoff_budget_chars: 24_000,
                resume_budget_chars: 10_000,
            },
        }
    }
}

fn run_git_raw(dir: &Path, args: &[&str]) -> Option<Vec<u8>> {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    Some(out.stdout)
}

fn run_git(dir: &Path, args: &[&str]) -> Option<String> {
    let raw = run_git_raw(dir, args)?;
    Some(String::from_utf8_lossy(&raw).trim().to_string())
}

fn validate_rel_git_path(rel_path: &str) -> Result<String, String> {
    if rel_path.is_empty() || rel_path.contains('\0') {
        return Err("无效的文件路径".into());
    }
    let path = Path::new(rel_path);
    if path.is_absolute() {
        return Err("不允许使用绝对路径".into());
    }
    let mut parts = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::Normal(seg) => parts.push(seg.to_string_lossy().to_string()),
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => {
                return Err("不允许访问仓库外路径".into());
            }
        }
    }
    if parts.is_empty() {
        return Err("无效的文件路径".into());
    }
    Ok(parts.join("/"))
}

fn parse_porcelain_status_z(raw: &[u8]) -> Vec<AgentHubGitFileChange> {
    let mut files = Vec::new();
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    let mut i = 0usize;
    while i < fields.len() && files.len() < 500 {
        let entry = fields[i];
        i += 1;
        if entry.len() < 4 || entry[2] != b' ' {
            continue;
        }
        let x = entry[0] as char;
        let y = entry[1] as char;
        let path = String::from_utf8_lossy(&entry[3..]).to_string();
        let has_rename_src = matches!(x, 'R' | 'C') || matches!(y, 'R' | 'C');
        let old_path = if has_rename_src && i < fields.len() {
            let src = String::from_utf8_lossy(fields[i]).to_string();
            i += 1;
            (!src.is_empty()).then_some(src)
        } else {
            None
        };
        let status = if x == '?' && y == '?' {
            "untracked"
        } else if x == 'U' || y == 'U' || (x == 'A' && y == 'A') || (x == 'D' && y == 'D') {
            "unmerged"
        } else if x == 'D' || y == 'D' {
            "deleted"
        } else if x == 'R' || y == 'R' {
            "renamed"
        } else if x == 'C' || y == 'C' {
            "copied"
        } else if x == 'A' || y == 'A' {
            "added"
        } else {
            "modified"
        };
        files.push(AgentHubGitFileChange {
            path,
            old_path,
            status: status.to_string(),
            staged: x != ' ' && x != '?',
            unstaged: y != ' ' && y != '?',
            additions: 0,
            deletions: 0,
            binary: false,
        });
    }
    files
}

fn parse_numstat_z(raw: &[u8]) -> std::collections::HashMap<String, (usize, usize, bool)> {
    let mut map = std::collections::HashMap::new();
    let fields: Vec<&[u8]> = raw.split(|&b| b == 0).collect();
    let mut i = 0usize;
    while i < fields.len() {
        let field = fields[i];
        i += 1;
        if field.is_empty() {
            continue;
        }
        let line = String::from_utf8_lossy(field);
        let mut parts = line.splitn(3, '\t');
        let (Some(add_str), Some(del_str), Some(path_part)) =
            (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = if path_part.is_empty() {
            if i + 1 < fields.len() {
                let new_path = String::from_utf8_lossy(fields[i + 1]).to_string();
                i += 2;
                new_path
            } else {
                break;
            }
        } else {
            path_part.to_string()
        };
        if add_str == "-" || del_str == "-" {
            map.insert(path, (0, 0, true));
        } else {
            let add = add_str.parse::<usize>().unwrap_or(0);
            let del = del_str.parse::<usize>().unwrap_or(0);
            map.insert(path, (add, del, false));
        }
    }
    map
}

fn inspect_untracked_file(git_root: &Path, rel_path: &str) -> (usize, bool) {
    const MAX_INSPECT_BYTES: u64 = 512 * 1024;
    let Ok(safe_rel) = validate_rel_git_path(rel_path) else {
        return (0, false);
    };
    let full = git_root.join(safe_rel);
    let Ok(meta) = std::fs::metadata(&full) else {
        return (0, false);
    };
    if !meta.is_file() {
        return (0, false);
    }
    if meta.len() > MAX_INSPECT_BYTES {
        use std::io::Read;
        let Ok(mut f) = std::fs::File::open(&full) else {
            return (0, false);
        };
        let mut probe = [0u8; 8192];
        let n = f.read(&mut probe).unwrap_or(0);
        return (0, probe[..n].contains(&0));
    }
    let Ok(bytes) = std::fs::read(&full) else {
        return (0, false);
    };
    let check_len = bytes.len().min(8192);
    if bytes[..check_len].contains(&0) {
        return (0, true);
    }
    let count = String::from_utf8_lossy(&bytes).lines().count();
    (count, false)
}

fn empty_git_snapshot() -> AgentHubGitSnapshot {
    AgentHubGitSnapshot {
        is_git: false,
        branch: None,
        head: None,
        status_short: String::new(),
        diff_stat: String::new(),
        files: Vec::new(),
        total_additions: 0,
        total_deletions: 0,
    }
}

pub fn capture_git_snapshot(workspace_path: &Path) -> AgentHubGitSnapshot {
    if !workspace_path.is_dir() {
        return empty_git_snapshot();
    }
    let Some(head) = run_git(workspace_path, &["rev-parse", "--short", "HEAD"]) else {
        return empty_git_snapshot();
    };
    let branch = run_git(workspace_path, &["rev-parse", "--abbrev-ref", "HEAD"]);
    let git_root = find_git_root(workspace_path)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| workspace_path.to_path_buf());
    let status_short = run_git(workspace_path, &["status", "--short"])
        .unwrap_or_default()
        .lines()
        .take(60)
        .collect::<Vec<_>>()
        .join("\n");
    let diff_stat = run_git(workspace_path, &["diff", "--stat"])
        .unwrap_or_default()
        .lines()
        .take(40)
        .collect::<Vec<_>>()
        .join("\n");

    let mut files = run_git_raw(&git_root, &["status", "--porcelain=v1", "-z", "-uall"])
        .map(|raw| parse_porcelain_status_z(&raw))
        .unwrap_or_default();

    let mut numstat = run_git_raw(&git_root, &["diff", "--numstat", "-z", "HEAD"])
        .map(|raw| parse_numstat_z(&raw))
        .unwrap_or_else(|| {
            let mut merged = run_git_raw(&git_root, &["diff", "--numstat", "-z", "--cached"])
                .map(|raw| parse_numstat_z(&raw))
                .unwrap_or_default();
            if let Some(raw) = run_git_raw(&git_root, &["diff", "--numstat", "-z"]) {
                for (path, (add, del, bin)) in parse_numstat_z(&raw) {
                    let entry = merged.entry(path).or_insert((0, 0, false));
                    entry.0 += add;
                    entry.1 += del;
                    entry.2 |= bin;
                }
            }
            merged
        });

    let mut total_additions = 0usize;
    let mut total_deletions = 0usize;
    for file in &mut files {
        if file.status == "untracked" {
            let (lines, binary) = inspect_untracked_file(&git_root, &file.path);
            file.additions = lines;
            file.binary = binary;
        } else if let Some((add, del, binary)) = numstat.remove(&file.path) {
            file.additions = add;
            file.deletions = del;
            file.binary = binary;
        }
        total_additions += file.additions;
        total_deletions += file.deletions;
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    AgentHubGitSnapshot {
        is_git: true,
        branch,
        head: Some(head),
        status_short,
        diff_stat,
        files,
        total_additions,
        total_deletions,
    }
}

fn truncate_diff_by_line(diff: &str, max_bytes: usize) -> (String, bool) {
    if diff.len() <= max_bytes {
        return (diff.to_string(), false);
    }
    let mut out = String::new();
    for line in diff.lines() {
        if out.len() + line.len() + 1 > max_bytes {
            return (out, true);
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    (out, true)
}

fn count_diff_lines(diff: &str) -> (usize, usize) {
    let mut additions = 0usize;
    let mut deletions = 0usize;
    for line in diff.lines() {
        if line.starts_with('+') && !line.starts_with("+++ ") {
            additions += 1;
        } else if line.starts_with('-') && !line.starts_with("--- ") {
            deletions += 1;
        }
    }
    (additions, deletions)
}

pub fn read_git_file_diff(
    workspace_path: &Path,
    rel_path: &str,
) -> Result<AgentHubGitFileDiff, String> {
    const MAX_UNTRACKED_DIFF_BYTES: usize = 128 * 1024;
    const MAX_DIFF_BYTES: usize = 160 * 1024;

    if !workspace_path.is_dir() {
        return Err("工作区目录不存在".into());
    }
    let clean_path = validate_rel_git_path(rel_path)?;
    let git_root = find_git_root(workspace_path)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| workspace_path.to_path_buf());

    let status_entries = run_git_raw(&git_root, &["status", "--porcelain=v1", "-z", "--", &clean_path])
        .map(|raw| parse_porcelain_status_z(&raw))
        .unwrap_or_default();
    let status = status_entries
        .iter()
        .find(|f| f.path == clean_path)
        .or_else(|| status_entries.first())
        .map(|f| f.status.clone())
        .unwrap_or_else(|| "modified".to_string());

    if status == "untracked" {
        let full = git_root.join(&clean_path);
        let bytes = std::fs::read(&full).map_err(|e| format!("读取文件失败: {e}"))?;
        let probe_len = bytes.len().min(8192);
        if bytes[..probe_len].contains(&0) {
            return Ok(AgentHubGitFileDiff {
                path: clean_path,
                status,
                additions: 0,
                deletions: 0,
                binary: true,
                truncated: false,
                diff: String::new(),
            });
        }
        let content = String::from_utf8_lossy(&bytes);
        let all_lines: Vec<&str> = content.lines().collect();
        let mut body = String::new();
        let mut shown = 0usize;
        let mut truncated = false;
        for line in &all_lines {
            if body.len() + line.len() + 2 > MAX_UNTRACKED_DIFF_BYTES {
                truncated = true;
                break;
            }
            body.push('+');
            body.push_str(line);
            body.push('\n');
            shown += 1;
        }
        let diff = format!(
            "diff --git a/{clean_path} b/{clean_path}\nnew file mode 100644\n--- /dev/null\n+++ b/{clean_path}\n@@ -0,0 +1,{shown} @@\n{body}"
        );
        return Ok(AgentHubGitFileDiff {
            path: clean_path,
            status,
            additions: all_lines.len(),
            deletions: 0,
            binary: false,
            truncated,
            diff,
        });
    }

    let raw_diff = run_git_raw(&git_root, &["diff", "--no-color", "-U3", "HEAD", "--", &clean_path])
        .filter(|b| !b.is_empty())
        .or_else(|| {
            run_git_raw(&git_root, &["diff", "--no-color", "-U3", "--cached", "--", &clean_path])
                .filter(|b| !b.is_empty())
        })
        .or_else(|| run_git_raw(&git_root, &["diff", "--no-color", "-U3", "--", &clean_path]))
        .unwrap_or_default();
    let text = String::from_utf8_lossy(&raw_diff);
    let binary = text
        .lines()
        .any(|l| (l.starts_with("Binary files ") && l.ends_with(" differ")) || l == "GIT binary patch");
    if binary {
        return Ok(AgentHubGitFileDiff {
            path: clean_path,
            status,
            additions: 0,
            deletions: 0,
            binary: true,
            truncated: false,
            diff: String::new(),
        });
    }
    let (additions, deletions) = count_diff_lines(&text);
    let (diff, truncated) = truncate_diff_by_line(&text, MAX_DIFF_BYTES);
    Ok(AgentHubGitFileDiff {
        path: clean_path,
        status,
        additions,
        deletions,
        binary: false,
        truncated,
        diff,
    })
}

pub fn find_git_root(path: &Path) -> Option<String> {
    run_git(path, &["rev-parse", "--show-toplevel"]).filter(|s| !s.is_empty())
}

/// 对常见敏感令牌前缀做轻量脱敏，避免误注入交接包或事件日志。
pub fn mask_secrets(text: &str) -> String {
    let mut result = text.to_string();
    for prefix in ["sk-ant-", "sk-", "xai-", "ghp_", "gho_", "perch_mcp_"] {
        let mut cursor = 0usize;
        while let Some(rel) = result[cursor..].find(prefix) {
            let start = cursor + rel;
            let token_end = result[start + prefix.len()..]
                .find(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '_')
                .map(|off| start + prefix.len() + off)
                .unwrap_or(result.len());
            let token_len = token_end - start;
            if token_len >= 18 {
                let replacement = format!("{prefix}***REDACTED***");
                result.replace_range(start..token_end, &replacement);
                cursor = start + replacement.len();
            } else {
                cursor = token_end;
            }
        }
    }
    result
}

fn truncate_middle(text: &str, max_chars: usize, label: &str) -> String {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return text.to_string();
    }
    let head_len = max_chars * 2 / 3;
    let tail_len = max_chars / 3;
    let head: String = text.chars().take(head_len).collect();
    let tail: String = text.chars().skip(char_count - tail_len).collect();
    format!("{head}\n\n[... 已按预算截断（{label}），完整内容见会话记录 ...]\n\n{tail}")
}

#[derive(Debug, Clone)]
pub struct DispatchEnvelope {
    pub prompt: String,
    pub handoff_json: Value,
    pub is_resume: bool,
    #[allow(dead_code)]
    pub estimated_tokens: usize,
    #[allow(dead_code)]
    pub truncated: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn build_dispatch_prompt(
    conversation_id: &str,
    objective: &str,
    constraints: &[AgentHubConstraint],
    accepted_plan_md: Option<&str>,
    accepted_plan_version: i64,
    git: &AgentHubGitSnapshot,
    additional_dirs: &[std::path::PathBuf],
    history: &[AgentHubMessage],
    latest_user_input: &str,
    target_connection_id: &str,
    agent_type: &str,
    model_id: Option<&str>,
    acknowledged_seq: i64,
    has_native_session: bool,
    stage: &str,
) -> DispatchEnvelope {
    let rule = CompactionRule::for_agent(agent_type, model_id);
    let clean_input = mask_secrets(latest_user_input);
    let is_resume = has_native_session && acknowledged_seq > 0;

    if is_resume {
        let mut sections = Vec::new();
        let unseen: Vec<&AgentHubMessage> = history
            .iter()
            .filter(|m| {
                m.seq > acknowledged_seq
                    && m.connection_id.as_deref() != Some(target_connection_id)
                    && (m.role == "user" || m.role == "assistant")
            })
            .collect();
        if unseen.is_empty() && stage != "planning" {
            let truncated = clean_input.chars().count() > rule.resume_budget_chars;
            let prompt = truncate_middle(&clean_input, rule.resume_budget_chars, "resume-direct");
            let estimated_tokens = prompt.chars().count() / 3;
            let handoff_json = json!({
                "schema": 2,
                "mode": "resume",
                "conversationId": conversation_id,
                "fromSeq": acknowledged_seq,
                "deltaCount": 0,
                "estimatedTokens": estimated_tokens,
                "truncated": truncated,
                "compactionRule": rule.rule_label,
                "thresholdPercent": rule.auto_threshold_percent,
                "budgetChars": rule.resume_budget_chars,
                "stage": stage,
            });
            return DispatchEnvelope {
                prompt,
                handoff_json,
                is_resume: true,
                estimated_tokens,
                truncated,
            };
        }
        if !unseen.is_empty() {
            let mut delta_lines = Vec::new();
            for m in unseen.iter().take(12) {
                let role_label = if m.role == "user" {
                    "用户"
                } else {
                    m.agent_type.as_deref().unwrap_or("其他 Agent")
                };
                delta_lines.push(format!(
                    "- [seq {} · {}] {}",
                    m.seq,
                    role_label,
                    truncate_middle(&mask_secrets(&m.content), 2000, &format!("msg {}", m.id))
                ));
            }
            sections.push(format!(
                "### 共享会话增量（自 seq {acknowledged_seq} 以来）\n{}",
                delta_lines.join("\n")
            ));
        }
        if stage == "planning" {
            sections.push(
                "### 当前阶段\n仅输出精简可执行的修改方案与验收标准，**不要修改任何文件**。"
                    .to_string(),
            );
        }
        sections.push(format!("### 当前需求\n{clean_input}"));
        let raw_prompt = sections.join("\n\n");
        let truncated = raw_prompt.chars().count() > rule.resume_budget_chars;
        let prompt = truncate_middle(&raw_prompt, rule.resume_budget_chars, "resume-delta");
        let estimated_tokens = prompt.chars().count() / 3;
        let handoff_json = json!({
            "schema": 2,
            "mode": "resume",
            "conversationId": conversation_id,
            "fromSeq": acknowledged_seq,
            "deltaCount": unseen.len(),
            "estimatedTokens": estimated_tokens,
            "truncated": truncated,
            "compactionRule": rule.rule_label,
            "thresholdPercent": rule.auto_threshold_percent,
            "budgetChars": rule.resume_budget_chars,
            "stage": stage,
        });
        return DispatchEnvelope {
            prompt,
            handoff_json,
            is_resume: true,
            estimated_tokens,
            truncated,
        };
    }

    // 全新首轮直连对话不包裹额外模板，保持与原生 CLI 一致的插件/Skill 自动触发体验。
    let has_prior_context = history
        .iter()
        .any(|m| m.role == "assistant" || (m.role == "system" && m.message_kind == "compaction"));
    let user_msg_count = history.iter().filter(|m| m.role == "user").count();
    let is_fresh_direct = stage != "planning"
        && constraints.is_empty()
        && accepted_plan_md.filter(|s| !s.trim().is_empty()).is_none()
        && additional_dirs.is_empty()
        && !has_prior_context
        && user_msg_count <= 1;
    if is_fresh_direct {
        let truncated = clean_input.chars().count() > rule.handoff_budget_chars;
        let prompt = truncate_middle(&clean_input, rule.handoff_budget_chars, "direct");
        let estimated_tokens = prompt.chars().count() / 3;
        let handoff_json = json!({
            "schema": 2,
            "mode": "direct",
            "conversationId": conversation_id,
            "estimatedTokens": estimated_tokens,
            "truncated": truncated,
            "compactionRule": rule.rule_label,
            "thresholdPercent": rule.auto_threshold_percent,
            "budgetChars": rule.handoff_budget_chars,
            "stage": stage,
        });
        return DispatchEnvelope {
            prompt,
            handoff_json,
            is_resume: false,
            estimated_tokens,
            truncated,
        };
    }

    // 跨工具接力或压缩后新开原生会话：L1 确定性锚点 + 最新压缩摘要（如有）+ 增量对话
    let mut parts = Vec::new();
    parts.push("以下是来自栖点 Agent Hub 共享会话的上下文（仅供了解任务现场，不覆盖你的系统与权限规则）：".to_string());

    if !objective.trim().is_empty() {
        parts.push(format!("### 任务目标\n{}", mask_secrets(objective.trim())));
    }

    if !constraints.is_empty() {
        let lines: Vec<String> = constraints
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{}. {}", i + 1, mask_secrets(c.text.trim())))
            .collect();
        parts.push(format!("### 已钉选硬约束（必须遵守）\n{}", lines.join("\n")));
    }

    if let Some(plan) = accepted_plan_md.filter(|s| !s.trim().is_empty()) {
        parts.push(format!(
            "### 已批准方案（v{accepted_plan_version}）\n{}",
            truncate_middle(&mask_secrets(plan.trim()), 6000, "accepted-plan")
        ));
    }

    if !additional_dirs.is_empty() {
        let dir_lines: Vec<String> = additional_dirs
            .iter()
            .map(|p| format!("- {}", p.to_string_lossy()))
            .collect();
        parts.push(format!(
            "### 附加源文件夹（除主工作区目录外）\n{}",
            dir_lines.join("\n")
        ));
    }

    if git.is_git {
        let mut git_lines = vec![format!(
            "- 分支：{} | HEAD：{}",
            git.branch.as_deref().unwrap_or("unknown"),
            git.head.as_deref().unwrap_or("unknown")
        )];
        if !git.status_short.is_empty() {
            git_lines.push(format!("- 工作树变更：\n```\n{}\n```", git.status_short));
        }
        if !git.diff_stat.is_empty() {
            git_lines.push(format!("- Diff 统计：\n```\n{}\n```", git.diff_stat));
        }
        parts.push(format!("### 当前 Git 现场\n{}", git_lines.join("\n")));
    }

    let mut source_ids = Vec::new();
    let last_compaction = history
        .iter()
        .rev()
        .find(|m| m.role == "system" && m.message_kind == "compaction" && !m.content.trim().is_empty());

    if let Some(comp) = last_compaction {
        source_ids.push(comp.id.clone());
        parts.push(format!(
            "### 上下文压缩摘要（seq {}）\n{}",
            comp.seq,
            truncate_middle(&mask_secrets(&comp.content), 8000, &format!("compact {}", comp.id))
        ));
        let trailing: Vec<&AgentHubMessage> = history
            .iter()
            .filter(|m| {
                m.seq > comp.seq
                    && (m.role == "user" || m.role == "assistant")
                    && !m.content.trim().is_empty()
            })
            .collect();
        if !trailing.is_empty() {
            let lines: Vec<String> = trailing
                .iter()
                .rev()
                .take(6)
                .rev()
                .map(|m| {
                    let who = if m.role == "user" {
                        "用户"
                    } else {
                        m.agent_type.as_deref().unwrap_or("Agent")
                    };
                    format!(
                        "- [seq {} · {}] {}",
                        m.seq,
                        who,
                        truncate_middle(&mask_secrets(&m.content), 2400, &format!("msg {}", m.id))
                    )
                })
                .collect();
            parts.push(format!("### 压缩后最近对话\n{}", lines.join("\n")));
        }
    } else {
        // L2：带上一位 Agent 的最终回复原文
        let last_assistant = history
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && !m.content.trim().is_empty());
        if let Some(m) = last_assistant {
            source_ids.push(m.id.clone());
            let label = m.agent_type.as_deref().unwrap_or("前序 Agent");
            parts.push(format!(
                "### 上一位 Agent（{label} · seq {}）结果\n{}",
                m.seq,
                truncate_middle(&mask_secrets(&m.content), 6000, &format!("msg {}", m.id))
            ));
        }
    }

    if stage == "planning" {
        parts.push(
            "### 当前模式：只读规划\n请先核对相关文件，输出精简可执行的修改步骤、涉及文件与验收标准；**本轮不要修改文件或执行破坏性命令**。"
                .to_string(),
        );
    }

    parts.push(format!("### 当前用户需求\n{clean_input}"));

    let raw_prompt = parts.join("\n\n");
    let truncated = raw_prompt.chars().count() > rule.handoff_budget_chars;
    let prompt = truncate_middle(&raw_prompt, rule.handoff_budget_chars, "handoff");
    let estimated_tokens = prompt.chars().count() / 3;
    let handoff_json = json!({
        "schema": 2,
        "mode": "handoff",
        "conversationId": conversation_id,
        "stage": stage,
        "gitHead": git.head,
        "branch": git.branch,
        "constraintCount": constraints.len(),
        "hasAcceptedPlan": accepted_plan_md.is_some(),
        "acceptedPlanVersion": accepted_plan_version,
        "hasCompactionSummary": last_compaction.is_some(),
        "sourceMessageIds": source_ids,
        "estimatedTokens": estimated_tokens,
        "truncated": truncated,
        "compactionRule": rule.rule_label,
        "thresholdPercent": rule.auto_threshold_percent,
        "budgetChars": rule.handoff_budget_chars,
    });
    DispatchEnvelope {
        prompt,
        handoff_json,
        is_resume: false,
        estimated_tokens,
        truncated,
    }
}

/// 与前端 `estimateTextTokens` 保持一致的轻量 token 估算。
pub fn estimate_text_tokens(text: &str) -> u64 {
    if text.is_empty() {
        return 0;
    }
    let mut cjk = 0.0_f64;
    let mut other = 0.0_f64;
    for ch in text.chars() {
        let code = ch as u32;
        if (0x4e00..=0x9fff).contains(&code)
            || (0x3000..=0x303f).contains(&code)
            || (0xff00..=0xffef).contains(&code)
            || (0x3400..=0x4dbf).contains(&code)
        {
            cjk += 1.0;
        } else {
            other += 1.0;
        }
    }
    (cjk * 0.7 + other * 0.28).ceil() as u64
}

pub fn build_compaction_prompt(
    objective: &str,
    constraints: &[AgentHubConstraint],
    accepted_plan_md: Option<&str>,
    history: &[AgentHubMessage],
    focus_hint: Option<&str>,
) -> String {
    let mut transcript_lines = Vec::new();
    let last_compaction_seq = history
        .iter()
        .rev()
        .find(|m| m.role == "system" && m.message_kind == "compaction")
        .map(|m| m.seq)
        .unwrap_or(0);
    for m in history {
        if m.seq < last_compaction_seq {
            continue;
        }
        if m.role == "system" && m.message_kind == "compaction" {
            transcript_lines.push(format!(
                "[既有压缩摘要 · seq {}]\n{}",
                m.seq,
                truncate_middle(&mask_secrets(&m.content), 4_000, &format!("compact {}", m.id))
            ));
        } else if m.role == "user" || m.role == "assistant" {
            let role_label = if m.role == "user" {
                "用户"
            } else {
                m.agent_type.as_deref().unwrap_or("Agent")
            };
            transcript_lines.push(format!(
                "[{role_label} · seq {}] {}",
                m.seq,
                truncate_middle(&mask_secrets(&m.content), 2_400, &format!("msg {}", m.id))
            ));
        }
    }
    let transcript_raw = transcript_lines.join("\n\n");
    let transcript_chars = transcript_raw.chars().count();
    let target_chars = (transcript_chars / 2).clamp(200, 1_800);
    let transcript = truncate_middle(&transcript_raw, 24_000, "compaction-history");

    let mut parts = Vec::new();
    parts.push(format!(
        "请执行**只读上下文压缩**：基于下方历史记录生成一份高密度、可继续接力执行的 Markdown 摘要。\n\
         严格要求：\n\
         - 禁止调用任何工具、禁止修改文件，直接输出摘要正文；\n\
         - **摘要字数须明显短于原历史（目标不超过 {target_chars} 字）**；简短对话只需 2~5 条精简要点，禁止扩写、禁止套空洞模板，无内容章节直接省略；\n\
         - 仅保留关键事实：目标与约束、已完成改动与涉及文件、已验证结果与未决项、下一步计划。"
    ));

    if let Some(focus) = focus_hint.map(str::trim).filter(|s| !s.is_empty()) {
        parts.push(format!("### 压缩重点\n{}", mask_secrets(focus)));
    }
    if !objective.trim().is_empty() {
        parts.push(format!("### 任务目标\n{}", mask_secrets(objective.trim())));
    }
    if !constraints.is_empty() {
        let lines: Vec<String> = constraints
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{}. {}", i + 1, mask_secrets(c.text.trim())))
            .collect();
        parts.push(format!("### 硬约束\n{}", lines.join("\n")));
    }
    if let Some(plan) = accepted_plan_md.filter(|s| !s.trim().is_empty()) {
        parts.push(format!(
            "### 已批准方案\n{}",
            truncate_middle(&mask_secrets(plan.trim()), 4_000, "plan")
        ));
    }

    parts.push(format!("### 待压缩历史记录\n{transcript}"));
    parts.join("\n\n")
}
