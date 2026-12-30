//! 仅允许已授权设备操作已有项目。模型、附件及工具权限以电脑记录为准。
mod actions;
mod files;
#[cfg(test)]
mod tests;
mod timeline;
use super::*;
use crate::agent_hub::{self, context::mask_secrets, store, types::*, AgentHubManager};
use actions::turn;
use rusqlite::{params, OptionalExtension};
use tauri::Emitter;
use timeline::chat;

const DENIED: &str = "agent-disabled";
const PAGE: usize = 50;

fn index(db: &Store) -> Result<Value, String> {
    let projects = store::list_projects(db)?
        .into_iter()
        .map(|p| {
            json!({
                "id":p.id, "name":p.name, "pinned":p.pinned
            })
        })
        .collect::<Vec<_>>();
    // 不加载工作树、上下文或原生会话标识。
    let conn = db.conn.lock().map_err(|_| UNAVAILABLE)?;
    let mut stmt = conn.prepare(
        "SELECT c.id,c.project_id,c.title,c.status,c.pinned,c.updated_at FROM agent_hub_conversations c
        JOIN agent_hub_projects p ON p.id=c.project_id WHERE c.archived=0 AND p.archived=0
        ORDER BY c.pinned DESC,c.pinned_at DESC,c.updated_at DESC,c.id DESC"
    ).map_err(|_| UNAVAILABLE)?;
    let rows = stmt
        .query_map([], |r| {
            Ok(json!({
                "id":r.get::<_,String>(0)?, "projectId":r.get::<_,String>(1)?,
                "title":mask_secrets(&r.get::<_,String>(2)?), "status":r.get::<_,String>(3)?,
                "pinned":r.get::<_,bool>(4)?, "updatedAt":r.get::<_,i64>(5)?
            }))
        })
        .map_err(|_| UNAVAILABLE)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| UNAVAILABLE)?;
    Ok(json!({"projects":projects, "conversations":rows}))
}

fn usage(db: &Store) -> Result<Value, String> {
    use agent_hub::path_probe::{binary_name_for_agent, resolve_binary};

    // 与 UsageBar 一致，按连接判断是否有有效值，保留入选连接的所有窗口。
    let candidates = {
        let conn = db.conn.lock().map_err(|_| UNAVAILABLE)?;
        let mut query = conn
            .prepare(
                "SELECT c.id,c.display_name,c.agent_type,c.kind,c.binary_path,
                    s.metric_kind,s.window_key,s.window_label,s.value,s.unit,s.direction,
                    s.reset_at,s.source_kind,s.confidence,s.status,s.observed_at,c.account_label
             FROM agent_hub_connections c
             JOIN agent_hub_usage_snapshots s ON s.connection_id=c.id
             WHERE c.enabled=1 AND c.visible_in_bar=1
               AND EXISTS (
                 SELECT 1 FROM agent_hub_usage_snapshots v
                 WHERE v.connection_id=c.id AND abs(v.value)<=?1
                   AND v.status NOT IN ('unavailable','auth_required','error')
               )
             ORDER BY c.sort_order,c.id,s.window_key",
            )
            .map_err(|_| UNAVAILABLE)?;
        let result = query.query_map([f64::MAX], |r| {
            let id: String = r.get(0)?;
            let agent: String = r.get(2)?;
            let kind: String = r.get(3)?;
            let path: Option<String> = r.get(4)?;
            let row = json!({
                "connectionId":id,"displayName":mask_secrets(&r.get::<_,String>(1)?),"agentType":agent,
                "kind":kind, "accountLabel":r.get::<_,Option<String>>(16)?.as_deref().map(mask_secrets),
                "metricKind":r.get::<_,String>(5)?,"windowKey":r.get::<_,String>(6)?,
                "windowLabel":r.get::<_,String>(7)?,"value":r.get::<_,Option<f64>>(8)?,
                "unit":r.get::<_,String>(9)?,"direction":r.get::<_,String>(10)?,
                "resetAt":r.get::<_,Option<String>>(11)?,"sourceKind":r.get::<_,String>(12)?,
                "confidence":r.get::<_,String>(13)?,"status":r.get::<_,String>(14)?,
                "observedAt":r.get::<_,i64>(15)?
            });
            Ok((id, agent, kind, path, row))
        }).map_err(|_| UNAVAILABLE)?;
        result
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| UNAVAILABLE)?
    };
    // 释放数据库锁后，每个执行器只探测一次路径。
    let mut rows = Vec::new();
    let mut previous = None;
    let mut ready = false;
    for (id, agent, kind, path, row) in candidates {
        if previous.as_ref() != Some(&id) {
            previous = Some(id);
            ready = kind != "executor"
                || binary_name_for_agent(&agent)
                    .and_then(|name| resolve_binary(name, path.as_deref()))
                    .is_some();
        }
        if ready {
            rows.push(row);
        }
    }
    Ok(Value::Array(rows))
}

fn conversation(db: &Store, body: &Value) -> Result<AgentHubConversation, String> {
    let id = crate::data::text(body, "id");
    let c = store::get_conversation(db, id)?;
    if c.archived || store::get_project(db, &c.project_id)?.archived {
        return Err("missing".into());
    }
    Ok(c)
}

fn create(db: &Store, body: &Value) -> Result<Value, String> {
    let project = store::get_project(db, crate::data::text(body, "projectId"))?;
    let title = crate::data::text(body, "title").trim();
    if project.archived || title.chars().count() > 100 {
        return Err("invalid".into());
    }
    let prefs = store::read_usage_preferences(db);
    let c = store::create_conversation(
        db,
        &project.id,
        title,
        None,
        Some("direct"),
        prefs.default_connection_id.as_deref(),
        prefs.default_model_id.as_deref(),
        prefs.default_effort.as_deref(),
        Some(prefs.default_fast_mode),
        prefs.default_exec_connection_id.as_deref(),
        prefs.default_exec_model_id.as_deref(),
        prefs.default_exec_effort.as_deref(),
        Some(prefs.default_exec_fast_mode),
        Some(false),
    )?;
    Ok(json!({"id":c.id}))
}

fn ensure_new_request(db: &Store, request: &str) -> Result<(), String> {
    let seen: bool = db
        .conn
        .lock()
        .map_err(|_| UNAVAILABLE)?
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM agent_hub_runs WHERE dispatch_key=?1)",
            [request],
            |r| r.get(0),
        )
        .map_err(|_| UNAVAILABLE)?;
    if seen {
        return Err("conflict".into());
    }
    Ok(())
}

pub(super) fn dispatch<R: tauri::Runtime>(
    app: &AppHandle<R>,
    stop: &CancellationToken,
    token: &str,
    path: &str,
    body: &Value,
) -> Result<Value, String> {
    let manager = app.state::<AgentHubManager>();
    if path == "/agent/overview" {
        // Git 和原生会话统计可能调用本地工具，不能在持有服务锁时执行。
        let (c, bindings, runs, messages, connections) = http::with_service(app, stop, |s, db| {
            if !s.identity.agent_allowed(token) {
                return Err(DENIED.into());
            }
            let c = conversation(db, body)?;
            Ok((
                c.clone(),
                store::list_bindings(db, &c.id)?,
                store::list_runs(db, &c.id)?,
                store::list_messages(db, &c.id)?,
                store::list_connections(db)?,
            ))
        })?;
        let stats = agent_hub::session_tokens::compute_conversation_token_stats(
            &c.id,
            &bindings,
            &runs,
            &messages,
            &connections,
            |binding, binary| {
                let agent = connections.iter().find(|v| v.id == binding.connection_id)?;
                agent_hub::session_tokens::fetch_native_session_usage(
                    &agent.agent_type,
                    &binding.native_session_id,
                    binary,
                )
            },
        );
        let git = agent_hub::context::capture_git_snapshot(std::path::Path::new(&c.workspace_path));
        return http::with_service(app, stop, |s, db| {
            if !s.identity.agent_allowed(token) {
                return Err(DENIED.into());
            }
            if conversation(db, body)?.workspace_path != c.workspace_path {
                return Err("conflict".into());
            }
            Ok(
                json!({"stats":stats,"branch":git.branch,"isGit":git.is_git,"files":git.files,"additions":git.total_additions,"deletions":git.total_deletions}),
            )
        });
    }
    if path != "/agent/send" {
        let result = http::with_service(app, stop, |s, db| {
            if !s.identity.agent_allowed(token) {
                return Err(DENIED.into());
            }
            match path {
                "/agent/index" => index(db),
                "/agent/image" => files::image(db, body),
                "/agent/attachment" => files::read_chunk(db, body),
                "/agent/models" => actions::models(db),
                "/agent/action" => actions::action(db, &manager, body),
                "/agent/chat" => chat(db, &manager, body),
                "/agent/usage" => usage(db),
                "/agent/create" => create(db, body),
                _ => Err("invalid".into()),
            }
        })?;
        if matches!(path, "/agent/create" | "/agent/action") {
            let _ = app.emit(
                "agent-hub-conversations-changed",
                if path == "/agent/create" {
                    &result["id"]
                } else {
                    &body["id"]
                },
            );
        }
        return Ok(result);
    }
    let input = http::with_service(app, stop, |s, db| {
        if !s.identity.agent_allowed(token) {
            return Err(DENIED.into());
        }
        let mut input = turn(db, body)?;
        if let Some(file) = body.get("file") {
            if manager
                .active_run_id_for_conversation(&input.conversation_id)
                .is_some()
            {
                return Err("conflict".into());
            }
            ensure_new_request(db, &input.client_request_id)?;
            input
                .attachments
                .push(files::attachment(db, &input.conversation_id, file)?);
        }
        Ok(input)
    })?;
    let target = input.connection_id.clone();
    let request = input.client_request_id.clone();
    let id = input.conversation_id.clone();
    let run = agent_hub::start_turn(app.clone(), input, |db| {
        // 与 HTTP 入口一致，依次持有 Store、Mobile，检查后才允许写入。
        let mobile = app.state::<Mobile>();
        let guard = mobile.0.lock().map_err(|_| UNAVAILABLE)?;
        if stop.is_cancelled()
            || !guard
                .as_ref()
                .is_some_and(|s| s.generation == db.generation && s.identity.agent_allowed(token))
        {
            return Err(DENIED.into());
        }
        let c = store::get_conversation(db, &id)?;
        if c.archived
            || body["revision"].as_i64() != Some(c.revision)
            || store::get_project(db, &c.project_id)?.archived
        {
            return Err("conflict".into());
        }
        if actions::available(&store::list_connections(db)?, &target).is_none() {
            return Err("no-agent".into());
        }
        ensure_new_request(db, &request)
    })?;
    Ok(json!({"runId":run}))
}

#[cfg(test)]
#[test]
fn mobile_usage_matches_status_bar() {
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open_at(dir.path().join("usage")).unwrap();
    let exe = std::env::current_exe().unwrap();
    {
        let conn = db.conn.lock().unwrap();
        for (id, status, value) in [
            ("hidden", "fresh", Some(1.0)),
            ("disabled", "fresh", Some(1.0)),
            ("missing", "fresh", Some(1.0)),
            ("empty", "fresh", None),
            ("auth", "auth_required", Some(1.0)),
            ("failed", "error", Some(1.0)),
            ("invalid", "unavailable", Some(1.0)),
            ("infinite", "fresh", Some(f64::INFINITY)),
            ("quota", "fresh", Some(0.0)),
            ("cli", "stale", Some(2.0)),
            ("cli", "error", None),
        ] {
            let path = if matches!(id, "missing" | "quota") {
                dir.path().join("missing")
            } else {
                exe.clone()
            };
            conn.execute(
                "INSERT OR IGNORE INTO agent_hub_connections
                 (id,kind,agent_type,display_name,binary_path,enabled,visible_in_bar,sort_order,updated_at)
                 VALUES(?1,?2,'claude',?1,?3,?4,?5,?6,0)",
                params![id, if id == "quota" { "usage_only" } else { "executor" },
                        path.to_str().unwrap(), id != "disabled", id != "hidden", id != "quota"],
            ).unwrap();
            conn.execute(
                "INSERT INTO agent_hub_usage_snapshots
                 (id,connection_id,metric_kind,window_key,window_label,value,status,observed_at)
                 VALUES(?1||?2,?1,'quota_used_percent',?2,'5h',?3,?2,0)",
                params![id, status, value],
            )
            .unwrap();
        }
    }
    let result = usage(&db).unwrap();
    let ids: Vec<_> = result
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["connectionId"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["quota", "cli", "cli"]);
    assert_eq!(result[0]["kind"], "usage_only");
    assert_eq!(result[1]["kind"], "executor");
    assert!(result[1].get("resolvedPath").is_none());
    db.conn
        .lock()
        .unwrap()
        .execute("UPDATE agent_hub_connections SET visible_in_bar=0", [])
        .unwrap();
    assert_eq!(usage(&db).unwrap(), json!([]));
}
