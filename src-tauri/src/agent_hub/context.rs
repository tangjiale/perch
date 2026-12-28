use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::{json, Value};

use super::types::{AgentHubConstraint, AgentHubGitSnapshot, AgentHubMessage};

const MAX_HANDOFF_CHARS: usize = 24_000; // 约 6k-8k tokens 软目标
const MAX_RESUME_CHARS: usize = 10_000; // 约 3k tokens 软目标

fn run_git(dir: &Path, args: &[&str]) -> Option<String> {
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
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn capture_git_snapshot(workspace_path: &Path) -> AgentHubGitSnapshot {
    if !workspace_path.is_dir() {
        return AgentHubGitSnapshot {
            is_git: false,
            branch: None,
            head: None,
            status_short: String::new(),
            diff_stat: String::new(),
        };
    }
    let Some(head) = run_git(workspace_path, &["rev-parse", "--short", "HEAD"]) else {
        return AgentHubGitSnapshot {
            is_git: false,
            branch: None,
            head: None,
            status_short: String::new(),
            diff_stat: String::new(),
        };
    };
    let branch = run_git(workspace_path, &["rev-parse", "--abbrev-ref", "HEAD"]);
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
    AgentHubGitSnapshot {
        is_git: true,
        branch,
        head: Some(head),
        status_short,
        diff_stat,
    }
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
    acknowledged_seq: i64,
    has_native_session: bool,
    stage: &str,
) -> DispatchEnvelope {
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
        let truncated = raw_prompt.chars().count() > MAX_RESUME_CHARS;
        let prompt = truncate_middle(&raw_prompt, MAX_RESUME_CHARS, "resume-delta");
        let estimated_tokens = prompt.chars().count() / 3;
        let handoff_json = json!({
            "schema": 2,
            "mode": "resume",
            "conversationId": conversation_id,
            "fromSeq": acknowledged_seq,
            "deltaCount": unseen.len(),
            "estimatedTokens": estimated_tokens,
            "truncated": truncated,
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

    // 跨工具接力或首次会话：L1 确定性锚点 + L2 最近结果与增量消息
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

    // L2：带上一位 Agent 的最终回复原文与最近用户消息
    let last_assistant = history
        .iter()
        .rev()
        .find(|m| m.role == "assistant" && !m.content.trim().is_empty());
    let mut source_ids = Vec::new();
    if let Some(m) = last_assistant {
        source_ids.push(m.id.clone());
        let label = m.agent_type.as_deref().unwrap_or("前序 Agent");
        parts.push(format!(
            "### 上一位 Agent（{label} · seq {}）结果\n{}",
            m.seq,
            truncate_middle(&mask_secrets(&m.content), 6000, &format!("msg {}", m.id))
        ));
    }

    if stage == "planning" {
        parts.push(
            "### 当前模式：只读规划\n请先核对相关文件，输出精简可执行的修改步骤、涉及文件与验收标准；**本轮不要修改文件或执行破坏性命令**。"
                .to_string(),
        );
    }

    parts.push(format!("### 当前用户需求\n{clean_input}"));

    let raw_prompt = parts.join("\n\n");
    let truncated = raw_prompt.chars().count() > MAX_HANDOFF_CHARS;
    let prompt = truncate_middle(&raw_prompt, MAX_HANDOFF_CHARS, "handoff");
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
        "sourceMessageIds": source_ids,
        "estimatedTokens": estimated_tokens,
        "truncated": truncated,
    });
    DispatchEnvelope {
        prompt,
        handoff_json,
        is_resume: false,
        estimated_tokens,
        truncated,
    }
}
