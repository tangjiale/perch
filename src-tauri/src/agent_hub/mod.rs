pub mod context;
pub mod engines;
pub mod path_probe;
pub mod runtime;
pub mod store;
pub mod types;

#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

use crate::AppState;

use self::context::{capture_git_snapshot, mask_secrets};
use self::engines::{acp, codex, stream_json, EngineCallbacks, EngineTurnRequest};
use self::path_probe::{binary_name_for_agent, probe_version, resolve_binary};
pub use self::runtime::{ActiveRunHandle, AgentHubManager};
use self::types::*;

fn emit_stream<R: tauri::Runtime>(app: &AppHandle<R>, event: AgentHubStreamEvent) {
    let _ = app.emit("agent-hub-event", event);
}

#[tauri::command]
pub fn agent_hub_projects_list(
    state: State<AppState>,
    include_archived: Option<bool>,
) -> Result<Vec<AgentHubProject>, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::list_projects_with_archived(&guard, include_archived.unwrap_or(false))
}

#[tauri::command]
pub fn agent_hub_project_pin(
    state: State<AppState>,
    id: String,
    pinned: bool,
) -> Result<AgentHubProject, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::pin_project(&guard, &id, pinned)
}

#[tauri::command]
pub fn agent_hub_project_archive(
    state: State<AppState>,
    id: String,
    archived: bool,
) -> Result<(), String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::archive_project(&guard, &id, archived)
}

#[tauri::command]
pub fn agent_hub_project_delete(
    state: State<AppState>,
    manager: State<AgentHubManager>,
    id: String,
) -> Result<(), String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    let convs = store::list_conversations(&guard, Some(&id), true)?;
    for conv in &convs {
        if manager.active_run_id_for_conversation(&conv.id).is_some() {
            return Err(format!("项目下会话「{}」正在运行，请先停止后再删除", conv.title));
        }
    }
    store::delete_project(&guard, &id)
}

#[tauri::command]
pub fn agent_hub_project_upsert(
    state: State<AppState>,
    id: Option<String>,
    path: Option<String>,
    paths: Option<Vec<String>>,
    name: Option<String>,
    linked_project_id: Option<String>,
) -> Result<AgentHubProject, String> {
    let resolved_paths: Vec<String> = match paths {
        Some(list) if list.iter().any(|s| !s.trim().is_empty()) => list,
        _ => path
            .into_iter()
            .filter(|s| !s.trim().is_empty())
            .collect(),
    };
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::save_project(
        &guard,
        id.as_deref(),
        &resolved_paths,
        name.as_deref(),
        linked_project_id.as_deref(),
    )
}

#[tauri::command]
pub fn agent_hub_conversations_list(
    state: State<AppState>,
    project_id: Option<String>,
    include_archived: Option<bool>,
) -> Result<Vec<AgentHubConversation>, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::list_conversations(
        &guard,
        project_id.as_deref(),
        include_archived.unwrap_or(false),
    )
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn agent_hub_conversation_create(
    state: State<AppState>,
    project_id: String,
    title: String,
    objective: Option<String>,
    mode: Option<String>,
    connection_id: Option<String>,
    model_id: Option<String>,
    effort: Option<String>,
    fast_mode: Option<bool>,
    exec_connection_id: Option<String>,
    exec_model_id: Option<String>,
    exec_effort: Option<String>,
    exec_fast_mode: Option<bool>,
    auto_handoff: Option<bool>,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::create_conversation(
        &guard,
        &project_id,
        &title,
        objective.as_deref(),
        mode.as_deref(),
        connection_id.as_deref(),
        model_id.as_deref(),
        effort.as_deref(),
        fast_mode,
        exec_connection_id.as_deref(),
        exec_model_id.as_deref(),
        exec_effort.as_deref(),
        exec_fast_mode,
        auto_handoff,
    )
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub fn agent_hub_conversation_collab_save(
    state: State<AppState>,
    id: String,
    mode: Option<String>,
    exec_connection_id: Option<String>,
    exec_model_id: Option<String>,
    exec_effort: Option<String>,
    exec_fast_mode: Option<bool>,
    auto_handoff: Option<bool>,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::update_conversation_collab(
        &guard,
        &id,
        mode.as_deref(),
        exec_connection_id.as_deref(),
        exec_model_id.as_deref(),
        exec_effort.as_deref(),
        exec_fast_mode,
        auto_handoff,
    )
}

#[tauri::command]
pub fn agent_hub_conversation_get(
    state: State<AppState>,
    manager: State<AgentHubManager>,
    id: String,
) -> Result<AgentHubConversationDetail, String> {
    let (conversation, project, messages, bindings, runs, events, live) = {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        let conversation = store::get_conversation(&guard, &id)?;
        let project = store::list_projects(&guard)?
            .into_iter()
            .find(|p| p.id == conversation.project_id)
            .ok_or_else(|| "关联项目不存在".to_string())?;
        let messages = store::list_messages(&guard, &id)?;
        let bindings = store::list_bindings(&guard, &id)?;
        let runs = store::list_runs(&guard, &id)?;
        let events = store::list_events(&guard, &id)?;
        (conversation, project, messages, bindings, runs, events, manager.live_snapshot(&id))
    };
    let git = capture_git_snapshot(&PathBuf::from(&conversation.workspace_path));
    let (active_run_id, live_seq, live_text) = live;
    Ok(AgentHubConversationDetail {
        conversation,
        project,
        messages,
        bindings,
        runs,
        events,
        git,
        active_run_id,
        live_seq,
        live_text: mask_secrets(&live_text),
    })
}

#[tauri::command]
pub fn agent_hub_conversation_pin_constraint(
    state: State<AppState>,
    conversation_id: String,
    text: String,
    source_msg_id: Option<String>,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::pin_constraint(&guard, &conversation_id, &text, source_msg_id.as_deref())
}

#[tauri::command]
pub fn agent_hub_conversation_unpin_constraint(
    state: State<AppState>,
    conversation_id: String,
    constraint_id: String,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::unpin_constraint(&guard, &conversation_id, &constraint_id)
}

#[tauri::command]
pub fn agent_hub_conversation_archive(
    state: State<AppState>,
    id: String,
    archived: bool,
) -> Result<(), String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::archive_conversation(&guard, &id, archived)
}

#[tauri::command]
pub fn agent_hub_conversation_rename(
    state: State<AppState>,
    id: String,
    title: String,
) -> Result<(), String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::rename_conversation(&guard, &id, &title)
}

#[tauri::command]
pub fn agent_hub_conversation_pin(
    state: State<AppState>,
    id: String,
    pinned: bool,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::pin_conversation(&guard, &id, pinned)
}

#[tauri::command]
pub fn agent_hub_conversation_move(
    state: State<AppState>,
    id: String,
    target_project_id: String,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::move_conversation_to_project(&guard, &id, &target_project_id)
}

#[tauri::command]
pub fn agent_hub_conversation_delete(
    state: State<AppState>,
    manager: State<AgentHubManager>,
    id: String,
) -> Result<(), String> {
    if manager.active_run_id_for_conversation(&id).is_some() {
        return Err("当前会话正在运行，请先停止后再删除".into());
    }
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::delete_conversation(&guard, &id)
}

#[tauri::command]
pub fn agent_hub_approve_plan(
    state: State<AppState>,
    conversation_id: String,
    plan_md: String,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    let conv = store::approve_plan(&guard, &conversation_id, &plan_md)?;
    let _ = store::append_event(
        &guard,
        &conversation_id,
        None,
        None,
        "plan.approved",
        json!({ "version": conv.accepted_plan_version }),
    );
    Ok(conv)
}

#[tauri::command]
pub fn agent_hub_connections_list(
    state: State<AppState>,
) -> Result<Vec<AgentHubConnection>, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::list_connections(&guard)
}

#[tauri::command]
pub fn agent_hub_connection_save(
    app: AppHandle,
    state: State<AppState>,
    input: AgentHubConnectionSaveInput,
) -> Result<AgentHubConnection, String> {
    let (saved, ctx) = {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        let s = store::save_connection(&guard, input)?;
        (s, (guard.workspace_id.clone(), guard.generation.clone()))
    };
    let _ = app.emit("agent-hub-connections-updated", &saved);
    let app_bg = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = refresh_models_internal(&app_bg, Some(ctx)).await;
    });
    Ok(saved)
}

#[tauri::command]
pub async fn agent_hub_probe(
    app: AppHandle,
    id: String,
) -> Result<AgentHubProbeResult, String> {
    let conn = {
        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        store::get_connection(&guard, &id)?
    };
    if conn.kind == "usage_only" {
        return Ok(AgentHubProbeResult {
            connection: conn,
            models: Vec::new(),
            ok: true,
            message: "仅用量提供方无需 CLI 探测".into(),
        });
    }
    let Some(bin_name) = binary_name_for_agent(&conn.agent_type) else {
        return Ok(AgentHubProbeResult {
            connection: conn,
            models: Vec::new(),
            ok: false,
            message: "未知 CLI 类型".into(),
        });
    };
    let override_path = conn.binary_path.clone();
    let agent_type = conn.agent_type.clone();
    let cid = conn.id.clone();

    let (resolved, version, models, account_label, usage_snaps) =
        tokio::task::spawn_blocking(move || {
            let Some(bin) = resolve_binary(bin_name, override_path.as_deref()) else {
                return (None, None, Vec::new(), None, Vec::new());
            };
            let ver = probe_version(&bin);
            let mut models = Vec::new();
            let mut account_label = None;
            let mut usage_snaps = Vec::new();
            match agent_type.as_str() {
                "codex" => {
                    if let Ok(data) = codex::probe_codex_rpc(&bin, &cid) {
                        models = data.models;
                        account_label = data.plan_type.as_deref().map(|p| {
                            format!(
                                "{} ({})",
                                data.account_email.as_deref().unwrap_or("默认账号"),
                                p
                            )
                        }).or(data.account_email);
                        usage_snaps = data.usage;
                    }
                }
                "claude" => {
                    models = stream_json::default_claude_models(&cid);
                }
                "grok" => {
                    models = stream_json::list_grok_models(&bin, &cid);
                    if let Ok((label, snaps)) = stream_json::probe_grok_usage(&bin, &cid) {
                        account_label = label;
                        usage_snaps = snaps;
                    }
                }
                "opencode" | "dsh" | "antigravity" => {
                    models = acp::list_models_for_acp_agent(&bin, &cid, &agent_type);
                    if agent_type == "antigravity" {
                        usage_snaps = acp::probe_agy_usage(&bin, &cid);
                    }
                }
                _ => {}
            }
            (Some(bin), ver, models, account_label, usage_snaps)
        })
        .await
        .map_err(|e| e.to_string())?;

    let (updated, merged_models) = {
        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        if usage_snaps.iter().any(|s| s.value.is_some()) {
            let _ = guard.conn.lock().ok().and_then(|c| {
                c.execute(
                    "DELETE FROM agent_hub_usage_snapshots WHERE connection_id=?1",
                    rusqlite::params![id],
                )
                .ok()
            });
        }
        for snap in &usage_snaps {
            let _ = store::upsert_usage_snapshot(&guard, snap);
        }
        let upd = store::update_connection_probe(
            &guard,
            &id,
            version.as_deref(),
            account_label.as_deref(),
            None,
        )?;
        let merged = if !models.is_empty() {
            let mut cached = store::read_models_cache(&guard);
            cached.retain(|m| m.connection_id != id);
            cached.extend(models.iter().cloned());
            sort_models_by_agent_order(&mut cached);
            let _ = store::save_models_cache(&guard, &cached);
            Some(cached)
        } else {
            None
        };
        (upd, merged)
    };
    if let Some(ref cached) = merged_models {
        let _ = app.emit("agent-hub-models-updated", cached);
    }
    let ok = resolved.is_some();
    let message = if ok {
        format!(
            "已连接：{}{}（发现 {} 个模型）",
            updated.display_name,
            updated
                .detected_version
                .as_deref()
                .map(|v| format!(" · {v}"))
                .unwrap_or_default(),
            models.len()
        )
    } else {
        format!("未在本机找到 {bin_name}，请在设置中手动指定路径")
    };
    Ok(AgentHubProbeResult {
        connection: updated,
        models,
        ok,
        message,
    })
}

async fn fetch_glm_coding_plan_models(
    connection_id: &str,
    host: &str,
    api_key: &str,
    site: &str,
) -> Vec<AgentHubModel> {
    let urls = if site == "zai" {
        [
            "https://api.z.ai/api/coding/paas/v4/models",
            "https://api.z.ai/api/paas/v4/models",
        ]
    } else {
        [
            "https://open.bigmodel.cn/api/coding/paas/v4/models",
            "https://open.bigmodel.cn/api/paas/v4/models",
        ]
    };
    if let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
    {
        for url in urls {
            if let Ok(resp) = client.get(url).bearer_auth(api_key).send().await {
                if resp.status().is_success() {
                    if let Ok(body) = resp.json::<Value>().await {
                        let parsed = acp::parse_glm_models_json(connection_id, host, &body);
                        if !parsed.is_empty() {
                            return parsed;
                        }
                    }
                }
            }
        }
    }
    acp::default_glm_coding_models(connection_id, host)
}

async fn fetch_deepseek_models(
    connection_id: &str,
    agent_type: &str,
    provider_label: &str,
    api_key: &str,
    fallback_desc: &str,
) -> Vec<AgentHubModel> {
    if let Ok(client) = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
    {
        if let Ok(resp) = client
            .get("https://api.deepseek.com/models")
            .bearer_auth(api_key)
            .send()
            .await
        {
            if resp.status().is_success() {
                if let Ok(body) = resp.json::<Value>().await {
                    let parsed = acp::parse_deepseek_models_json(
                        connection_id,
                        agent_type,
                        provider_label,
                        &body,
                    );
                    if !parsed.is_empty() {
                        return parsed;
                    }
                }
            }
        }
    }
    acp::default_deepseek_models(connection_id, agent_type, provider_label, fallback_desc)
}

static MODELS_REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);
static MODELS_SESSION_WARMED: AtomicBool = AtomicBool::new(false);

fn sort_models_by_agent_order(models: &mut [AgentHubModel]) {
    models.sort_by_key(|m| match m.agent_type.as_str() {
        "codex" => 0,
        "claude" => 1,
        "antigravity" => 2,
        "grok" => 3,
        "opencode" => 4,
        "dsh" => 5,
        "glm_coding_plan" => 6,
        "deepseek_api" => 7,
        _ => 99,
    });
}

async fn refresh_models_internal(
    app: &AppHandle,
    expected_ctx: Option<(String, PathBuf)>,
) -> Result<Vec<AgentHubModel>, String> {
    if MODELS_REFRESH_IN_FLIGHT
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        return Ok(store::read_models_cache(&guard));
    }
    let result = async {
        let (conn_with_secrets, deepseek_key, has_enabled_conn) = {
            let state = app.state::<AppState>();
            let guard = state.store.lock().map_err(|e| e.to_string())?;
            if let Some((ref ws, ref gen)) = expected_ctx {
                if guard.workspace_id != *ws || guard.generation != *gen {
                    return Ok(Vec::new());
                }
            }
            let connections = store::list_connections(&guard)?;
            let enabled_count = connections.iter().filter(|c| c.enabled).count();
            let ds_key = connections
                .iter()
                .find(|c| c.agent_type == "deepseek_api")
                .and_then(|c| store::read_usage_secret(&guard, &c.id).unwrap_or(None))
                .or_else(|| {
                    std::env::var("DEEPSEEK_API_KEY")
                        .ok()
                        .filter(|s| !s.trim().is_empty())
                });
            let list: Vec<(AgentHubConnection, Option<String>)> = connections
                .into_iter()
                .map(|c| {
                    let secret = if c.agent_type == "glm_coding_plan" {
                        store::read_usage_secret(&guard, &c.id).unwrap_or(None)
                    } else {
                        None
                    };
                    (c, secret)
                })
                .collect();
            (list, ds_key, enabled_count > 0)
        };
        let mut all = Vec::new();
        let mut handles = Vec::new();
        for (conn, secret) in conn_with_secrets {
            if !conn.enabled {
                continue;
            }
            if conn.agent_type == "glm_coding_plan" {
                let host = conn
                    .host_connection_id
                    .clone()
                    .unwrap_or_else(|| "claude".into());
                let cid = conn.id.clone();
                if let Some(key) = secret.filter(|s| !s.trim().is_empty()) {
                    let site = conn
                        .config
                        .get("site")
                        .and_then(Value::as_str)
                        .unwrap_or("bigmodel")
                        .to_string();
                    handles.push(tokio::spawn(async move {
                        fetch_glm_coding_plan_models(&cid, &host, &key, &site).await
                    }));
                } else {
                    all.extend(acp::default_glm_coding_models(&cid, &host));
                }
                continue;
            }
            if conn.agent_type == "deepseek_api" {
                let host = conn
                    .host_connection_id
                    .clone()
                    .unwrap_or_else(|| "dsh".into());
                let cid = conn.id.clone();
                let desc = format!("使用 DeepSeek 余额账户，经 {host} 执行");
                if let Some(key) = deepseek_key.clone().filter(|s| !s.trim().is_empty()) {
                    handles.push(tokio::spawn(async move {
                        fetch_deepseek_models(&cid, "deepseek_api", "DeepSeek API", &key, &desc)
                            .await
                    }));
                } else {
                    all.extend(acp::default_deepseek_models(
                        &cid,
                        "deepseek_api",
                        "DeepSeek API",
                        &desc,
                    ));
                }
                continue;
            }
            if conn.kind == "usage_only" {
                continue;
            }
            if conn.agent_type == "dsh" {
                if conn.resolved_path.is_some() {
                    let cid = conn.id.clone();
                    if let Some(key) = deepseek_key.clone().filter(|s| !s.trim().is_empty()) {
                        handles.push(tokio::spawn(async move {
                            fetch_deepseek_models(
                                &cid,
                                "dsh",
                                "DSH Harness",
                                &key,
                                "使用本机 DSH Harness 官方 DeepSeek 模型",
                            )
                            .await
                        }));
                    } else {
                        all.extend(acp::default_dsh_models(&cid));
                    }
                }
                continue;
            }
            let cid = conn.id.clone();
            let agent_type = conn.agent_type.clone();
            let resolved = conn.resolved_path.clone();
            handles.push(tokio::task::spawn_blocking(move || {
                let Some(path_str) = resolved else {
                    return Vec::new();
                };
                let bin = PathBuf::from(path_str);
                match agent_type.as_str() {
                    "codex" => codex::probe_codex_rpc(&bin, &cid)
                        .map(|d| d.models)
                        .unwrap_or_default(),
                    "claude" => stream_json::default_claude_models(&cid),
                    "grok" => stream_json::list_grok_models(&bin, &cid),
                    "opencode" | "dsh" | "antigravity" => {
                        acp::list_models_for_acp_agent(&bin, &cid, &agent_type)
                    }
                    _ => Vec::new(),
                }
            }));
        }
        for h in handles {
            if let Ok(list) = h.await {
                all.extend(list);
            }
        }
        sort_models_by_agent_order(&mut all);

        let should_persist = !all.is_empty() || !has_enabled_conn;
        if should_persist {
            let emitted = {
                let state = app.state::<AppState>();
                let guard = state.store.lock().map_err(|e| e.to_string())?;
                if let Some((ref ws, ref gen)) = expected_ctx {
                    if guard.workspace_id != *ws || guard.generation != *gen {
                        return Ok(all);
                    }
                }
                let _ = store::save_models_cache(&guard, &all);
                true
            };
            if emitted {
                MODELS_SESSION_WARMED.store(true, Ordering::SeqCst);
                let _ = app.emit("agent-hub-models-updated", &all);
            }
            return Ok(all);
        }

        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        Ok(store::read_models_cache(&guard))
    }
    .await;
    MODELS_REFRESH_IN_FLIGHT.store(false, Ordering::SeqCst);
    result
}

#[tauri::command]
pub async fn agent_hub_models_list(
    app: AppHandle,
    force_refresh: Option<bool>,
) -> Result<Vec<AgentHubModel>, String> {
    if force_refresh != Some(true) {
        let (mut cached, ctx) = {
            let state = app.state::<AppState>();
            let guard = state.store.lock().map_err(|e| e.to_string())?;
            (
                store::read_models_cache(&guard),
                (guard.workspace_id.clone(), guard.generation.clone()),
            )
        };
        if !cached.is_empty() {
            sort_models_by_agent_order(&mut cached);
            if !MODELS_SESSION_WARMED.load(Ordering::SeqCst)
                && !MODELS_REFRESH_IN_FLIGHT.load(Ordering::SeqCst)
            {
                let app_bg = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = refresh_models_internal(&app_bg, Some(ctx)).await;
                });
            }
            return Ok(cached);
        }
    }
    refresh_models_internal(&app, None).await
}

#[tauri::command]
pub fn agent_hub_usage_list(state: State<AppState>) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    store::list_usage_snapshots(&guard)
}

async fn fetch_glm_coding_plan_usage(
    connection_id: &str,
    api_key: &str,
    site: &str,
) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let url = if site == "zai" {
        "https://api.z.ai/api/monitor/usage/quota/limit"
    } else {
        "https://open.bigmodel.cn/api/monitor/usage/quota/limit"
    };
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "网络客户端初始化失败".to_string())?;
    // 官方 GLM Coding Plan quota 接口要求直接传原始 API Key，不加 Bearer 前缀。
    let resp = client
        .get(url)
        .header("Authorization", api_key)
        .send()
        .await
        .map_err(|_| "无法连接 GLM 额度接口，请检查网络".to_string())?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!("HTTP {} 鉴权失败，请检查 Key 或切换智谱 / Z.AI 站点", status.as_u16()));
    }
    if !status.is_success() {
        return Err(format!("GLM 额度接口返回 HTTP {}", status.as_u16()));
    }
    let body = resp
        .json::<Value>()
        .await
        .map_err(|_| "GLM 额度接口返回格式无法解析".to_string())?;
    if let Some(code) = body.get("code").and_then(Value::as_i64) {
        if code != 200 && code != 0 {
            let msg = body
                .get("msg")
                .and_then(Value::as_str)
                .unwrap_or("接口返回异常状态");
            return Err(format!("GLM 额度查询失败（{code}）：{msg}"));
        }
    }
    let snaps = acp::parse_glm_quota_json(connection_id, &body);
    if snaps.is_empty() {
        return Err("未在 GLM 响应中解析到 Coding Plan 额度窗口，请确认当前 Key 属于 Coding Plan".into());
    }
    Ok(snaps)
}

async fn fetch_opencode_go_usage(
    connection_id: &str,
    secret: &str,
) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let trimmed = secret.trim();
    if trimmed.is_empty() {
        return Err("请先配置 OpenCode Go API Key".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "网络客户端初始化失败".to_string())?;
    let mut req = client.get("https://opencode.ai/zen/go/v1/usage");
    if trimmed.contains('=')
        && (trimmed.contains("console_session") || trimmed.contains("__Host-"))
    {
        req = req.header("Cookie", trimmed);
    } else {
        req = req.bearer_auth(trimmed);
    }
    let resp = req
        .send()
        .await
        .map_err(|_| "无法连接 OpenCode Go 额度接口，请检查网络".to_string())?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!(
            "HTTP {} 鉴权失败，请检查 OpenCode Go API Key（可在 opencode.ai 控制台生成）",
            status.as_u16()
        ));
    }
    if !status.is_success() {
        return Err(format!("OpenCode Go 额度接口返回 HTTP {}", status.as_u16()));
    }
    let body = resp
        .json::<Value>()
        .await
        .map_err(|_| "OpenCode Go 额度接口返回格式无法解析".to_string())?;
    let snaps = acp::parse_opencode_go_usage_json(connection_id, &body);
    if snaps.is_empty() {
        return Err("未在 OpenCode Go 响应中解析到额度窗口".into());
    }
    Ok(snaps)
}

async fn fetch_deepseek_balance(api_key: &str) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "网络客户端初始化失败".to_string())?;
    let resp = client
        .get("https://api.deepseek.com/user/balance")
        .bearer_auth(api_key)
        .send()
        .await
        .map_err(|_| "无法连接 DeepSeek 余额接口，请检查网络".to_string())?;
    let status = resp.status();
    if status.as_u16() == 401 || status.as_u16() == 403 {
        return Err(format!("HTTP {} 鉴权失败，请检查 DeepSeek API Key", status.as_u16()));
    }
    if !status.is_success() {
        return Err(format!("DeepSeek 余额接口返回 HTTP {}", status.as_u16()));
    }
    let body = resp
        .json::<Value>()
        .await
        .map_err(|_| "DeepSeek 余额接口返回格式无法解析".to_string())?;
    let now = Utc::now().timestamp_millis();
    let snaps = body
        .get("balance_infos")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|info| {
                    let cur = info
                        .get("currency")
                        .and_then(Value::as_str)
                        .unwrap_or("CNY");
                    let val = info.get("total_balance").and_then(|v| {
                        v.as_str()
                            .and_then(|s| s.parse::<f64>().ok())
                            .or_else(|| v.as_f64())
                    });
                    AgentHubUsageSnapshot {
                        id: format!("deepseek_api:default:balance:{cur}"),
                        connection_id: "deepseek_api".into(),
                        account_key: "default".into(),
                        metric_kind: "balance".into(),
                        window_key: cur.into(),
                        window_label: format!("余额 ({cur})"),
                        value: val,
                        unit: if cur == "CNY" {
                            "¥".into()
                        } else {
                            "US$".into()
                        },
                        direction: "remaining".into(),
                        reset_at: None,
                        source_kind: "deepseek api".into(),
                        confidence: "official".into(),
                        status: if val.is_some() {
                            "fresh"
                        } else {
                            "unavailable"
                        }
                        .into(),
                        observed_at: now,
                    }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if snaps.is_empty() {
        return Err("DeepSeek 未返回余额信息".into());
    }
    Ok(snaps)
}

struct RefreshOutcome {
    connection_id: String,
    detected_version: Option<String>,
    account_label: Option<String>,
    snapshots: Vec<AgentHubUsageSnapshot>,
    clear_stale_weekly: bool,
    error: Option<String>,
}

static USAGE_REFRESH_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn agent_hub_usage_preferences(
    state: State<AppState>,
) -> Result<AgentHubUsagePreferences, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    Ok(store::read_usage_preferences(&guard))
}

#[tauri::command]
pub fn agent_hub_usage_preferences_save(
    app: AppHandle,
    state: State<AppState>,
    prefs: AgentHubUsagePreferences,
) -> Result<AgentHubUsagePreferences, String> {
    let saved = {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        store::save_usage_preferences(&guard, prefs)?
    };
    let _ = app.emit("agent-hub-usage-prefs-updated", &saved);
    Ok(saved)
}

async fn refresh_usage_internal(
    app: &AppHandle,
    connection_id: Option<String>,
    expected_generation: Option<(String, PathBuf)>,
) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    let (items, opencode_override) = {
        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        let connections = store::list_connections(&guard)?;
        let oc_override = connections
            .iter()
            .find(|c| c.agent_type == "opencode")
            .and_then(|c| c.binary_path.clone());
        let list: Vec<(AgentHubConnection, Option<String>, f64)> = connections
            .into_iter()
            .filter(|c| match connection_id.as_deref() {
                Some(id) => c.id == id,
                None => c.enabled,
            })
            .map(|c| {
                let secret = match c.agent_type.as_str() {
                    "deepseek_api" => store::read_usage_secret(&guard, &c.id)
                        .unwrap_or(None)
                        .or_else(|| {
                            std::env::var("DEEPSEEK_API_KEY")
                                .ok()
                                .filter(|s| !s.trim().is_empty())
                        }),
                    "glm_coding_plan" => store::read_usage_secret(&guard, &c.id).unwrap_or(None),
                    "opencode_go" => store::read_usage_secret(&guard, &c.id)
                        .unwrap_or(None)
                        .or_else(|| {
                            std::env::var("OPENCODE_API_KEY")
                                .ok()
                                .filter(|s| !s.trim().is_empty())
                        }),
                    _ => None,
                };
                let today_cost = if c.agent_type == "claude" {
                    store::sum_today_cost(&guard, &c.id)
                } else {
                    0.0
                };
                (c, secret, today_cost)
            })
            .collect();
        (list, oc_override)
    };

    // 并发探测所有连接的版本与只读用量，避免串行等待叠加超时。
    let mut handles = Vec::with_capacity(items.len());
    for (conn, secret, today_cost) in items {
        let oc_override = opencode_override.clone();
        handles.push(tokio::spawn(async move {
            let cid = conn.id.clone();
            let now = Utc::now().timestamp_millis();
            let resolved_bin = binary_name_for_agent(&conn.agent_type)
                .and_then(|n| resolve_binary(n, conn.binary_path.as_deref()));
            let need_ver = conn.detected_version.is_none() && resolved_bin.is_some();
            let probed_version = if need_ver {
                let bin_v = resolved_bin.clone().unwrap();
                tokio::task::spawn_blocking(move || probe_version(&bin_v))
                    .await
                    .ok()
                    .flatten()
            } else {
                None
            };

            let mut outcome = RefreshOutcome {
                connection_id: cid.clone(),
                detected_version: probed_version,
                account_label: None,
                snapshots: Vec::new(),
                clear_stale_weekly: false,
                error: None,
            };

            match conn.agent_type.as_str() {
                "codex" => {
                    if let Some(bin) = resolved_bin {
                        let cid2 = cid.clone();
                        if let Ok(Ok(data)) =
                            tokio::task::spawn_blocking(move || codex::probe_codex_rpc(&bin, &cid2))
                                .await
                        {
                            outcome.account_label = data
                                .plan_type
                                .as_deref()
                                .map(|p| {
                                    format!(
                                        "{} ({})",
                                        data.account_email.as_deref().unwrap_or("默认账号"),
                                        p
                                    )
                                })
                                .or(data.account_email);
                            if !data.usage.is_empty() {
                                outcome.snapshots = data.usage;
                            }
                        }
                    }
                    if outcome.snapshots.is_empty() {
                        outcome.snapshots.push(AgentHubUsageSnapshot {
                            id: format!("{cid}:default:quota_used_percent:primary"),
                            connection_id: cid,
                            account_key: "default".into(),
                            metric_kind: "quota_used_percent".into(),
                            window_key: "primary".into(),
                            window_label: "5h".into(),
                            value: None,
                            unit: "%".into(),
                            direction: "used".into(),
                            reset_at: None,
                            source_kind: "codex app-server".into(),
                            confidence: "unknown".into(),
                            status: "unavailable".into(),
                            observed_at: now,
                        });
                    }
                }
                "antigravity" => {
                    if let Some(bin) = resolved_bin {
                        let cid2 = cid.clone();
                        if let Ok(snaps) =
                            tokio::task::spawn_blocking(move || acp::probe_agy_usage(&bin, &cid2))
                                .await
                        {
                            outcome.snapshots = snaps;
                        }
                    }
                    if outcome.snapshots.is_empty() {
                        outcome.snapshots.push(AgentHubUsageSnapshot {
                            id: format!("{cid}:default:quota_used_percent:gemini-weekly"),
                            connection_id: cid,
                            account_key: "default".into(),
                            metric_kind: "quota_used_percent".into(),
                            window_key: "gemini-weekly".into(),
                            window_label: "Gemini 周".into(),
                            value: None,
                            unit: "%".into(),
                            direction: "used".into(),
                            reset_at: None,
                            source_kind: "agy usage".into(),
                            confidence: "unknown".into(),
                            status: "unavailable".into(),
                            observed_at: now,
                        });
                    }
                }
                "opencode" => {
                    outcome.clear_stale_weekly = true;
                    if let Some(bin) = resolved_bin {
                        let cid2 = cid.clone();
                        if let Ok(snaps) = tokio::task::spawn_blocking(move || {
                            acp::probe_opencode_stats(&bin, &cid2)
                        })
                        .await
                        {
                            outcome.snapshots = snaps;
                        }
                    }
                }
                "grok" => {
                    if let Some(bin) = resolved_bin {
                        let cid2 = cid.clone();
                        if let Ok(res) = tokio::task::spawn_blocking(move || {
                            stream_json::probe_grok_usage(&bin, &cid2)
                        })
                        .await
                        {
                            match res {
                                Ok((plan, snaps)) => {
                                    outcome.account_label = plan;
                                    outcome.snapshots = snaps;
                                    outcome.clear_stale_weekly = true;
                                }
                                Err(msg) => {
                                    outcome.error = Some(msg);
                                }
                            }
                        }
                    }
                    if outcome.snapshots.is_empty() {
                        outcome.snapshots.push(AgentHubUsageSnapshot {
                            id: format!("{cid}:default:quota_used_percent:weekly"),
                            connection_id: cid,
                            account_key: "default".into(),
                            metric_kind: "quota_used_percent".into(),
                            window_key: "weekly".into(),
                            window_label: "每周".into(),
                            value: None,
                            unit: "%".into(),
                            direction: "used".into(),
                            reset_at: None,
                            source_kind: "grok usage".into(),
                            confidence: "unknown".into(),
                            status: "unavailable".into(),
                            observed_at: now,
                        });
                    }
                }
                "dsh" => {
                    // DSH 执行器余额归属 DeepSeek API，不伪造独立周限额占位。
                    outcome.clear_stale_weekly = true;
                }
                "deepseek_api" => {
                    if let Some(key) = secret {
                        match fetch_deepseek_balance(&key).await {
                            Ok(snaps) => outcome.snapshots = snaps,
                            Err(msg) => {
                                outcome.error = Some(msg);
                                outcome.snapshots.push(AgentHubUsageSnapshot {
                                    id: "deepseek_api:default:balance:CNY".into(),
                                    connection_id: "deepseek_api".into(),
                                    account_key: "default".into(),
                                    metric_kind: "balance".into(),
                                    window_key: "CNY".into(),
                                    window_label: "余额".into(),
                                    value: None,
                                    unit: "¥".into(),
                                    direction: "remaining".into(),
                                    reset_at: None,
                                    source_kind: "deepseek api".into(),
                                    confidence: "unknown".into(),
                                    status: "error".into(),
                                    observed_at: now,
                                });
                            }
                        }
                    } else {
                        outcome.snapshots.push(AgentHubUsageSnapshot {
                            id: "deepseek_api:default:balance:CNY".into(),
                            connection_id: "deepseek_api".into(),
                            account_key: "default".into(),
                            metric_kind: "balance".into(),
                            window_key: "CNY".into(),
                            window_label: "余额".into(),
                            value: None,
                            unit: "¥".into(),
                            direction: "remaining".into(),
                            reset_at: None,
                            source_kind: "native".into(),
                            confidence: "unknown".into(),
                            status: "auth_required".into(),
                            observed_at: now,
                        });
                    }
                }
                "glm_coding_plan" => {
                    if let Some(key) = secret {
                        let site = conn
                            .config
                            .get("site")
                            .and_then(Value::as_str)
                            .unwrap_or("bigmodel");
                        match fetch_glm_coding_plan_usage(&cid, &key, site).await {
                            Ok(snaps) => outcome.snapshots = snaps,
                            Err(msg) => {
                                outcome.error = Some(msg);
                                outcome.snapshots.push(AgentHubUsageSnapshot {
                                    id: format!("{cid}:default:quota_used_percent:primary"),
                                    connection_id: cid,
                                    account_key: "default".into(),
                                    metric_kind: "quota_used_percent".into(),
                                    window_key: "primary".into(),
                                    window_label: "5h".into(),
                                    value: None,
                                    unit: "%".into(),
                                    direction: "used".into(),
                                    reset_at: None,
                                    source_kind: "glm quota api".into(),
                                    confidence: "unknown".into(),
                                    status: "error".into(),
                                    observed_at: now,
                                });
                            }
                        }
                    } else {
                        outcome.snapshots.push(AgentHubUsageSnapshot {
                            id: format!("{cid}:default:mcp_quota_percent:5h"),
                            connection_id: cid,
                            account_key: "default".into(),
                            metric_kind: "mcp_quota_percent".into(),
                            window_key: "5h".into(),
                            window_label: "5h / MCP".into(),
                            value: None,
                            unit: "%".into(),
                            direction: "used".into(),
                            reset_at: None,
                            source_kind: "native".into(),
                            confidence: "unknown".into(),
                            status: "auth_required".into(),
                            observed_at: now,
                        });
                    }
                }
                "opencode_go" => {
                    let mut cli_err: Option<String> = None;
                    let mut got_cli = false;
                    if let Some(oc_bin) = resolve_binary("opencode", oc_override.as_deref()) {
                        let cid2 = cid.clone();
                        match tokio::task::spawn_blocking(move || {
                            acp::probe_opencode_go_cli_usage(&oc_bin, &cid2)
                        })
                        .await
                        {
                            Ok(Ok((workspace_name, snaps))) => {
                                outcome.account_label = workspace_name;
                                outcome.snapshots = snaps;
                                outcome.clear_stale_weekly = true;
                                got_cli = true;
                            }
                            Ok(Err(msg)) => cli_err = Some(msg),
                            Err(_) => cli_err = Some("调用 opencode CLI 读取额度失败".into()),
                        }
                    }
                    if !got_cli {
                        if let Some(key) = secret {
                            match fetch_opencode_go_usage(&cid, &key).await {
                                Ok(snaps) => {
                                    outcome.snapshots = snaps;
                                    outcome.clear_stale_weekly = true;
                                }
                                Err(msg) => {
                                    outcome.error = Some(msg);
                                    outcome.snapshots.push(AgentHubUsageSnapshot {
                                        id: format!("{cid}:default:quota_used_percent:primary"),
                                        connection_id: cid,
                                        account_key: "default".into(),
                                        metric_kind: "quota_used_percent".into(),
                                        window_key: "primary".into(),
                                        window_label: "5h / 每周 / 每月".into(),
                                        value: None,
                                        unit: "%".into(),
                                        direction: "used".into(),
                                        reset_at: None,
                                        source_kind: "opencode go api".into(),
                                        confidence: "unknown".into(),
                                        status: "error".into(),
                                        observed_at: now,
                                    });
                                }
                            }
                        } else if let Some(msg) = cli_err {
                            outcome.error = Some(msg);
                            outcome.snapshots.push(AgentHubUsageSnapshot {
                                id: format!("{cid}:default:quota_used_percent:primary"),
                                connection_id: cid,
                                account_key: "default".into(),
                                metric_kind: "quota_used_percent".into(),
                                window_key: "primary".into(),
                                window_label: "5h / 每周 / 每月".into(),
                                value: None,
                                unit: "%".into(),
                                direction: "used".into(),
                                reset_at: None,
                                source_kind: "opencode api".into(),
                                confidence: "unknown".into(),
                                status: "unavailable".into(),
                                observed_at: now,
                            });
                        } else {
                            outcome.snapshots.push(AgentHubUsageSnapshot {
                                id: format!("{cid}:default:quota_used_percent:primary"),
                                connection_id: cid,
                                account_key: "default".into(),
                                metric_kind: "quota_used_percent".into(),
                                window_key: "primary".into(),
                                window_label: "5h / 每周 / 每月".into(),
                                value: None,
                                unit: "%".into(),
                                direction: "used".into(),
                                reset_at: None,
                                source_kind: "native".into(),
                                confidence: "unknown".into(),
                                status: "auth_required".into(),
                                observed_at: now,
                            });
                        }
                    }
                }
                "claude" => {
                    outcome.snapshots.push(AgentHubUsageSnapshot {
                        id: format!("{cid}:default:daily_spend:today"),
                        connection_id: cid,
                        account_key: "default".into(),
                        metric_kind: "daily_spend".into(),
                        window_key: "today".into(),
                        window_label: "今日".into(),
                        value: Some(today_cost),
                        unit: "US$".into(),
                        direction: "used".into(),
                        reset_at: None,
                        source_kind: "local-runs".into(),
                        confidence: "native_reported".into(),
                        status: "fresh".into(),
                        observed_at: now,
                    });
                }
                _ => {}
            }
            outcome
        }));
    }

    let mut outcomes = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(o) = h.await {
            outcomes.push(o);
        }
    }

    let mut single_error: Option<String> = None;
    let (latest, emit_update) = {
        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        if let Some((ref ws, ref gen)) = expected_generation {
            if guard.workspace_id != *ws || guard.generation != *gen {
                return Ok(Vec::new());
            }
        }
        for o in outcomes {
            if connection_id.is_some() && o.error.is_some() {
                single_error = o.error.clone();
            }
            if o.detected_version.is_some() || o.account_label.is_some() {
                let _ = store::update_connection_probe(
                    &guard,
                    &o.connection_id,
                    o.detected_version.as_deref(),
                    o.account_label.as_deref(),
                    None,
                );
            }
            let has_fresh_value = o.snapshots.iter().any(|s| s.value.is_some());
            if has_fresh_value {
                let _ = guard.conn.lock().ok().and_then(|c| {
                    c.execute(
                        "DELETE FROM agent_hub_usage_snapshots WHERE connection_id=?1",
                        rusqlite::params![o.connection_id],
                    )
                    .ok()
                });
            } else if o.clear_stale_weekly {
                let _ = guard.conn.lock().ok().and_then(|c| {
                    c.execute(
                        "DELETE FROM agent_hub_usage_snapshots WHERE connection_id=?1 AND value IS NULL",
                        rusqlite::params![o.connection_id],
                    )
                    .ok()
                });
            }
            for snap in &o.snapshots {
                let _ = store::upsert_usage_snapshot(&guard, snap);
            }
        }
        let snaps = store::list_usage_snapshots(&guard)?;
        (snaps, true)
    };
    if emit_update {
        let _ = app.emit("agent-hub-usage-updated", &latest);
    }
    if let Some(err) = single_error {
        return Err(err);
    }
    Ok(latest)
}

#[tauri::command]
pub async fn agent_hub_usage_refresh(
    app: AppHandle,
    connection_id: Option<String>,
) -> Result<Vec<AgentHubUsageSnapshot>, String> {
    refresh_usage_internal(&app, connection_id, None).await
}

/// 原生后台预热与定时刷新调度：启动即预热 PATH 与模型缓存，用量默认 15 分钟自动刷新（隐藏到托盘时不空转，回到前台超过 5 分钟补刷一次）。
pub fn start_usage_scheduler(app: AppHandle) {
    // 应用启动后立即异步预热登录 Shell PATH，避免首次打开设置或会话页阻塞。
    let app_warm = app.clone();
    tauri::async_runtime::spawn(async move {
        let _ = tokio::task::spawn_blocking(path_probe::discover_search_paths).await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let ctx = {
            let state = app_warm.state::<AppState>();
            let locked = state.store.lock();
            locked
                .ok()
                .map(|g| (g.workspace_id.clone(), g.generation.clone()))
        };
        if let Some(expected_ctx) = ctx {
            let _ = refresh_models_internal(&app_warm, Some(expected_ctx)).await;
        }
    });

    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(6)).await;
        let mut last_gen: Option<(String, PathBuf)> = None;
        let mut last_refresh: Option<std::time::Instant> = None;
        let mut was_visible = false;
        let mut interval = tokio::time::interval(Duration::from_secs(30));
        loop {
            interval.tick().await;
            let ctx = {
                let state = app.state::<AppState>();
                let locked = state.store.lock();
                match locked {
                    Ok(guard) => Some((
                        guard.workspace_id.clone(),
                        guard.generation.clone(),
                        store::read_usage_preferences(&guard),
                    )),
                    Err(_) => None,
                }
            };
            let Some((ws, gen, prefs)) = ctx else {
                continue;
            };
            if last_gen.as_ref().is_none_or(|(pws, pgen)| *pws != ws || *pgen != gen) {
                last_gen = Some((ws.clone(), gen.clone()));
                last_refresh = None;
                MODELS_SESSION_WARMED.store(false, Ordering::SeqCst);
            }
            let visible = app
                .get_webview_window("main")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            let due = if prefs.auto_refresh_minutes == 0 || !visible {
                false
            } else {
                let due_initial = last_refresh.is_none();
                let due_periodic = last_refresh.is_some_and(|t| {
                    t.elapsed() >= Duration::from_secs(u64::from(prefs.auto_refresh_minutes) * 60)
                });
                let due_resume = !was_visible
                    && visible
                    && last_refresh.is_some_and(|t| t.elapsed() >= Duration::from_secs(5 * 60));
                due_initial || due_periodic || due_resume
            };
            was_visible = visible;
            if !due {
                continue;
            }
            let app_models = app.clone();
            let model_ctx = (ws.clone(), gen.clone());
            tauri::async_runtime::spawn(async move {
                let _ = refresh_models_internal(&app_models, Some(model_ctx)).await;
            });
            if USAGE_REFRESH_IN_FLIGHT
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                .is_err()
            {
                continue;
            }
            let _ = refresh_usage_internal(&app, None, Some((ws, gen))).await;
            USAGE_REFRESH_IN_FLIGHT.store(false, Ordering::SeqCst);
            last_refresh = Some(std::time::Instant::now());
        }
    });
}

#[tauri::command]
pub fn agent_hub_active_count(manager: State<AgentHubManager>) -> usize {
    manager.active_run_count()
}

#[tauri::command]
pub fn agent_hub_cancel(manager: State<AgentHubManager>, run_id: String) -> Result<bool, String> {
    manager.cancel_run(&run_id)
}

#[tauri::command]
pub fn agent_hub_permission_respond(
    manager: State<AgentHubManager>,
    request_id: String,
    decision: String,
) -> Result<bool, String> {
    manager.respond_permission(&request_id, &decision)
}

const MAX_ATTACHMENT_BYTES: u64 = 20 * 1024 * 1024;

pub fn sanitize_attachment_filename(name: &str) -> String {
    let base = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("attachment.bin")
        .replace("..", "_");
    let cleaned: String = base
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(80)
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "attachment.bin".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn infer_mime_and_is_image(name: &str, hint: Option<&str>) -> (String, bool) {
    if let Some(h) = hint.map(str::trim).filter(|s| !s.is_empty() && s.contains('/')) {
        let lower = h.to_lowercase();
        let is_img = lower.starts_with("image/");
        return (lower, is_img);
    }
    let ext = name
        .rsplit('.')
        .next()
        .map(str::to_lowercase)
        .unwrap_or_default();
    match ext.as_str() {
        "png" => ("image/png".into(), true),
        "jpg" | "jpeg" => ("image/jpeg".into(), true),
        "webp" => ("image/webp".into(), true),
        "gif" => ("image/gif".into(), true),
        "bmp" => ("image/bmp".into(), true),
        "svg" => ("image/svg+xml".into(), true),
        "pdf" => ("application/pdf".into(), false),
        "md" | "markdown" => ("text/markdown".into(), false),
        "txt" | "log" => ("text/plain".into(), false),
        "json" => ("application/json".into(), false),
        "csv" => ("text/csv".into(), false),
        _ => ("application/octet-stream".into(), false),
    }
}

fn format_bytes_short(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{} KB", (bytes as f64 / 1024.0).round() as u64)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn format_attachments_prompt_block(attachments: &[AgentHubAttachment]) -> String {
    if attachments.is_empty() {
        return String::new();
    }
    let mut img_idx = 0usize;
    let mut file_idx = 0usize;
    let mut lines = vec!["[附带文件与图片]".to_string()];
    for att in attachments {
        let size_str = format_bytes_short(att.size);
        if att.is_image {
            img_idx += 1;
            lines.push(format!(
                "- [图片 #{img_idx}] {} ({}, {size_str}): {}",
                att.name, att.mime_type, att.path
            ));
        } else {
            file_idx += 1;
            lines.push(format!(
                "- [文件 #{file_idx}] {} ({}, {size_str}): {}",
                att.name, att.mime_type, att.path
            ));
        }
    }
    lines.join("\n")
}

#[tauri::command]
pub fn agent_hub_save_attachment(
    state: State<AppState>,
    conversation_id: String,
    file_name: String,
    mime_type: Option<String>,
    data_base64: Option<String>,
    source_path: Option<String>,
) -> Result<AgentHubAttachment, String> {
    use base64::{engine::general_purpose::STANDARD, Engine as _};
    let safe_conv = sanitize_attachment_filename(&conversation_id);
    let safe_name = sanitize_attachment_filename(&file_name);
    let (mime, is_image) = infer_mime_and_is_image(&safe_name, mime_type.as_deref());
    let id = Uuid::now_v7().to_string();

    let dir = {
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        guard
            .root
            .join("attachments")
            .join("agent-hub")
            .join(&safe_conv)
    };
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建附件目录：{e}"))?;
    let target = dir.join(format!("{id}-{safe_name}"));

    let size = if let Some(src_str) = source_path.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let src = PathBuf::from(src_str);
        let meta = std::fs::metadata(&src).map_err(|_| "所选文件不存在或无法读取".to_string())?;
        if !meta.is_file() {
            return Err("仅支持上传普通文件".into());
        }
        if meta.len() > MAX_ATTACHMENT_BYTES {
            return Err("单个附件大小不能超过 20 MB".into());
        }
        std::fs::copy(&src, &target).map_err(|e| format!("复制附件失败：{e}"))?;
        meta.len()
    } else if let Some(raw_b64) = data_base64.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        let b64 = raw_b64
            .split_once(";base64,")
            .map(|(_, rest)| rest)
            .unwrap_or(raw_b64);
        let bytes = STANDARD
            .decode(b64)
            .map_err(|_| "附件内容解码失败".to_string())?;
        if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
            return Err("单个附件大小不能超过 20 MB".into());
        }
        std::fs::write(&target, &bytes).map_err(|e| format!("写入附件失败：{e}"))?;
        bytes.len() as u64
    } else {
        return Err("缺少附件内容或文件路径".into());
    };

    let canonical = std::fs::canonicalize(&target).unwrap_or(target);
    Ok(AgentHubAttachment {
        id,
        name: safe_name,
        path: canonical.to_string_lossy().to_string(),
        mime_type: mime,
        size,
        is_image,
    })
}

#[tauri::command]
pub async fn agent_hub_send(
    app: AppHandle,
    input: AgentHubSendInput,
) -> Result<String, String> {
    start_turn(app, input, |_| Ok(()))
}

pub(crate) fn start_turn<R: tauri::Runtime>(
    app: AppHandle<R>,
    input: AgentHubSendInput,
    validate: impl Fn(&crate::storage::Store) -> Result<(), String>,
) -> Result<String, String> {
    let trimmed = input.content.trim();
    if trimmed.is_empty() && input.attachments.is_empty() {
        return Err("消息内容不能为空".into());
    }

    // 1. 解析连接（支持 GLM Coding Plan 委托给宿主承载工具）
    let (conv, project, effective_conn, existing_binding, history, requested_conn, valid_attachments) = {
        let state = app.state::<AppState>();
        let guard = state.store.lock().map_err(|e| e.to_string())?;
        validate(&guard)?;
        let conv = store::get_conversation(&guard, &input.conversation_id)?;
        let project = store::get_project(&guard, &conv.project_id)?;
        let requested_conn = store::get_connection(&guard, &input.connection_id)?;
        let effective_conn = if requested_conn.kind == "usage_only" {
            let host_id = requested_conn
                .host_connection_id
                .as_deref()
                .ok_or_else(|| format!("{} 未绑定承载执行工具，请先在设置中配置", requested_conn.display_name))?;
            store::get_connection(&guard, host_id)?
        } else {
            requested_conn.clone()
        };
        let existing_binding = store::get_active_binding(
            &guard,
            &conv.id,
            &effective_conn.id,
            &conv.workspace_path,
        )?;
        let history = store::list_messages(&guard, &conv.id)?;
        let att_root = guard.root.join("attachments").join("agent-hub");
        let att_root_canon = std::fs::canonicalize(&att_root).unwrap_or(att_root);
        let mut valid_atts = Vec::new();
        for att in &input.attachments {
            let p = PathBuf::from(&att.path);
            let canon = std::fs::canonicalize(&p)
                .map_err(|_| format!("附件不存在或已移除：{}", att.name))?;
            if !canon.starts_with(&att_root_canon) || !canon.is_file() {
                return Err(format!("非法附件路径：{}", att.name));
            }
            valid_atts.push(AgentHubAttachment {
                path: canon.to_string_lossy().to_string(),
                ..att.clone()
            });
        }
        (conv, project, effective_conn, existing_binding, history, requested_conn, valid_atts)
    };

    let binary_str = effective_conn
        .resolved_path
        .clone()
        .ok_or_else(|| format!("未在本机找到 {} CLI，请先安装或在设置中指定路径", effective_conn.display_name))?;
    let binary_path = PathBuf::from(&binary_str);
    let workspace_path = PathBuf::from(&conv.workspace_path);
    if !workspace_path.is_dir() {
        return Err("工作区目录不存在或无法访问".into());
    }
    let workspace_canon = std::fs::canonicalize(&workspace_path).unwrap_or_else(|_| workspace_path.clone());
    let mut additional_dirs: Vec<PathBuf> = Vec::new();
    for raw in &project.workspace_roots {
        let p = PathBuf::from(raw);
        if let Ok(canon) = std::fs::canonicalize(&p) {
            if canon.is_dir()
                && canon != workspace_canon
                && !additional_dirs.iter().any(|existing| existing == &canon)
            {
                additional_dirs.push(canon);
            }
        }
    }

    let mode = input.mode.as_deref().unwrap_or(&conv.mode).to_string();
    let stage = input
        .stage
        .clone()
        .unwrap_or_else(|| {
            if mode == "plan_only" || (mode == "plan_and_implement" && conv.accepted_plan_md.is_none()) {
                "planning".into()
            } else {
                "implementing".into()
            }
        });
    let perm_mode = input
        .permission_mode
        .as_deref()
        .unwrap_or(&conv.permission_mode)
        .to_string();

    let att_block = format_attachments_prompt_block(&valid_attachments);
    let dispatch_text = if trimmed.is_empty() {
        format!("请查看附带的文件或图片。\n\n{att_block}")
    } else if att_block.is_empty() {
        trimmed.to_string()
    } else {
        format!("{trimmed}\n\n{att_block}")
    };
    let stored_text = if trimmed.is_empty() {
        format!("（附带 {} 个附件）", valid_attachments.len())
    } else {
        trimmed.to_string()
    };
    let msg_meta = if valid_attachments.is_empty() {
        json!({})
    } else {
        json!({ "attachments": valid_attachments })
    };

    let git = capture_git_snapshot(&workspace_path);
    let envelope = context::build_dispatch_prompt(
        &conv.id,
        &conv.objective,
        &conv.pinned_constraints,
        conv.accepted_plan_md.as_deref(),
        conv.accepted_plan_version,
        &git,
        &additional_dirs,
        &history,
        &dispatch_text,
        &effective_conn.id,
        existing_binding.as_ref().map(|b| b.acknowledged_seq).unwrap_or(0),
        existing_binding.is_some(),
        &stage,
    );

    let run_id = Uuid::now_v7().to_string();
    let cancelled = Arc::new(AtomicBool::new(false));
    let pid = Arc::new(AtomicU32::new(0));
    let write_lock_key = if stage == "planning" {
        None
    } else {
        Some(workspace_path.clone())
    };
    let handle = ActiveRunHandle {
        run_id: run_id.clone(),
        conversation_id: conv.id.clone(),
        workspace_lock_key: write_lock_key,
        cancelled: cancelled.clone(),
        pid: pid.clone(),
    };

    // 2. 获取单写者锁
    {
        let manager = app.state::<AgentHubManager>();
        manager.try_register_run(handle)?;
    }

    // 3. 事务写入用户消息与运行记录
    let user_msg_seq = {
        let state = app.state::<AppState>();
        let guard = match state.store.lock() {
            Ok(g) => g,
            Err(e) => {
                app.state::<AgentHubManager>().release_run(&run_id);
                return Err(e.to_string());
            }
        };
        // Git 快照采集期间可能发生撤权、换工作空间或另一端发言。
        if let Err(e) = validate(&guard) {
            app.state::<AgentHubManager>().release_run(&run_id);
            return Err(e);
        }
        let msg = match store::append_message(
            &guard,
            &conv.id,
            "user",
            None,
            None,
            None,
            &stored_text,
            "text",
            msg_meta,
        ) {
            Ok(m) => m,
            Err(e) => {
                app.state::<AgentHubManager>().release_run(&run_id);
                return Err(e);
            }
        };
        if mode == "plan_and_implement" && stage == "implementing" {
            let _ = store::update_conversation_collab(
                &guard,
                &conv.id,
                Some(&mode),
                Some(&requested_conn.id),
                input.model_id.as_deref(),
                input.effort.as_deref(),
                input.fast_mode,
                None,
            );
        } else {
            let _ = store::update_conversation_selection(
                &guard,
                &conv.id,
                Some(&mode),
                Some(&perm_mode),
                Some(&requested_conn.id),
                input.model_id.as_deref(),
                input.effort.as_deref(),
                input.fast_mode,
            );
        }
        let _ = store::set_conversation_status(&guard, &conv.id, &stage);
        if let Err(e) = store::create_run(
            &guard,
            &run_id,
            &conv.id,
            existing_binding.as_ref().map(|b| b.id.as_str()),
            &effective_conn.id,
            &effective_conn.agent_type,
            &input.client_request_id,
            &stage,
            input.model_id.as_deref(),
            input.effort.as_deref(),
            input.fast_mode.unwrap_or(false),
            Some(&envelope.handoff_json),
            git.head.as_deref(),
            (!git.diff_stat.is_empty()).then_some(git.diff_stat.as_str()),
        ) {
            app.state::<AgentHubManager>().release_run(&run_id);
            return Err(e);
        }
        emit_stream(
            &app,
            AgentHubStreamEvent {
                conversation_id: conv.id.clone(),
                run_id: Some(run_id.clone()),
                seq: msg.seq,
                event_type: "run.started".into(),
                payload: json!({
                    "connectionId": effective_conn.id,
                    "displayConnectionId": requested_conn.id,
                    "agentType": effective_conn.agent_type,
                    "stage": stage,
                    "isResume": envelope.is_resume,
                    "userMessage": msg,
                }),
                timestamp: Utc::now().timestamp_millis(),
            },
        );
        msg.seq
    };

    // 4. 异步执行原生 CLI 进程
    let app_bg = app.clone();
    let run_id_bg = run_id.clone();
    let conv_id_bg = conv.id.clone();
    let workspace_str = conv.workspace_path.clone();
    let model_opt = if requested_conn.kind == "usage_only" {
        None
    } else {
        input.model_id.clone()
    };
    let turn_req = EngineTurnRequest {
        run_id: run_id.clone(),
        conversation_id: conv.id.clone(),
        connection_id: effective_conn.id.clone(),
        agent_type: effective_conn.agent_type.clone(),
        binary_path,
        workspace_path,
        additional_dirs,
        prompt: envelope.prompt,
        resume_session_id: existing_binding.map(|b| b.native_session_id),
        model_id: model_opt.clone(),
        effort: input.effort.clone(),
        fast_mode: input.fast_mode.unwrap_or(false),
        permission_mode: perm_mode,
        stage: stage.clone(),
        cancelled,
    };
    let stage_bg = stage.clone();

    tokio::task::spawn_blocking(move || {
        struct DirectCallbacks<R: tauri::Runtime> {
            app: AppHandle<R>,
            conversation_id: String,
            run_id: String,
            pid: Arc<AtomicU32>,
        }
        impl<R: tauri::Runtime> EngineCallbacks for DirectCallbacks<R> {
            fn on_process_started(&self, pid: u32) {
                self.pid.store(pid, Ordering::SeqCst);
            }
            fn on_native_session(&self, session_id: &str) {
                emit_stream(
                    &self.app,
                    AgentHubStreamEvent {
                        conversation_id: self.conversation_id.clone(),
                        run_id: Some(self.run_id.clone()),
                        seq: 0,
                        event_type: "session.bound".into(),
                        payload: json!({ "nativeSessionId": session_id }),
                        timestamp: Utc::now().timestamp_millis(),
                    },
                );
            }
            fn on_delta(&self, text: &str) {
                let text = mask_secrets(text);
                let seq = self.app.state::<AgentHubManager>().append_delta(&self.run_id, &text);
                emit_stream(
                    &self.app,
                    AgentHubStreamEvent {
                        conversation_id: self.conversation_id.clone(),
                        run_id: Some(self.run_id.clone()),
                        seq,
                        event_type: "message.delta".into(),
                        payload: json!({ "text": text }),
                        timestamp: Utc::now().timestamp_millis(),
                    },
                );
            }
            fn on_tool(&self, phase: &str, name: &str, detail: &Value, dedup_key: Option<&str>) {
                let ev_type = if phase == "started" {
                    "tool.started"
                } else {
                    "tool.completed"
                };
                let payload = json!({ "name": name, "detail": detail });
                let state = self.app.state::<AppState>();
                let locked = state.store.lock();
                if let Ok(guard) = locked {
                    if let Ok(Some(ev)) = store::append_event(
                        &guard,
                        &self.conversation_id,
                        Some(&self.run_id),
                        dedup_key,
                        ev_type,
                        payload,
                    ) {
                        emit_stream(
                            &self.app,
                            AgentHubStreamEvent {
                                conversation_id: ev.conversation_id,
                                run_id: ev.run_id,
                                seq: ev.seq,
                                event_type: ev.event_type,
                                payload: ev.payload,
                                timestamp: ev.created_at,
                            },
                        );
                    }
                }
            }
            fn on_status(&self, status: &str) {
                let state = self.app.state::<AppState>();
                let locked = state.store.lock();
                if let Ok(guard) = locked {
                    let _ = store::update_run_status(&guard, &self.run_id, status);
                }
            }
            fn on_permission(&self, request_id: &str, title: &str, detail: &Value) -> String {
                let full_id = format!("{}:{request_id}", self.run_id);
                let state = self.app.state::<AppState>();
                {
                    let locked = state.store.lock();
                    if let Ok(guard) = locked {
                        let _ = store::update_run_status(&guard, &self.run_id, "awaiting_permission");
                        let _ = store::append_event(
                            &guard,
                            &self.conversation_id,
                            Some(&self.run_id),
                            Some(&format!("perm:{full_id}")),
                            "permission.requested",
                            json!({ "requestId": full_id, "title": title, "detail": detail }),
                        );
                    }
                }
                emit_stream(
                    &self.app,
                    AgentHubStreamEvent {
                        conversation_id: self.conversation_id.clone(),
                        run_id: Some(self.run_id.clone()),
                        seq: 0,
                        event_type: "permission.requested".into(),
                        payload: json!({ "requestId": full_id, "title": title, "detail": detail }),
                        timestamp: Utc::now().timestamp_millis(),
                    },
                );
                let manager = self.app.state::<AgentHubManager>();
                let decision = manager.wait_permission(&full_id, Duration::from_secs(300));
                {
                    let locked = state.store.lock();
                    if let Ok(guard) = locked {
                        let _ = store::update_run_status(&guard, &self.run_id, "running");
                    }
                }
                emit_stream(
                    &self.app,
                    AgentHubStreamEvent {
                        conversation_id: self.conversation_id.clone(),
                        run_id: Some(self.run_id.clone()),
                        seq: 0,
                        event_type: "permission.resolved".into(),
                        payload: json!({ "requestId": full_id, "decision": decision }),
                        timestamp: Utc::now().timestamp_millis(),
                    },
                );
                decision
            }
        }

        let cb = DirectCallbacks {
            app: app_bg.clone(),
            conversation_id: conv_id_bg.clone(),
            run_id: run_id_bg.clone(),
            pid,
        };
        cb.on_status("running");

        let res = match turn_req.agent_type.as_str() {
            "codex" => codex::run_codex_turn(&turn_req, &cb),
            "claude" | "grok" => stream_json::run_stream_json_turn(&turn_req, &cb),
            "opencode" | "dsh" | "antigravity" => acp::run_acp_turn(&turn_req, &cb),
            _ => engines::EngineTurnResult {
                error_code: Some("unsupported_agent".into()),
                error_message: Some(format!("不支持的 Agent 类型：{}", turn_req.agent_type)),
                ..Default::default()
            },
        };

        let state = app_bg.state::<AppState>();
        let final_status = if res.cancelled {
            "cancelled"
        } else if res.error_message.is_some() {
            "failed"
        } else {
            "succeeded"
        };
        let next_conv_status = if res.cancelled || res.error_message.is_some() {
            "paused"
        } else if stage_bg == "planning" {
            "awaiting_plan_approval"
        } else {
            "ready"
        };

        let mut completed_plan_text: Option<String> = None;
        if let Ok(guard) = state.store.lock() {
            let mut binding_id = None;
            let clean_reply = mask_secrets(&res.final_text);
            let msg_kind = if stage_bg == "planning" && final_status == "succeeded" {
                if !clean_reply.trim().is_empty() {
                    completed_plan_text = Some(clean_reply.clone());
                }
                "plan"
            } else {
                "text"
            };
            let mut ack_seq = user_msg_seq;
            if !clean_reply.trim().is_empty() {
                if let Ok(m) = store::append_message(
                    &guard,
                    &conv_id_bg,
                    "assistant",
                    Some(&turn_req.connection_id),
                    Some(&turn_req.agent_type),
                    Some(&run_id_bg),
                    &clean_reply,
                    msg_kind,
                    json!({
                        "model": res.actual_model.as_deref().or(model_opt.as_deref()),
                        "usage": res.usage_json,
                        "stage": stage_bg,
                    }),
                ) {
                    ack_seq = m.seq;
                }
            }
            if let Some(ref sid) = res.native_session_id {
                if let Ok(b) = store::upsert_native_binding(
                    &guard,
                    &conv_id_bg,
                    &turn_req.connection_id,
                    &workspace_str,
                    sid,
                    res.actual_model.as_deref().or(model_opt.as_deref()),
                    user_msg_seq,
                    if final_status == "succeeded" { ack_seq } else { 0 },
                ) {
                    binding_id = Some(b.id);
                }
            }
            let _ = store::finish_run(
                &guard,
                &run_id_bg,
                final_status,
                binding_id.as_deref(),
                res.native_turn_id.as_deref(),
                res.actual_model.as_deref(),
                res.usage_json.as_ref(),
                res.error_code.as_deref(),
                res.error_message.as_deref(),
            );
            let _ = store::set_conversation_status(&guard, &conv_id_bg, next_conv_status);
        }

        app_bg.state::<AgentHubManager>().release_run(&run_id_bg);
        emit_stream(
            &app_bg,
            AgentHubStreamEvent {
                conversation_id: conv_id_bg,
                run_id: Some(run_id_bg),
                seq: 0,
                event_type: match final_status {
                    "cancelled" => "run.cancelled",
                    "failed" => "run.failed",
                    _ => "run.completed",
                }
                .into(),
                payload: json!({
                    "status": final_status,
                    "stage": stage_bg,
                    "planText": completed_plan_text,
                    "errorCode": res.error_code,
                    "errorMessage": res.error_message,
                    "nativeSessionId": res.native_session_id,
                    "usage": res.usage_json,
                }),
                timestamp: Utc::now().timestamp_millis(),
            },
        );
    });

    Ok(run_id)
}

#[tauri::command]
pub fn agent_hub_create_from_work_item(
    state: State<AppState>,
    project_path: String,
    project_name: Option<String>,
    linked_project_id: Option<String>,
    title: String,
    context_md: String,
) -> Result<AgentHubConversation, String> {
    let guard = state.store.lock().map_err(|e| e.to_string())?;
    let project = store::upsert_project(
        &guard,
        &project_path,
        project_name.as_deref(),
        linked_project_id.as_deref(),
    )?;
    let conv = store::create_conversation(
        &guard,
        &project.id,
        &title,
        Some(&title),
        Some("direct"),
        Some("codex"),
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    )?;
    if !context_md.trim().is_empty() {
        let _ = store::append_message(
            &guard,
            &conv.id,
            "system",
            None,
            None,
            None,
            context_md.trim(),
            "work_item_context",
            json!({ "source": "perch_work_item" }),
        )?;
    }
    store::get_conversation(&guard, &conv.id)
}
