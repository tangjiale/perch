use super::*;
use crate::data::text;

pub(super) fn available<'a>(
    connections: &'a [AgentHubConnection],
    id: &str,
) -> Option<&'a AgentHubConnection> {
    let target = connections.iter().find(|v| v.enabled && v.id == id)?;
    let host = if target.kind == "usage_only" {
        connections
            .iter()
            .find(|v| v.enabled && Some(&v.id) == target.host_connection_id.as_ref())?
    } else {
        target
    };
    (host.kind == "executor" && host.resolved_path.is_some()).then_some(target)
}

// 返回电脑已经发现的模型，不传连接配置、路径、原生会话或账号信息。
pub(super) fn models(db: &Store) -> Result<Value, String> {
    let connections = store::list_connections(db)?;
    let mut result = Vec::new();
    for m in store::read_models_cache(db) {
        if available(&connections, &m.connection_id).is_some() {
            result.push(json!({"connection":m.connection_id,"model":m.id,"agentType":m.agent_type,
               "label":mask_secrets(&m.display_name),"efforts":m.effort_levels,"supportsFast":m.supports_fast}));
        }
    }
    Ok(Value::Array(result))
}

fn selection(db: &Store, body: &Value) -> Result<AgentHubModel, String> {
    let m = store::read_models_cache(db)
        .into_iter()
        .find(|m| m.connection_id == text(body, "connection") && m.id == text(body, "model"))
        .ok_or("no-agent")?;
    if body["fast"] == true && !m.supports_fast
        || body["effort"]
            .as_str()
            .is_some_and(|e| !m.effort_levels.iter().any(|v| v == e))
    {
        return Err("invalid".into());
    }
    Ok(m)
}

pub(super) fn turn(db: &Store, body: &Value) -> Result<AgentHubSendInput, String> {
    let c = conversation(db, body)?;
    let content = text(body, "content").trim();
    let request = uuid::Uuid::parse_str(text(body, "requestId")).map_err(|_| "invalid")?;
    if content.len() > 65536
        || (content.is_empty() && !body["file"].is_object())
        || body["revision"].as_i64() != Some(c.revision)
    {
        return Err("conflict".into());
    }
    if let Some(after) = body.get("after") {
        // 手机排队的消息必须紧接同一轮成功运行，不允许跨过另一端的提问。
        let last:Option<(String,String)> = db.conn.lock().map_err(|_|UNAVAILABLE)?
            .query_row("SELECT id,status FROM agent_hub_runs WHERE conversation_id=?1 ORDER BY started_at DESC,id DESC LIMIT 1",
                [&c.id],|r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(|_|UNAVAILABLE)?;
        if c.status == "awaiting_plan_approval"
            || !last.is_some_and(|(id, status)| after == &id && status == "succeeded")
        {
            return Err("conflict".into());
        }
    }
    let mode = body["mode"].as_str().unwrap_or(&c.mode);
    if !matches!(mode, "direct" | "plan_only" | "plan_and_implement") {
        return Err("invalid".into());
    }
    let exec = body["executePlan"] == true;
    if exec
        && (c.accepted_plan_md.is_none()
            || c.accepted_plan_version == 0
            || body["planVersion"].as_i64() != Some(c.accepted_plan_version))
    {
        return Err("conflict".into());
    }
    let connections = store::list_connections(db)?;
    let prefs = store::read_usage_preferences(db);
    let (id, model, effort, fast) = if body.get("selection").is_some() {
        let sel = &body["selection"];
        let m = selection(db, sel)?;
        (
            Some(m.connection_id),
            Some(m.id),
            sel["effort"].as_str().map(str::to_owned),
            sel["fast"] == true,
        )
    } else if exec && c.exec_connection_id.is_some() {
        (
            c.exec_connection_id,
            c.exec_model_id,
            c.exec_effort,
            c.exec_fast_mode,
        )
    } else if c.active_connection_id.is_some() {
        (
            c.active_connection_id,
            c.active_model_id,
            c.active_effort,
            c.active_fast_mode,
        )
    } else {
        (
            prefs.default_connection_id,
            prefs.default_model_id,
            prefs.default_effort,
            prefs.default_fast_mode,
        )
    };
    let target = match id {
        Some(id) => available(&connections, &id),
        None => connections
            .iter()
            .find(|v| v.enabled && v.kind == "executor" && v.resolved_path.is_some()),
    }
    .ok_or("no-agent")?;
    Ok(AgentHubSendInput {
        conversation_id: c.id,
        client_request_id: format!("mobile:{request}"),
        content: content.to_owned(),
        mode: Some(mode.into()),
        permission_mode: None,
        connection_id: target.id.clone(),
        model_id: model,
        effort,
        fast_mode: Some(fast),
        stage: Some(
            if exec || mode == "direct" {
                "implementing"
            } else {
                "planning"
            }
            .into(),
        ),
        attachments: vec![],
    })
}

pub(super) fn action(db: &Store, manager: &AgentHubManager, body: &Value) -> Result<Value, String> {
    let c = conversation(db, body)?;
    let active = manager.active_run_id_for_conversation(&c.id);
    let op = text(body, "action");
    // 工具事件也会推进会话版本，停止只针对用户看到的那一次运行。
    if op == "cancel" {
        let run = active
            .filter(|r| r == text(body, "runId"))
            .ok_or("conflict")?;
        if !manager.cancel_run(&run)? {
            return Err("conflict".into());
        }
        return Ok(json!({"ok":true}));
    }
    if body["revision"].as_i64() != Some(c.revision) || active.is_some() {
        return Err("conflict".into());
    }
    match op {
        "rename" => {
            let title = text(body, "title").trim();
            if title.chars().count() > 100 {
                return Err("invalid".into());
            }
            store::rename_conversation(db, &c.id, title)?;
        }
        "pin" => {
            store::pin_conversation(db, &c.id, body["pinned"].as_bool().ok_or("invalid")?)?;
        }
        "archive" => store::archive_conversation(db, &c.id, true)?,
        "move" => {
            let project = store::get_project(db, text(body, "projectId"))?;
            if project.archived {
                return Err("missing".into());
            }
            store::move_conversation_to_project(db, &c.id, &project.id)?;
        }
        "unpinConstraint" => {
            let id = text(body, "constraintId");
            if !c.pinned_constraints.iter().any(|p| p.id == id) {
                return Err("missing".into());
            }
            store::unpin_constraint(db, &c.id, id)?;
        }
        "pinConstraint" | "approve" => {
            let id = text(body, "messageId");
            let (role,kind,content,seq)=db.conn.lock().map_err(|_|UNAVAILABLE)?.query_row(
                "SELECT role,message_kind,content,seq FROM agent_hub_messages WHERE conversation_id=?1 AND id=?2",
                params![c.id,id],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?,r.get::<_,i64>(3)?))
            ).map_err(|_|"missing")?;
            if op == "pinConstraint"
                && role == "user"
                && !c
                    .pinned_constraints
                    .iter()
                    .any(|p| p.source_msg_id.as_deref() == Some(id))
            {
                store::pin_constraint(db, &c.id, &content, Some(id))?;
            } else if op == "approve"
                && role == "assistant"
                && kind == "plan"
                && !content.trim().is_empty()
            {
                let later:bool=db.conn.lock().map_err(|_|UNAVAILABLE)?.query_row(
                    "SELECT EXISTS(SELECT 1 FROM agent_hub_messages WHERE conversation_id=?1 AND seq>?2)",params![c.id,seq],|r|r.get(0)
                ).map_err(|_|UNAVAILABLE)?;
                if later {
                    return Err("conflict".into());
                }
                let approved = store::approve_plan(db, &c.id, &content)?;
                return Ok(
                    json!({"ok":true,"revision":approved.revision,"planVersion":approved.accepted_plan_version}),
                );
            } else {
                return Err("conflict".into());
            }
        }
        _ => return Err("invalid".into()),
    }
    Ok(json!({"ok":true}))
}
