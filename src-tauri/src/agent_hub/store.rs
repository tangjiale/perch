use std::path::Path;

use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};
use uuid::Uuid;

use crate::storage::Store;

use super::context::find_git_root;
use super::path_probe::{binary_name_for_agent, resolve_binary};
use super::types::*;

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

pub fn default_capabilities(agent_type: &str) -> AgentHubCapabilities {
    match agent_type {
        "codex" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec![
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
            ],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: true,
            quota: true,
            token_usage: true,
            tool_events: true,
        },
        "claude" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec![
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
                "max".into(),
            ],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: false,
            quota: false,
            token_usage: true,
            tool_events: true,
        },
        "antigravity" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec![
                "none".into(),
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
                "max".into(),
            ],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: true,
            quota: true,
            token_usage: true,
            tool_events: true,
        },
        "grok" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec!["low".into(), "medium".into(), "high".into()],
            fast_mode: true,
            permission_callback: false,
            readonly: true,
            cancel_and_drain: true,
            account: false,
            quota: false,
            token_usage: true,
            tool_events: true,
        },
        "opencode" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: false,
            effort_levels: vec![],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: false,
            quota: false,
            token_usage: true,
            tool_events: true,
        },
        "dsh" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec!["low".into(), "medium".into(), "high".into()],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: false,
            quota: false,
            token_usage: true,
            tool_events: true,
        },
        "glm_coding_plan" => AgentHubCapabilities {
            quota: true,
            ..Default::default()
        },
        "kimi" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec!["low".into(), "medium".into(), "high".into()],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: true,
            quota: true,
            token_usage: true,
            tool_events: true,
        },
        "pi" => AgentHubCapabilities {
            structured_events: true,
            session_resume: true,
            model_list: true,
            model_switch: true,
            effort: true,
            effort_levels: vec![
                "none".into(),
                "minimal".into(),
                "low".into(),
                "medium".into(),
                "high".into(),
                "xhigh".into(),
            ],
            fast_mode: false,
            permission_callback: true,
            readonly: true,
            cancel_and_drain: true,
            account: false,
            quota: false,
            token_usage: true,
            tool_events: true,
        },
        "minimax" => AgentHubCapabilities {
            quota: true,
            ..Default::default()
        },
        "deepseek_api" => AgentHubCapabilities {
            account: true,
            quota: true,
            ..Default::default()
        },
        "opencode_go" => AgentHubCapabilities {
            quota: true,
            ..Default::default()
        },
        _ => AgentHubCapabilities::default(),
    }
}

fn secret_purpose(connection_id: &str) -> String {
    format!("agent-hub-usage:{connection_id}")
}

pub fn ensure_default_connections(store: &Store) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let now = now_ms();
    struct DefaultConn<'a> {
        id: &'a str,
        kind: &'a str,
        agent_type: &'a str,
        name: &'a str,
        host_id: Option<&'a str>,
        order: i64,
    }
    let defaults = [
        DefaultConn { id: "codex", kind: "executor", agent_type: "codex", name: "Codex", host_id: None, order: 10 },
        DefaultConn { id: "claude", kind: "executor", agent_type: "claude", name: "Claude Code", host_id: None, order: 20 },
        DefaultConn { id: "antigravity", kind: "executor", agent_type: "antigravity", name: "Antigravity", host_id: None, order: 30 },
        DefaultConn { id: "grok", kind: "executor", agent_type: "grok", name: "Grok", host_id: None, order: 40 },
        DefaultConn { id: "opencode", kind: "executor", agent_type: "opencode", name: "OpenCode", host_id: None, order: 50 },
        DefaultConn { id: "dsh", kind: "executor", agent_type: "dsh", name: "DSH Harness", host_id: None, order: 60 },
        DefaultConn { id: "kimi", kind: "executor", agent_type: "kimi", name: "Kimi Code", host_id: None, order: 62 },
        DefaultConn { id: "pi", kind: "executor", agent_type: "pi", name: "Pi", host_id: None, order: 64 },
        DefaultConn { id: "opencode_go", kind: "usage_only", agent_type: "opencode_go", name: "OpenCode Go", host_id: None, order: 70 },
        DefaultConn { id: "glm_coding_plan", kind: "usage_only", agent_type: "glm_coding_plan", name: "GLM Coding Plan", host_id: Some("claude"), order: 80 },
        DefaultConn { id: "minimax", kind: "usage_only", agent_type: "minimax", name: "MiniMax", host_id: Some("claude"), order: 85 },
        DefaultConn { id: "deepseek_api", kind: "usage_only", agent_type: "deepseek_api", name: "DeepSeek API", host_id: Some("dsh"), order: 90 },
    ];
    for item in defaults {
        let caps = serde_json::to_string(&default_capabilities(item.agent_type))
            .unwrap_or_else(|_| "{}".into());
        conn.execute(
            "INSERT OR IGNORE INTO agent_hub_connections (id, kind, agent_type, display_name, host_connection_id, capabilities_json, config_json, enabled, visible_in_bar, sort_order, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, '{}', 1, 1, ?7, ?8)",
            params![item.id, item.kind, item.agent_type, item.name, item.host_id, caps, item.order, now],
        )
        .map_err(|e| e.to_string())?;
    }
    // 兼容已初始化的旧库：为 DeepSeek API 补齐默认承载执行器 dsh。
    conn.execute(
        "UPDATE agent_hub_connections SET host_connection_id='dsh' WHERE id='deepseek_api' AND (host_connection_id IS NULL OR host_connection_id='')",
        [],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn read_secret_flag(store: &Store, connection_id: &str) -> bool {
    let conn = match store.conn.lock() {
        Ok(c) => c,
        Err(_) => return false,
    };
    let key = format!("agent_hub_secret:{connection_id}");
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
        params![key],
        |r| r.get::<_, bool>(0),
    )
    .unwrap_or(false)
}

pub fn save_usage_secret(store: &Store, connection_id: &str, secret: &str) -> Result<(), String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return delete_usage_secret(store, connection_id);
    }
    // settings 表含 CHECK(json_valid(value))，必须使用 encrypt_json 包装为合法 JSON 对象。
    let encrypted = crate::credential_vault::encrypt_json(
        &store.workspace_id,
        &secret_purpose(connection_id),
        &json!({ "secret": trimmed }),
    )?;
    let key = format!("agent_hub_secret:{connection_id}");
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, encrypted],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn read_usage_secret(store: &Store, connection_id: &str) -> Result<Option<String>, String> {
    let key = format!("agent_hub_secret:{connection_id}");
    let raw: Option<String> = {
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        conn.query_row(
            "SELECT value FROM settings WHERE key=?1",
            params![key],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
    };
    let Some(ciphertext) = raw else {
        return Ok(None);
    };
    if let Ok(value) = crate::credential_vault::decrypt_json(
        &store.workspace_id,
        &secret_purpose(connection_id),
        &ciphertext,
    ) {
        let plain = value
            .get("secret")
            .and_then(Value::as_str)
            .or_else(|| value.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        return Ok((!plain.is_empty()).then_some(plain));
    }
    let plain = crate::credential_vault::decrypt(
        &store.workspace_id,
        &secret_purpose(connection_id),
        &ciphertext,
    )?;
    Ok((!plain.trim().is_empty()).then_some(plain.trim().to_string()))
}

pub fn delete_usage_secret(store: &Store, connection_id: &str) -> Result<(), String> {
    let key = format!("agent_hub_secret:{connection_id}");
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM settings WHERE key=?1", params![key])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_connections(store: &Store) -> Result<Vec<AgentHubConnection>, String> {
    ensure_default_connections(store)?;
    let rows = {
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare(
                "SELECT id, kind, agent_type, display_name, binary_path, detected_version, account_label, host_connection_id, capabilities_json, config_json, enabled, visible_in_bar, sort_order, updated_at FROM agent_hub_connections ORDER BY sort_order ASC, id ASC",
            )
            .map_err(|e| e.to_string())?;
        let iter = stmt
            .query_map([], |r| {
                let id: String = r.get(0)?;
                let kind: String = r.get(1)?;
                let agent_type: String = r.get(2)?;
                let display_name: String = r.get(3)?;
                let binary_path: Option<String> = r.get(4)?;
                let detected_version: Option<String> = r.get(5)?;
                let account_label: Option<String> = r.get(6)?;
                let host_connection_id: Option<String> = r.get(7)?;
                let caps_raw: String = r.get(8)?;
                let config_raw: String = r.get(9)?;
                let enabled: bool = r.get::<_, i64>(10)? != 0;
                let visible_in_bar: bool = r.get::<_, i64>(11)? != 0;
                let sort_order: i64 = r.get(12)?;
                let updated_at: i64 = r.get(13)?;
                let capabilities = serde_json::from_str(&caps_raw)
                    .unwrap_or_else(|_| default_capabilities(&agent_type));
                let config = serde_json::from_str(&config_raw).unwrap_or_else(|_| json!({}));
                Ok(AgentHubConnection {
                    id,
                    kind,
                    agent_type,
                    display_name,
                    binary_path,
                    resolved_path: None,
                    detected_version,
                    account_label,
                    host_connection_id,
                    capabilities,
                    config,
                    enabled,
                    visible_in_bar,
                    has_secret: false,
                    sort_order,
                    updated_at,
                })
            })
            .map_err(|e| e.to_string())?;
        iter.collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?
    };

    let mut out = Vec::with_capacity(rows.len());
    for mut item in rows {
        item.has_secret = read_secret_flag(store, &item.id);
        if let Some(bin_name) = binary_name_for_agent(&item.agent_type) {
            item.resolved_path = resolve_binary(bin_name, item.binary_path.as_deref())
                .map(|p| p.to_string_lossy().to_string());
        }
        out.push(item);
    }
    Ok(out)
}

pub fn get_connection(store: &Store, id: &str) -> Result<AgentHubConnection, String> {
    list_connections(store)?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| format!("未找到连接：{id}"))
}

pub fn save_connection(
    store: &Store,
    input: AgentHubConnectionSaveInput,
) -> Result<AgentHubConnection, String> {
    ensure_default_connections(store)?;
    if let Some(secret) = input.secret.as_deref() {
        save_usage_secret(store, &input.id, secret)?;
    } else if input.clear_secret == Some(true) {
        delete_usage_secret(store, &input.id)?;
    }
    let current = get_connection(store, &input.id)?;
    let binary_path = match input.binary_path {
        Some(v) => {
            let trimmed = v.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        None => current.binary_path,
    };
    let host_connection_id = match input.host_connection_id {
        Some(v) => {
            let trimmed = v.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        None => current.host_connection_id,
    };
    let account_label = match input.account_label {
        Some(v) => {
            let trimmed = v.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_string())
        }
        None => current.account_label,
    };
    let enabled = input.enabled.unwrap_or(current.enabled);
    let visible_in_bar = input.visible_in_bar.unwrap_or(current.visible_in_bar);
    let config_json = serde_json::to_string(&input.config.unwrap_or(current.config))
        .unwrap_or_else(|_| "{}".into());
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_connections SET binary_path=?1, host_connection_id=?2, account_label=?3, enabled=?4, visible_in_bar=?5, config_json=?6, updated_at=?7 WHERE id=?8",
        params![
            binary_path,
            host_connection_id,
            account_label,
            enabled as i64,
            visible_in_bar as i64,
            config_json,
            now,
            input.id
        ],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_connection(store, &input.id)
}

pub fn update_connection_probe(
    store: &Store,
    id: &str,
    version: Option<&str>,
    account_label: Option<&str>,
    caps: Option<&AgentHubCapabilities>,
) -> Result<AgentHubConnection, String> {
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    if let Some(c) = caps {
        let caps_json = serde_json::to_string(c).unwrap_or_else(|_| "{}".into());
        conn.execute(
            "UPDATE agent_hub_connections SET detected_version=?1, account_label=COALESCE(?2, account_label), capabilities_json=?3, updated_at=?4 WHERE id=?5",
            params![version, account_label, caps_json, now, id],
        )
        .map_err(|e| e.to_string())?;
    } else {
        conn.execute(
            "UPDATE agent_hub_connections SET detected_version=?1, account_label=COALESCE(?2, account_label), updated_at=?3 WHERE id=?4",
            params![version, account_label, now, id],
        )
        .map_err(|e| e.to_string())?;
    }
    drop(conn);
    get_connection(store, id)
}

fn parse_workspace_roots(raw: &str, canonical_root: &str) -> Vec<String> {
    let mut parsed: Vec<String> = serde_json::from_str::<Vec<String>>(raw)
        .unwrap_or_default()
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    if parsed.is_empty() && !canonical_root.trim().is_empty() {
        parsed.push(canonical_root.to_string());
    }
    parsed
}

fn normalize_project_paths(paths: &[String]) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for raw in paths {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let canonical = std::fs::canonicalize(Path::new(trimmed))
            .map_err(|_| format!("项目目录不存在或无法访问：{trimmed}"))?;
        if !canonical.is_dir() {
            return Err(format!("所选路径不是文件夹：{trimmed}"));
        }
        let canonical_str = canonical.to_string_lossy().to_string();
        if !out.iter().any(|existing| existing == &canonical_str) {
            out.push(canonical_str);
        }
    }
    if out.is_empty() {
        return Err("请至少选择一个有效的本地文件夹".into());
    }
    Ok(out)
}

fn row_to_project(r: &rusqlite::Row<'_>) -> rusqlite::Result<AgentHubProject> {
    let canonical_root: String = r.get(2)?;
    let roots_raw: String = r.get(3)?;
    let roles_raw: String = r.get(6)?;
    Ok(AgentHubProject {
        id: r.get(0)?,
        name: r.get(1)?,
        workspace_roots: parse_workspace_roots(&roots_raw, &canonical_root),
        canonical_root,
        git_root: r.get(4)?,
        linked_project_id: r.get(5)?,
        default_roles: serde_json::from_str(&roles_raw).unwrap_or_else(|_| json!({})),
        pinned: r.get::<_, i64>(7)? != 0,
        pinned_at: r.get(8)?,
        archived: r.get::<_, i64>(9)? != 0,
        created_at: r.get(10)?,
        updated_at: r.get(11)?,
    })
}

pub fn list_projects_with_archived(
    store: &Store,
    include_archived: bool,
) -> Result<Vec<AgentHubProject>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let sql = if include_archived {
        "SELECT id, name, canonical_root, workspace_roots_json, git_root, linked_project_id, default_roles_json, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_projects ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC"
    } else {
        "SELECT id, name, canonical_root, workspace_roots_json, git_root, linked_project_id, default_roles_json, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_projects WHERE archived=0 ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC"
    };
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], row_to_project)
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

pub fn list_projects(store: &Store) -> Result<Vec<AgentHubProject>, String> {
    list_projects_with_archived(store, false)
}

pub fn get_project(store: &Store, id: &str) -> Result<AgentHubProject, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.query_row(
        "SELECT id, name, canonical_root, workspace_roots_json, git_root, linked_project_id, default_roles_json, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_projects WHERE id=?1",
        params![id],
        row_to_project,
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "项目不存在".into())
}

pub fn pin_project(store: &Store, id: &str, pinned: bool) -> Result<AgentHubProject, String> {
    let pinned_at = pinned.then(now_ms);
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let updated = conn
        .execute(
            "UPDATE agent_hub_projects SET pinned=?1, pinned_at=?2 WHERE id=?3",
            params![pinned as i64, pinned_at, id],
        )
        .map_err(|e| e.to_string())?;
    drop(conn);
    if updated == 0 {
        return Err("项目不存在".into());
    }
    get_project(store, id)
}

pub fn archive_project(store: &Store, id: &str, archived: bool) -> Result<(), String> {
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let updated = conn
        .execute(
            "UPDATE agent_hub_projects SET archived=?1, updated_at=?2 WHERE id=?3",
            params![archived as i64, now, id],
        )
        .map_err(|e| e.to_string())?;
    if updated == 0 {
        return Err("项目不存在".into());
    }
    Ok(())
}

pub fn delete_project(store: &Store, id: &str) -> Result<(), String> {
    let conv_ids: Vec<String> = {
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id FROM agent_hub_conversations WHERE project_id=?1")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![id], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        drop(stmt);
        let deleted = conn
            .execute("DELETE FROM agent_hub_projects WHERE id=?1", params![id])
            .map_err(|e| e.to_string())?;
        if deleted == 0 {
            return Err("项目不存在".into());
        }
        rows
    };
    let att_base = store.root.join("attachments").join("agent-hub");
    for cid in conv_ids {
        let dir = att_base.join(cid);
        if dir.exists() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
    Ok(())
}

pub fn save_project(
    store: &Store,
    id: Option<&str>,
    paths: &[String],
    name: Option<&str>,
    linked_project_id: Option<&str>,
) -> Result<AgentHubProject, String> {
    let normalized = normalize_project_paths(paths)?;
    let canonical_str = normalized[0].clone();
    let canonical_path = Path::new(&canonical_str);
    let default_name = canonical_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("未命名项目");
    let display_name = name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(default_name)
        .to_string();
    let roots_json = serde_json::to_string(&normalized).map_err(|e| e.to_string())?;
    let git_root = find_git_root(canonical_path);
    let now = now_ms();

    let project_id = if let Some(existing_id) = id.map(str::trim).filter(|s| !s.is_empty()) {
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let updated = conn
            .execute(
                "UPDATE agent_hub_projects SET name=?1, canonical_root=?2, workspace_roots_json=?3, git_root=?4, linked_project_id=COALESCE(?5, linked_project_id), updated_at=?6 WHERE id=?7",
                params![
                    display_name,
                    canonical_str,
                    roots_json,
                    git_root,
                    linked_project_id,
                    now,
                    existing_id
                ],
            )
            .map_err(|e| e.to_string())?;
        drop(conn);
        if updated == 0 {
            return Err("项目不存在".into());
        }
        existing_id.to_string()
    } else {
        let new_id = Uuid::now_v7().to_string();
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO agent_hub_projects (id, name, canonical_root, workspace_roots_json, git_root, linked_project_id, default_roles_json, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, '{}', ?7, ?7)",
            params![
                new_id,
                display_name,
                canonical_str,
                roots_json,
                git_root,
                linked_project_id,
                now
            ],
        )
        .map_err(|e| e.to_string())?;
        drop(conn);
        new_id
    };

    get_project(store, &project_id)
}

pub fn upsert_project(
    store: &Store,
    raw_path: &str,
    name: Option<&str>,
    linked_project_id: Option<&str>,
) -> Result<AgentHubProject, String> {
    let normalized = normalize_project_paths(&[raw_path.to_string()])?;
    let canonical_str = normalized[0].clone();
    let existing = list_projects(store)?
        .into_iter()
        .find(|p| p.canonical_root == canonical_str);
    if let Some(proj) = existing {
        let mut merged_paths = proj.workspace_roots;
        if !merged_paths.iter().any(|p| p == &canonical_str) {
            merged_paths.insert(0, canonical_str);
        }
        let next_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(&proj.name);
        save_project(
            store,
            Some(&proj.id),
            &merged_paths,
            Some(next_name),
            linked_project_id,
        )
    } else {
        save_project(store, None, &normalized, name, linked_project_id)
    }
}

pub fn list_conversations(
    store: &Store,
    project_id: Option<&str>,
    include_archived: bool,
) -> Result<Vec<AgentHubConversation>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let sql = match (project_id.is_some(), include_archived) {
        (true, true) => "SELECT id, project_id, workspace_path, title, status, mode, permission_mode, objective, pinned_constraints_json, accepted_plan_md, accepted_plan_version, active_connection_id, active_model_id, active_effort, active_fast_mode, exec_connection_id, exec_model_id, exec_effort, exec_fast_mode, auto_handoff, next_seq, revision, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_conversations WHERE project_id=?1 ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC",
        (true, false) => "SELECT id, project_id, workspace_path, title, status, mode, permission_mode, objective, pinned_constraints_json, accepted_plan_md, accepted_plan_version, active_connection_id, active_model_id, active_effort, active_fast_mode, exec_connection_id, exec_model_id, exec_effort, exec_fast_mode, auto_handoff, next_seq, revision, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_conversations WHERE project_id=?1 AND archived=0 ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC",
        (false, true) => "SELECT id, project_id, workspace_path, title, status, mode, permission_mode, objective, pinned_constraints_json, accepted_plan_md, accepted_plan_version, active_connection_id, active_model_id, active_effort, active_fast_mode, exec_connection_id, exec_model_id, exec_effort, exec_fast_mode, auto_handoff, next_seq, revision, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_conversations ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC",
        (false, false) => "SELECT id, project_id, workspace_path, title, status, mode, permission_mode, objective, pinned_constraints_json, accepted_plan_md, accepted_plan_version, active_connection_id, active_model_id, active_effort, active_fast_mode, exec_connection_id, exec_model_id, exec_effort, exec_fast_mode, auto_handoff, next_seq, revision, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_conversations WHERE archived=0 ORDER BY pinned DESC, COALESCE(pinned_at, 0) DESC, updated_at DESC",
    };
    let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
    let mapper = |r: &rusqlite::Row<'_>| -> rusqlite::Result<AgentHubConversation> {
        let constraints_raw: String = r.get(8)?;
        Ok(AgentHubConversation {
            id: r.get(0)?,
            project_id: r.get(1)?,
            workspace_path: r.get(2)?,
            title: r.get(3)?,
            status: r.get(4)?,
            mode: r.get(5)?,
            permission_mode: r.get(6)?,
            objective: r.get(7)?,
            pinned_constraints: serde_json::from_str(&constraints_raw).unwrap_or_default(),
            accepted_plan_md: r.get(9)?,
            accepted_plan_version: r.get(10)?,
            active_connection_id: r.get(11)?,
            active_model_id: r.get(12)?,
            active_effort: r.get(13)?,
            active_fast_mode: r.get::<_, i64>(14)? != 0,
            exec_connection_id: r.get(15)?,
            exec_model_id: r.get(16)?,
            exec_effort: r.get(17)?,
            exec_fast_mode: r.get::<_, i64>(18)? != 0,
            auto_handoff: r.get::<_, i64>(19)? != 0,
            next_seq: r.get(20)?,
            revision: r.get(21)?,
            pinned: r.get::<_, i64>(22)? != 0,
            pinned_at: r.get(23)?,
            archived: r.get::<_, i64>(24)? != 0,
            created_at: r.get(25)?,
            updated_at: r.get(26)?,
        })
    };
    let rows = if let Some(pid) = project_id {
        stmt.query_map(params![pid], mapper)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
    } else {
        stmt.query_map([], mapper)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
    }
    .map_err(|e| e.to_string())?;
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
pub fn create_conversation(
    store: &Store,
    project_id: &str,
    title: &str,
    objective: Option<&str>,
    mode: Option<&str>,
    connection_id: Option<&str>,
    model_id: Option<&str>,
    effort: Option<&str>,
    fast_mode: Option<bool>,
    exec_connection_id: Option<&str>,
    exec_model_id: Option<&str>,
    exec_effort: Option<&str>,
    exec_fast_mode: Option<bool>,
    auto_handoff: Option<bool>,
) -> Result<AgentHubConversation, String> {
    let project = get_project(store, project_id).map_err(|_| "关联项目不存在".to_string())?;
    let id = Uuid::now_v7().to_string();
    let now = now_ms();
    let title = if title.trim().is_empty() {
        "新共享会话"
    } else {
        title.trim()
    };
    let mode = mode.unwrap_or("direct");
    let objective = objective.unwrap_or("").trim();
    let default_perm_mode = read_usage_preferences(store).default_permission_mode;
    let fast_flag = i64::from(fast_mode.unwrap_or(false));
    let exec_fast_flag = i64::from(exec_fast_mode.unwrap_or(false));
    let auto_handoff_flag = i64::from(auto_handoff.unwrap_or(false));
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO agent_hub_conversations (id, project_id, workspace_path, title, status, mode, permission_mode, objective, pinned_constraints_json, accepted_plan_version, active_connection_id, active_model_id, active_effort, active_fast_mode, exec_connection_id, exec_model_id, exec_effort, exec_fast_mode, auto_handoff, next_seq, revision, archived, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, 'ready', ?5, ?6, ?7, '[]', 0, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 1, 1, 0, ?17, ?17)",
        params![
            id,
            project.id,
            project.canonical_root,
            title,
            mode,
            default_perm_mode,
            objective,
            connection_id,
            model_id,
            effort,
            fast_flag,
            exec_connection_id,
            exec_model_id,
            exec_effort,
            exec_fast_flag,
            auto_handoff_flag,
            now
        ],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_conversation(store, &id)
}

pub fn get_conversation(store: &Store, id: &str) -> Result<AgentHubConversation, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.query_row(
        "SELECT id, project_id, workspace_path, title, status, mode, permission_mode, objective, pinned_constraints_json, accepted_plan_md, accepted_plan_version, active_connection_id, active_model_id, active_effort, active_fast_mode, exec_connection_id, exec_model_id, exec_effort, exec_fast_mode, auto_handoff, next_seq, revision, pinned, pinned_at, archived, created_at, updated_at FROM agent_hub_conversations WHERE id=?1",
        params![id],
        |r| {
            let constraints_raw: String = r.get(8)?;
            Ok(AgentHubConversation {
                id: r.get(0)?,
                project_id: r.get(1)?,
                workspace_path: r.get(2)?,
                title: r.get(3)?,
                status: r.get(4)?,
                mode: r.get(5)?,
                permission_mode: r.get(6)?,
                objective: r.get(7)?,
                pinned_constraints: serde_json::from_str(&constraints_raw).unwrap_or_default(),
                accepted_plan_md: r.get(9)?,
                accepted_plan_version: r.get(10)?,
                active_connection_id: r.get(11)?,
                active_model_id: r.get(12)?,
                active_effort: r.get(13)?,
                active_fast_mode: r.get::<_, i64>(14)? != 0,
                exec_connection_id: r.get(15)?,
                exec_model_id: r.get(16)?,
                exec_effort: r.get(17)?,
                exec_fast_mode: r.get::<_, i64>(18)? != 0,
                auto_handoff: r.get::<_, i64>(19)? != 0,
                next_seq: r.get(20)?,
                revision: r.get(21)?,
                pinned: r.get::<_, i64>(22)? != 0,
                pinned_at: r.get(23)?,
                archived: r.get::<_, i64>(24)? != 0,
                created_at: r.get(25)?,
                updated_at: r.get(26)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())?
    .ok_or_else(|| "共享会话不存在".to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn update_conversation_selection(
    store: &Store,
    id: &str,
    mode: Option<&str>,
    permission_mode: Option<&str>,
    connection_id: Option<&str>,
    model_id: Option<&str>,
    effort: Option<&str>,
    fast_mode: Option<bool>,
) -> Result<(), String> {
    let current = get_conversation(store, id)?;
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET mode=?1, permission_mode=?2, active_connection_id=?3, active_model_id=?4, active_effort=?5, active_fast_mode=?6, revision=revision+1, updated_at=?7 WHERE id=?8",
        params![
            mode.unwrap_or(&current.mode),
            permission_mode.unwrap_or(&current.permission_mode),
            connection_id.or(current.active_connection_id.as_deref()),
            model_id.or(current.active_model_id.as_deref()),
            effort.or(current.active_effort.as_deref()),
            fast_mode.unwrap_or(current.active_fast_mode) as i64,
            now,
            id,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn update_conversation_collab(
    store: &Store,
    id: &str,
    mode: Option<&str>,
    exec_connection_id: Option<&str>,
    exec_model_id: Option<&str>,
    exec_effort: Option<&str>,
    exec_fast_mode: Option<bool>,
    auto_handoff: Option<bool>,
) -> Result<AgentHubConversation, String> {
    let current = get_conversation(store, id)?;
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET mode=?1, exec_connection_id=?2, exec_model_id=?3, exec_effort=?4, exec_fast_mode=?5, auto_handoff=?6, revision=revision+1, updated_at=?7 WHERE id=?8",
        params![
            mode.unwrap_or(&current.mode),
            exec_connection_id.or(current.exec_connection_id.as_deref()),
            exec_model_id.or(current.exec_model_id.as_deref()),
            exec_effort.or(current.exec_effort.as_deref()),
            exec_fast_mode.unwrap_or(current.exec_fast_mode) as i64,
            auto_handoff.unwrap_or(current.auto_handoff) as i64,
            now,
            id,
        ],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_conversation(store, id)
}

pub fn set_conversation_status(store: &Store, id: &str, status: &str) -> Result<(), String> {
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET status=?1, revision=revision+1, updated_at=?2 WHERE id=?3",
        params![status, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn pin_constraint(
    store: &Store,
    conversation_id: &str,
    text: &str,
    source_msg_id: Option<&str>,
) -> Result<AgentHubConversation, String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err("约束内容不能为空".into());
    }
    let mut conv = get_conversation(store, conversation_id)?;
    conv.pinned_constraints.push(AgentHubConstraint {
        id: Uuid::now_v7().to_string(),
        text: trimmed.to_string(),
        source_msg_id: source_msg_id.map(str::to_string),
        created_at: now_ms(),
    });
    let json_str = serde_json::to_string(&conv.pinned_constraints).map_err(|e| e.to_string())?;
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET pinned_constraints_json=?1, revision=revision+1, updated_at=?2 WHERE id=?3",
        params![json_str, now, conversation_id],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_conversation(store, conversation_id)
}

pub fn unpin_constraint(
    store: &Store,
    conversation_id: &str,
    constraint_id: &str,
) -> Result<AgentHubConversation, String> {
    let mut conv = get_conversation(store, conversation_id)?;
    conv.pinned_constraints.retain(|c| c.id != constraint_id);
    let json_str = serde_json::to_string(&conv.pinned_constraints).map_err(|e| e.to_string())?;
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET pinned_constraints_json=?1, revision=revision+1, updated_at=?2 WHERE id=?3",
        params![json_str, now, conversation_id],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_conversation(store, conversation_id)
}

pub fn approve_plan(
    store: &Store,
    conversation_id: &str,
    plan_md: &str,
) -> Result<AgentHubConversation, String> {
    let conv = get_conversation(store, conversation_id)?;
    let next_version = conv.accepted_plan_version + 1;
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET accepted_plan_md=?1, accepted_plan_version=?2, status='ready', revision=revision+1, updated_at=?3 WHERE id=?4",
        params![plan_md.trim(), next_version, now, conversation_id],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_conversation(store, conversation_id)
}

pub fn archive_conversation(store: &Store, id: &str, archived: bool) -> Result<(), String> {
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET archived=?1, revision=revision+1, updated_at=?2 WHERE id=?3",
        params![archived as i64, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn rename_conversation(store: &Store, id: &str, title: &str) -> Result<(), String> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err("会话标题不能为空".into());
    }
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_conversations SET title=?1, revision=revision+1, updated_at=?2 WHERE id=?3",
        params![trimmed, now, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn pin_conversation(
    store: &Store,
    id: &str,
    pinned: bool,
) -> Result<AgentHubConversation, String> {
    let pinned_at = pinned.then(now_ms);
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let updated = conn
        .execute(
            "UPDATE agent_hub_conversations SET pinned=?1, pinned_at=?2, revision=revision+1 WHERE id=?3",
            params![pinned as i64, pinned_at, id],
        )
        .map_err(|e| e.to_string())?;
    drop(conn);
    if updated == 0 {
        return Err("共享会话不存在".into());
    }
    get_conversation(store, id)
}

pub fn move_conversation_to_project(
    store: &Store,
    id: &str,
    target_project_id: &str,
) -> Result<AgentHubConversation, String> {
    let target = get_project(store, target_project_id)?;
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let updated = conn
        .execute(
            "UPDATE agent_hub_conversations SET project_id=?1, workspace_path=?2, revision=revision+1, updated_at=?3 WHERE id=?4",
            params![target.id, target.canonical_root, now, id],
        )
        .map_err(|e| e.to_string())?;
    drop(conn);
    if updated == 0 {
        return Err("共享会话不存在".into());
    }
    get_conversation(store, id)
}

pub fn delete_conversation(store: &Store, id: &str) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let deleted = conn
        .execute("DELETE FROM agent_hub_conversations WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    drop(conn);
    if deleted == 0 {
        return Err("共享会话不存在".into());
    }
    let dir = store.root.join("attachments").join("agent-hub").join(id);
    if dir.exists() {
        let _ = std::fs::remove_dir_all(dir);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn append_message(
    store: &Store,
    conversation_id: &str,
    role: &str,
    connection_id: Option<&str>,
    agent_type: Option<&str>,
    run_id: Option<&str>,
    content: &str,
    message_kind: &str,
    metadata: Value,
) -> Result<AgentHubMessage, String> {
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let seq: i64 = tx
        .query_row(
            "SELECT next_seq FROM agent_hub_conversations WHERE id=?1",
            params![conversation_id],
            |r| r.get(0),
        )
        .map_err(|_| "共享会话不存在".to_string())?;
    let id = Uuid::now_v7().to_string();
    let now = now_ms();
    let meta_json = serde_json::to_string(&metadata).unwrap_or_else(|_| "{}".into());
    tx.execute(
        "INSERT INTO agent_hub_messages (id, conversation_id, seq, role, connection_id, agent_type, run_id, content, message_kind, metadata_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![id, conversation_id, seq, role, connection_id, agent_type, run_id, content, message_kind, meta_json, now],
    )
    .map_err(|e| e.to_string())?;
    // 首条用户消息自动填充默认目标
    if role == "user" {
        tx.execute(
            "UPDATE agent_hub_conversations SET next_seq=next_seq+1, objective=CASE WHEN objective='' THEN ?1 ELSE objective END, revision=revision+1, updated_at=?2 WHERE id=?3",
            params![content.trim(), now, conversation_id],
        )
        .map_err(|e| e.to_string())?;
    } else {
        tx.execute(
            "UPDATE agent_hub_conversations SET next_seq=next_seq+1, revision=revision+1, updated_at=?1 WHERE id=?2",
            params![now, conversation_id],
        )
        .map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(AgentHubMessage {
        id,
        conversation_id: conversation_id.to_string(),
        seq,
        role: role.to_string(),
        connection_id: connection_id.map(str::to_string),
        agent_type: agent_type.map(str::to_string),
        run_id: run_id.map(str::to_string),
        content: content.to_string(),
        message_kind: message_kind.to_string(),
        metadata,
        created_at: now,
    })
}

pub fn append_event(
    store: &Store,
    conversation_id: &str,
    run_id: Option<&str>,
    native_dedup_key: Option<&str>,
    event_type: &str,
    payload: Value,
) -> Result<Option<AgentHubEvent>, String> {
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    if let Some(key) = native_dedup_key {
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_hub_events WHERE conversation_id=?1 AND native_dedup_key=?2)",
                params![conversation_id, key],
                |r| r.get(0),
            )
            .unwrap_or(false);
        if exists {
            return Ok(None);
        }
    }
    let seq: i64 = tx
        .query_row(
            "SELECT next_seq FROM agent_hub_conversations WHERE id=?1",
            params![conversation_id],
            |r| r.get(0),
        )
        .map_err(|_| "共享会话不存在".to_string())?;
    let id = Uuid::now_v7().to_string();
    let now = now_ms();
    let payload_json = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    tx.execute(
        "INSERT INTO agent_hub_events (id, conversation_id, run_id, seq, native_dedup_key, event_type, payload_json, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![id, conversation_id, run_id, seq, native_dedup_key, event_type, payload_json, now],
    )
    .map_err(|e| e.to_string())?;
    tx.execute(
        "UPDATE agent_hub_conversations SET next_seq=next_seq+1, updated_at=?1 WHERE id=?2",
        params![now, conversation_id],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(Some(AgentHubEvent {
        id,
        conversation_id: conversation_id.to_string(),
        run_id: run_id.map(str::to_string),
        seq,
        native_dedup_key: native_dedup_key.map(str::to_string),
        event_type: event_type.to_string(),
        payload,
        created_at: now,
    }))
}

/// 侧栏只读最后一条消息和同轮提问，避免逐个加载完整会话、思考过程和 Git 快照。
pub fn latest_prompt_source(store: &Store, id: &str) -> Result<Option<PromptSource>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let latest = conn
        .prepare_cached(
            "SELECT id, content, run_id, seq FROM (
                SELECT id, content, run_id, seq, role FROM agent_hub_messages
                WHERE conversation_id=?1 ORDER BY seq DESC LIMIT 1
             ) WHERE role='assistant'",
        )
        .and_then(|mut stmt| {
            stmt.query_row([id], |row| {
                let source = PromptSource {
                    id: row.get(0)?,
                    content: row.get(1)?,
                    tool_payloads: Vec::new(),
                };
                Ok((source, row.get::<_, Option<String>>(2)?, row.get::<_, i64>(3)?))
            })
            .optional()
        })
        .map_err(|e| e.to_string())?;
    let Some((mut source, run_id, seq)) = latest else {
        return Ok(None);
    };
    if let Some(run_id) = run_id {
        let mut stmt = conn
            .prepare_cached(
                "SELECT payload_json FROM agent_hub_events
                 WHERE conversation_id=?1 AND run_id=?2 AND seq<?3
                   AND seq>COALESCE((SELECT MAX(seq) FROM agent_hub_messages
                                    WHERE conversation_id=?1 AND seq<?3), 0)
                   AND event_type IN ('tool.started','tool.updated','tool.completed','tool.failed')
                   AND instr(payload_json, '\"questions\"')>0 ORDER BY seq",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![id, run_id, seq], |row| row.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        for row in rows {
            if let Ok(payload) = serde_json::from_str(&row.map_err(|e| e.to_string())?) {
                source.tool_payloads.push(payload);
            }
        }
    }
    Ok(Some(source))
}

pub fn list_messages(store: &Store, conversation_id: &str) -> Result<Vec<AgentHubMessage>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, conversation_id, seq, role, connection_id, agent_type, run_id, content, message_kind, metadata_json, created_at FROM agent_hub_messages WHERE conversation_id=?1 ORDER BY seq ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![conversation_id], |r| {
            let meta_raw: String = r.get(9)?;
            Ok(AgentHubMessage {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                seq: r.get(2)?,
                role: r.get(3)?,
                connection_id: r.get(4)?,
                agent_type: r.get(5)?,
                run_id: r.get(6)?,
                content: r.get(7)?,
                message_kind: r.get(8)?,
                metadata: serde_json::from_str(&meta_raw).unwrap_or_else(|_| json!({})),
                created_at: r.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

pub fn get_active_binding(
    store: &Store,
    conversation_id: &str,
    connection_id: &str,
    workspace_path: &str,
) -> Result<Option<AgentHubNativeBinding>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.query_row(
        "SELECT id, conversation_id, connection_id, workspace_path, generation, native_session_id, status, accepted_seq, acknowledged_seq, model_id, last_seen_at FROM agent_hub_native_bindings WHERE conversation_id=?1 AND connection_id=?2 AND workspace_path=?3 AND status='active' ORDER BY generation DESC LIMIT 1",
        params![conversation_id, connection_id, workspace_path],
        |r| {
            Ok(AgentHubNativeBinding {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                connection_id: r.get(2)?,
                workspace_path: r.get(3)?,
                generation: r.get(4)?,
                native_session_id: r.get(5)?,
                status: r.get(6)?,
                accepted_seq: r.get(7)?,
                acknowledged_seq: r.get(8)?,
                model_id: r.get(9)?,
                last_seen_at: r.get(10)?,
            })
        },
    )
    .optional()
    .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
pub fn upsert_native_binding(
    store: &Store,
    conversation_id: &str,
    connection_id: &str,
    workspace_path: &str,
    native_session_id: &str,
    model_id: Option<&str>,
    accepted_seq: i64,
    acknowledged_seq: i64,
) -> Result<AgentHubNativeBinding, String> {
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let existing: Option<(String, i64, String)> = conn
        .query_row(
            "SELECT id, generation, native_session_id FROM agent_hub_native_bindings WHERE conversation_id=?1 AND connection_id=?2 AND workspace_path=?3 AND status='active' ORDER BY generation DESC LIMIT 1",
            params![conversation_id, connection_id, workspace_path],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if let Some((id, generation, old_sid)) = existing {
        if old_sid == native_session_id {
            conn.execute(
                "UPDATE agent_hub_native_bindings SET accepted_seq=MAX(accepted_seq,?1), acknowledged_seq=MAX(acknowledged_seq,?2), model_id=COALESCE(?3,model_id), last_seen_at=?4 WHERE id=?5",
                params![accepted_seq, acknowledged_seq, model_id, now, id],
            )
            .map_err(|e| e.to_string())?;
            drop(conn);
            return get_active_binding(store, conversation_id, connection_id, workspace_path)?
                .ok_or_else(|| "更新原生绑定失败".into());
        }
        // 原生 session ID 变化时，将旧绑定归档并递增 generation
        conn.execute(
            "UPDATE agent_hub_native_bindings SET status='superseded', last_seen_at=?1 WHERE id=?2",
            params![now, id],
        )
        .map_err(|e| e.to_string())?;
        let new_id = Uuid::now_v7().to_string();
        conn.execute(
            "INSERT INTO agent_hub_native_bindings (id, conversation_id, connection_id, workspace_path, generation, native_session_id, status, accepted_seq, acknowledged_seq, model_id, last_seen_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7, ?8, ?9, ?10)",
            params![new_id, conversation_id, connection_id, workspace_path, generation + 1, native_session_id, accepted_seq, acknowledged_seq, model_id, now],
        )
        .map_err(|e| e.to_string())?;
        drop(conn);
        return get_active_binding(store, conversation_id, connection_id, workspace_path)?
            .ok_or_else(|| "创建新原生绑定失败".into());
    }
    let id = Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO agent_hub_native_bindings (id, conversation_id, connection_id, workspace_path, generation, native_session_id, status, accepted_seq, acknowledged_seq, model_id, last_seen_at) VALUES (?1, ?2, ?3, ?4, 1, ?5, 'active', ?6, ?7, ?8, ?9)",
        params![id, conversation_id, connection_id, workspace_path, native_session_id, accepted_seq, acknowledged_seq, model_id, now],
    )
    .map_err(|e| e.to_string())?;
    drop(conn);
    get_active_binding(store, conversation_id, connection_id, workspace_path)?
        .ok_or_else(|| "保存原生绑定失败".into())
}

pub fn supersede_active_bindings(store: &Store, conversation_id: &str) -> Result<usize, String> {
    let now = now_ms();
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_native_bindings SET status='superseded', last_seen_at=?1 WHERE conversation_id=?2 AND status='active'",
        params![now, conversation_id],
    )
    .map_err(|e| e.to_string())
}

pub fn list_bindings(
    store: &Store,
    conversation_id: &str,
) -> Result<Vec<AgentHubNativeBinding>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, conversation_id, connection_id, workspace_path, generation, native_session_id, status, accepted_seq, acknowledged_seq, model_id, last_seen_at FROM agent_hub_native_bindings WHERE conversation_id=?1 ORDER BY last_seen_at DESC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![conversation_id], |r| {
            Ok(AgentHubNativeBinding {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                connection_id: r.get(2)?,
                workspace_path: r.get(3)?,
                generation: r.get(4)?,
                native_session_id: r.get(5)?,
                status: r.get(6)?,
                accepted_seq: r.get(7)?,
                acknowledged_seq: r.get(8)?,
                model_id: r.get(9)?,
                last_seen_at: r.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

#[allow(clippy::too_many_arguments)]
pub fn create_run(
    store: &Store,
    id: &str,
    conversation_id: &str,
    binding_id: Option<&str>,
    connection_id: &str,
    agent_type: &str,
    dispatch_key: &str,
    stage: &str,
    requested_model: Option<&str>,
    effort: Option<&str>,
    fast_mode: bool,
    handoff_json: Option<&Value>,
    git_head: Option<&str>,
    diff_stat: Option<&str>,
) -> Result<(), String> {
    let now = now_ms();
    let handoff_str = handoff_json.and_then(|v| serde_json::to_string(v).ok());
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO agent_hub_runs (id, conversation_id, binding_id, connection_id, agent_type, dispatch_key, stage, status, requested_model, effort, fast_mode, handoff_json, git_head, diff_stat, started_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'starting', ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![id, conversation_id, binding_id, connection_id, agent_type, dispatch_key, stage, requested_model, effort, fast_mode as i64, handoff_str, git_head, diff_stat, now],
    )
    .map_err(|e| {
        if e.to_string().contains("UNIQUE") {
            "重复的发送请求（已防重放）".to_string()
        } else {
            e.to_string()
        }
    })?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn finish_run(
    store: &Store,
    run_id: &str,
    status: &str,
    binding_id: Option<&str>,
    native_turn_id: Option<&str>,
    actual_model: Option<&str>,
    usage_json: Option<&Value>,
    error_code: Option<&str>,
    error_message: Option<&str>,
) -> Result<(), String> {
    let now = now_ms();
    let usage_str = usage_json.and_then(|v| serde_json::to_string(v).ok());
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_runs SET status=?1, binding_id=COALESCE(?2,binding_id), native_turn_id=COALESCE(?3,native_turn_id), actual_model=COALESCE(?4,actual_model), usage_json=COALESCE(?5,usage_json), error_code=?6, error_message=?7, ended_at=?8 WHERE id=?9",
        params![status, binding_id, native_turn_id, actual_model, usage_str, error_code, error_message, now, run_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn update_run_status(store: &Store, run_id: &str, status: &str) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "UPDATE agent_hub_runs SET status=?1 WHERE id=?2",
        params![status, run_id],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_runs(store: &Store, conversation_id: &str) -> Result<Vec<AgentHubRun>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, conversation_id, binding_id, connection_id, agent_type, native_turn_id, dispatch_key, stage, status, requested_model, actual_model, effort, fast_mode, handoff_json, git_head, diff_stat, usage_json, error_code, error_message, started_at, ended_at FROM agent_hub_runs WHERE conversation_id=?1 ORDER BY started_at DESC LIMIT 100",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![conversation_id], |r| {
            let handoff_raw: Option<String> = r.get(13)?;
            let usage_raw: Option<String> = r.get(16)?;
            Ok(AgentHubRun {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                binding_id: r.get(2)?,
                connection_id: r.get(3)?,
                agent_type: r.get(4)?,
                native_turn_id: r.get(5)?,
                dispatch_key: r.get(6)?,
                stage: r.get(7)?,
                status: r.get(8)?,
                requested_model: r.get(9)?,
                actual_model: r.get(10)?,
                effort: r.get(11)?,
                fast_mode: r.get::<_, i64>(12)? != 0,
                handoff: handoff_raw.and_then(|s| serde_json::from_str(&s).ok()),
                git_head: r.get(14)?,
                diff_stat: r.get(15)?,
                usage: usage_raw.and_then(|s| serde_json::from_str(&s).ok()),
                error_code: r.get(17)?,
                error_message: r.get(18)?,
                started_at: r.get(19)?,
                ended_at: r.get(20)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

pub fn list_events(store: &Store, conversation_id: &str) -> Result<Vec<AgentHubEvent>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, conversation_id, run_id, seq, native_dedup_key, event_type, payload_json, created_at FROM agent_hub_events WHERE conversation_id=?1 ORDER BY seq ASC LIMIT 500",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map(params![conversation_id], |r| {
            let payload_raw: String = r.get(6)?;
            Ok(AgentHubEvent {
                id: r.get(0)?,
                conversation_id: r.get(1)?,
                run_id: r.get(2)?,
                seq: r.get(3)?,
                native_dedup_key: r.get(4)?,
                event_type: r.get(5)?,
                payload: serde_json::from_str(&payload_raw).unwrap_or_else(|_| json!({})),
                created_at: r.get(7)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

pub fn upsert_usage_snapshot(
    store: &Store,
    snapshot: &AgentHubUsageSnapshot,
) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO agent_hub_usage_snapshots (id, connection_id, account_key, metric_kind, window_key, window_label, value, unit, direction, reset_at, source_kind, confidence, status, observed_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) ON CONFLICT(connection_id, account_key, metric_kind, window_key) DO UPDATE SET window_label=excluded.window_label, value=excluded.value, unit=excluded.unit, direction=excluded.direction, reset_at=excluded.reset_at, source_kind=excluded.source_kind, confidence=excluded.confidence, status=excluded.status, observed_at=excluded.observed_at",
        params![
            snapshot.id,
            snapshot.connection_id,
            snapshot.account_key,
            snapshot.metric_kind,
            snapshot.window_key,
            snapshot.window_label,
            snapshot.value,
            snapshot.unit,
            snapshot.direction,
            snapshot.reset_at,
            snapshot.source_kind,
            snapshot.confidence,
            snapshot.status,
            snapshot.observed_at,
        ],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn list_usage_snapshots(store: &Store) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(
            "SELECT id, connection_id, account_key, metric_kind, window_key, window_label, value, unit, direction, reset_at, source_kind, confidence, status, observed_at FROM agent_hub_usage_snapshots ORDER BY connection_id ASC, window_key ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok(AgentHubUsageSnapshot {
                id: r.get(0)?,
                connection_id: r.get(1)?,
                account_key: r.get(2)?,
                metric_kind: r.get(3)?,
                window_key: r.get(4)?,
                window_label: r.get(5)?,
                value: r.get(6)?,
                unit: r.get(7)?,
                direction: r.get(8)?,
                reset_at: r.get(9)?,
                source_kind: r.get(10)?,
                confidence: r.get(11)?,
                status: r.get(12)?,
                observed_at: r.get(13)?,
            })
        })
        .map_err(|e| e.to_string())?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| e.to_string())?;
    Ok(rows)
}

pub fn sum_today_cost(store: &Store, connection_id: &str) -> f64 {
    let start_of_day = chrono::Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|dt| dt.and_local_timezone(chrono::Local).single())
        .map(|dt| dt.timestamp_millis())
        .unwrap_or(0);
    let conn = match store.conn.lock() {
        Ok(c) => c,
        Err(_) => return 0.0,
    };
    let mut stmt = match conn.prepare(
        "SELECT usage_json FROM agent_hub_runs WHERE connection_id=?1 AND started_at>=?2 AND usage_json IS NOT NULL",
    ) {
        Ok(s) => s,
        Err(_) => return 0.0,
    };
    let iter = match stmt.query_map(params![connection_id, start_of_day], |r| {
        r.get::<_, String>(0)
    }) {
        Ok(i) => i,
        Err(_) => return 0.0,
    };
    let mut total = 0.0;
    for raw in iter.flatten() {
        if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if let Some(cost) = v
                .get("totalCostUsd")
                .or_else(|| v.get("costUsd"))
                .and_then(Value::as_f64)
            {
                total += cost;
            }
        }
    }
    total
}

const USAGE_PREFS_KEY: &str = "agent_hub_usage_preferences";

fn normalize_auto_refresh_minutes(minutes: u32) -> u32 {
    match minutes {
        0 | 5 | 15 | 30 | 60 => minutes,
        _ => 15,
    }
}

fn normalize_opt_string(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn normalize_permission_mode(raw: &str) -> String {
    match raw.trim() {
        "acceptEdits" => "acceptEdits".to_string(),
        "bypassPermissions" => "bypassPermissions".to_string(),
        "plan" => "plan".to_string(),
        _ => "default".to_string(),
    }
}

fn normalize_usage_preferences(mut prefs: AgentHubUsagePreferences) -> AgentHubUsagePreferences {
    prefs.auto_refresh_minutes = normalize_auto_refresh_minutes(prefs.auto_refresh_minutes);
    prefs.default_permission_mode = normalize_permission_mode(&prefs.default_permission_mode);
    prefs.default_connection_id = normalize_opt_string(prefs.default_connection_id);
    prefs.default_model_id = normalize_opt_string(prefs.default_model_id);
    prefs.default_effort = normalize_opt_string(prefs.default_effort);
    if prefs.default_connection_id.is_none() || prefs.default_model_id.is_none() {
        prefs.default_fast_mode = false;
    }
    prefs.default_exec_connection_id = normalize_opt_string(prefs.default_exec_connection_id);
    prefs.default_exec_model_id = normalize_opt_string(prefs.default_exec_model_id);
    prefs.default_exec_effort = normalize_opt_string(prefs.default_exec_effort);
    if prefs.default_exec_connection_id.is_none() || prefs.default_exec_model_id.is_none() {
        prefs.default_exec_fast_mode = false;
    }
    prefs
}

pub fn read_usage_preferences(store: &Store) -> AgentHubUsagePreferences {
    let raw: Option<String> = store
        .conn
        .lock()
        .ok()
        .and_then(|c| {
            c.query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![USAGE_PREFS_KEY],
                |r| r.get(0),
            )
            .ok()
        });
    let prefs: AgentHubUsagePreferences = raw
        .as_deref()
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    normalize_usage_preferences(prefs)
}

pub fn save_usage_preferences(
    store: &Store,
    prefs: AgentHubUsagePreferences,
) -> Result<AgentHubUsagePreferences, String> {
    let prefs = normalize_usage_preferences(prefs);
    let json_str = serde_json::to_string(&prefs).map_err(|e| e.to_string())?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![USAGE_PREFS_KEY, json_str],
    )
    .map_err(|e| e.to_string())?;
    Ok(prefs)
}

const MODELS_CACHE_KEY: &str = "agent_hub_models_cache";

pub fn read_models_cache(store: &Store) -> Vec<AgentHubModel> {
    let raw: Option<String> = store
        .conn
        .lock()
        .ok()
        .and_then(|c| {
            c.query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![MODELS_CACHE_KEY],
                |r| r.get(0),
            )
            .ok()
        });
    raw.as_deref()
        .and_then(|s| serde_json::from_str::<Vec<AgentHubModel>>(s).ok())
        .unwrap_or_default()
}

pub fn save_models_cache(store: &Store, models: &[AgentHubModel]) -> Result<(), String> {
    let json_str = serde_json::to_string(models).map_err(|e| e.to_string())?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![MODELS_CACHE_KEY, json_str],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}
