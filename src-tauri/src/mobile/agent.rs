//! 手机只提交会话、正文和已读版本。路径、执行器、模型及审批策略由电脑决定。
use super::*;
use crate::agent_hub::{self, context::mask_secrets, store, types::*, AgentHubManager};
use rusqlite::{params, OptionalExtension};
use tauri::Emitter;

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
    let candidates =
        {
            let conn = db.conn.lock().map_err(|_| UNAVAILABLE)?;
            let mut query = conn
                .prepare(
                    "SELECT c.id,c.display_name,c.agent_type,c.kind,c.binary_path,
                    s.metric_kind,s.window_key,s.window_label,s.value,s.unit,s.direction,
                    s.reset_at,s.source_kind,s.confidence,s.status,s.observed_at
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
                "connectionId":id,"displayName":r.get::<_,String>(1)?,"agentType":agent,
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

fn chat(db: &Store, manager: &AgentHubManager, body: &Value) -> Result<Value, String> {
    let c = conversation(db, body)?;
    let before = body["before"].as_i64().unwrap_or(i64::MAX);
    let after = body["after"].as_i64().unwrap_or(0);
    let conn = db.conn.lock().map_err(|_| UNAVAILABLE)?;
    // 与桌面回复一致，优先显示这一次实际使用的模型，旧会话只读取元数据中的模型字段。
    let mut stmt = conn
        .prepare(
            "SELECT m.id,m.seq,m.role,m.content,m.message_kind,
                COALESCE(NULLIF(m.agent_type,''),r.agent_type),m.created_at,m.run_id,
                COALESCE(NULLIF(r.actual_model,''), NULLIF(r.requested_model,''),
                  CASE WHEN json_valid(m.metadata_json) THEN
                    CASE WHEN json_type(m.metadata_json,'$.model')='text'
                         THEN json_extract(m.metadata_json,'$.model') END END)
           FROM agent_hub_messages m LEFT JOIN agent_hub_runs r
             ON r.id=m.run_id AND r.conversation_id=m.conversation_id
          WHERE m.conversation_id=?1 AND m.seq>?2 AND m.seq<?3
          ORDER BY m.seq DESC LIMIT ?4",
        )
        .map_err(|_| UNAVAILABLE)?;
    let mut rows = stmt
        .query_map(params![c.id, after, before, PAGE + 1], |r| {
            Ok(json!({
                "id":r.get::<_,String>(0)?, "seq":r.get::<_,i64>(1)?, "role":r.get::<_,String>(2)?,
                "content":mask_secrets(&r.get::<_,String>(3)?), "kind":r.get::<_,String>(4)?,
                "agentType":r.get::<_,Option<String>>(5)?, "createdAt":r.get::<_,i64>(6)?,
                "runId":r.get::<_,Option<String>>(7)?,
                "model":r.get::<_,Option<String>>(8)?.map(|name|mask_secrets(&name))
            }))
        })
        .map_err(|_| UNAVAILABLE)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| UNAVAILABLE)?;
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    rows.reverse();
    let (run, _, text) = manager.live_snapshot(&c.id);
    let last = conn
        .query_row(
            "SELECT status, agent_type, COALESCE(NULLIF(actual_model,''),requested_model)
           FROM agent_hub_runs WHERE conversation_id=?1 AND (?2 IS NULL OR id=?2)
           ORDER BY started_at DESC,id DESC LIMIT 1",
            params![c.id, run],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                ))
            },
        )
        .optional()
        .map_err(|_| UNAVAILABLE)?;
    let (status, agent, model) = last.unwrap_or_default();
    let live = mask_secrets(&text);
    let stamp = digest(&live);
    Ok(
        json!({"id":c.id,"title":mask_secrets(&c.title),"revision":c.revision,"messages":rows,"more":more,
        "status":c.status,"model":c.active_model_id,"connection":c.active_connection_id,
        "runId":run,"runStatus":status,"stamp":stamp,
        "runAgentType":agent,"runModel":model.map(|name|mask_secrets(&name)),
        "liveText":(body["stamp"].as_str()!=Some(&stamp)).then_some(live)}),
    )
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
        None,
        None,
        None,
        None,
        None,
    )?;
    Ok(json!({"id":c.id}))
}

fn turn(db: &Store, body: &Value) -> Result<AgentHubSendInput, String> {
    let c = conversation(db, body)?;
    let content = crate::data::text(body, "content").trim();
    let request =
        uuid::Uuid::parse_str(crate::data::text(body, "requestId")).map_err(|_| "invalid")?;
    if content.is_empty() || content.len() > 65536 || body["revision"].as_i64() != Some(c.revision)
    {
        return Err("conflict".into());
    }
    let prefs = store::read_usage_preferences(db);
    let connections = store::list_connections(db)?;
    let preferred = c
        .active_connection_id
        .as_ref()
        .or(prefs.default_connection_id.as_ref());
    let target = connections
        .iter()
        .find(|v| {
            v.enabled
                && match preferred {
                    Some(id) => &v.id == id,
                    None => v.kind == "executor" && v.resolved_path.is_some(),
                }
        })
        .ok_or("no-agent")?;
    let executor = if target.kind == "usage_only" {
        connections
            .iter()
            .find(|v| v.enabled && Some(&v.id) == target.host_connection_id.as_ref())
            .ok_or("no-agent")?
    } else {
        target
    };
    if executor.resolved_path.is_none() {
        return Err("no-agent".into());
    }
    let defaults = c.active_connection_id.is_none();
    Ok(AgentHubSendInput {
        conversation_id: c.id,
        client_request_id: format!("mobile:{request}"),
        content: content.to_owned(),
        mode: None,
        permission_mode: None,
        connection_id: target.id.clone(),
        model_id: if defaults {
            prefs.default_model_id
        } else {
            c.active_model_id
        },
        effort: if defaults {
            prefs.default_effort
        } else {
            c.active_effort
        },
        fast_mode: Some(if defaults {
            prefs.default_fast_mode
        } else {
            c.active_fast_mode
        }),
        stage: Some(
            if c.mode == "direct" {
                "implementing"
            } else {
                "planning"
            }
            .into(),
        ),
        attachments: vec![],
    })
}

pub(super) fn dispatch<R: tauri::Runtime>(
    app: &AppHandle<R>,
    stop: &CancellationToken,
    token: &str,
    path: &str,
    body: &Value,
) -> Result<Value, String> {
    let manager = app.state::<AgentHubManager>();
    if path != "/agent/send" {
        let result = http::with_service(app, stop, |s, db| {
            if !s.identity.agent_allowed(token) {
                return Err(DENIED.into());
            }
            match path {
                "/agent/index" => index(db),
                "/agent/chat" => chat(db, &manager, body),
                "/agent/usage" => usage(db),
                "/agent/create" => create(db, body),
                _ => Err("invalid".into()),
            }
        })?;
        if path == "/agent/create" {
            let _ = app.emit("agent-hub-conversations-changed", ());
        }
        return Ok(result);
    }
    let input = http::with_service(app, stop, |s, db| {
        if !s.identity.agent_allowed(token) {
            return Err(DENIED.into());
        }
        turn(db, body)
    })?;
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
        let seen: bool = db
            .conn
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM agent_hub_runs WHERE dispatch_key=?1)",
                [&request],
                |r| r.get(0),
            )
            .map_err(|_| UNAVAILABLE)?;
        if seen {
            return Err("conflict".into());
        }
        Ok(())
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
    db.conn
        .lock()
        .unwrap()
        .execute("UPDATE agent_hub_connections SET visible_in_bar=0", [])
        .unwrap();
    assert_eq!(usage(&db).unwrap(), json!([]));
}
