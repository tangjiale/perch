//! 只投影手机时间线需要的字段。不能直接序列化原始工具事件、运行记录或附件路径。
use super::*;
use std::collections::HashMap;

fn short(s: &str) -> String {
    mask_secrets(s).chars().take(600).collect()
}

fn questions(payload: &Value) -> Vec<Value> {
    let detail = &payload["detail"];
    let name = [
        &detail["name"],
        &detail["tool"],
        &detail["title"],
        &payload["name"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .map(str::trim)
    .find(|s| !s.is_empty())
    .unwrap_or_default()
    .to_lowercase();
    if !matches!(
        name.as_str(),
        "askuserquestion" | "ask_question" | "request_user_input" | "user_question" | "question"
    ) {
        return vec![];
    }
    [&detail["input"], &detail["rawInput"], detail]
        .into_iter()
        .find_map(|v| v["questions"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|q| {
            let title = ["question", "title", "header"]
                .iter()
                .filter_map(|key| q[*key].as_str())
                .map(str::trim)
                .find(|s| !s.is_empty())?;
            let options = q["options"].as_array()?.iter().filter_map(|o| {
                let label = [o, &o["label"], &o["text"], &o["value"]]
                    .iter().filter_map(|v| v.as_str()).map(str::trim).find(|s| !s.is_empty())?;
                Some(json!({"label":short(label),"description":o["description"].as_str().map(short),
                    "recommended":o["recommended"]==true}))
            }).take(8).collect::<Vec<_>>();
            let multi = ["multiSelect", "is_multi_select", "multi_select"]
                .iter()
                .any(|k| q[*k] == true)
                || title.contains("多选")
                || title.to_lowercase().contains("select all");
            (options.len() >= 2).then(|| {
                json!({
                    "title":short(&title.replace("**","")), "options":options,"multi":multi
                })
            })
        })
        .take(6)
        .collect()
}

fn progress(
    conn: &rusqlite::Connection,
    id: &str,
    runs: &[&str],
) -> Result<HashMap<String, Value>, String> {
    let mut out = HashMap::new();
    if runs.is_empty() {
        return Ok(out);
    }
    let mut query = conn.prepare(
        "SELECT run_id,id,event_type,payload_json,created_at FROM agent_hub_events
         WHERE conversation_id=?1 AND run_id IN (SELECT value FROM json_each(?2))
         AND event_type IN ('tool.started','tool.completed','tool.updated','tool.failed','context.compacted')
         ORDER BY seq DESC LIMIT 500"
    ).map_err(|_|UNAVAILABLE)?;
    let events = query
        .query_map(params![id, json!(runs).to_string()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, i64>(4)?,
            ))
        })
        .map_err(|_| UNAVAILABLE)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| UNAVAILABLE)?;
    let mut positions = HashMap::new();
    for (run, event, kind, raw, time) in events.into_iter().rev() {
        let item = out
            .entry(run.clone())
            .or_insert_with(|| json!({"steps":[]}));
        if kind == "context.compacted" {
            item["compacted"] = json!(true);
            continue;
        }
        let p = serde_json::from_str::<Value>(&raw).unwrap_or_default();
        let qs = questions(&p);
        if !qs.is_empty() {
            item["questions"] = json!(qs);
        }
        let d = &p["detail"];
        let key = [&p["toolId"], &d["id"], &d["tool_use_id"], &d["toolCallId"]]
            .into_iter()
            .find_map(|v| v.as_str().map(str::trim).filter(|s| !s.is_empty()))
            .unwrap_or(&event);
        let steps = item["steps"].as_array_mut().unwrap();
        let idx = *positions.entry((run, key.to_string())).or_insert_with(|| {
            steps.push(json!({"name":"工具调用","phase":"running","startedAt":time}));
            steps.len() - 1
        });
        let step = &mut steps[idx];
        if let Some(name) = p["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !matches!(*s, "" | "tool" | "tool_result"))
        {
            let old = step["name"].as_str().unwrap_or_default();
            if matches!(
                old,
                "工具调用"
                    | "执行命令"
                    | "读取文件"
                    | "编辑文件"
                    | "写入文件"
                    | "修改文件"
                    | "搜索代码"
            ) || (name.contains(':') && !old.contains(':'))
                || (kind == "tool.updated" && name.chars().count() > old.chars().count())
            {
                step["name"] = json!(short(name));
            }
        }
        if step["phase"] == "running" && matches!(kind.as_str(), "tool.completed" | "tool.failed") {
            step["phase"] = json!(if kind == "tool.failed" {
                "failed"
            } else {
                "completed"
            });
            step["endedAt"] = json!(time);
        }
        // 仅传可展示的摘要，不透传工具输入、命令行、输出或任意 JSON。
        if let Some(summary) = d["summary"].as_str().or(d["title"].as_str()) {
            step["summary"] = json!(short(summary));
        }
    }
    Ok(out)
}

// 交接记录含工作区信息，只允许显示实际随本轮发送的批准版本。
fn handoff_version(raw: Option<String>) -> Option<u64> {
    let data: Value = serde_json::from_str(&raw?).ok()?;
    data["acceptedPlanVersion"]
        .as_u64()
        .filter(|&v| v > 0 && data["hasAcceptedPlan"] == true)
}

fn message(row: &rusqlite::Row<'_>) -> rusqlite::Result<Value> {
    let raw: String = row.get(9)?;
    let meta = serde_json::from_str::<Value>(&raw).unwrap_or_default();
    let role: String = row.get(2)?;
    let agent: Option<String> = row.get(5)?;
    let parse = |value: &Value| {
        agent_hub::session_tokens::parse_usage_object(value, agent.as_deref().unwrap_or_default())
    };
    let parsed = row
        .get::<_, Option<String>>(13)?
        .and_then(|s| serde_json::from_str(&s).ok())
        .as_ref()
        .and_then(parse)
        .or_else(|| parse(&meta["usage"]));
    let attachments=meta["attachments"].as_array().into_iter().flatten().take(32).map(|a|{
        json!({"id":a["id"].as_str(),"name":short(crate::data::text(a,"name")),"size":a["size"].as_u64(),"isImage":a["isImage"]==true})
    }).collect::<Vec<_>>();
    let mut result = json!({
        "id":row.get::<_,String>(0)?, "seq":row.get::<_,i64>(1)?, "role":role,
        "content":mask_secrets(&row.get::<_,String>(3)?), "kind":row.get::<_,String>(4)?,
        "agentType":agent,"createdAt":row.get::<_,i64>(6)?,"runId":row.get::<_,Option<String>>(7)?,
        "model":row.get::<_,Option<String>>(8)?.as_deref().or(meta["model"].as_str()).map(short),
        "connection":row.get::<_,Option<String>>(10)?,
        "startedAt":row.get::<_,Option<i64>>(11)?,"endedAt":row.get::<_,Option<i64>>(12)?,
        "stage":row.get::<_,Option<String>>(14)?.as_deref().or(meta["stage"].as_str()).map(short),
        "attachments":attachments
    });
    if role == "assistant" {
        result["thinking"] = json!(meta["thinking"].as_str().map(mask_secrets));
        result["handoffPlanVersion"] = json!(handoff_version(row.get(15)?));
    } else if role == "system" {
        result["ruleLabel"] = json!(meta["ruleLabel"].as_str().map(short));
        result["preTokens"] = json!(meta["preTokens"].as_u64());
        result["postTokens"] = json!(meta["postTokens"].as_u64());
    }
    if let Some(u) = parsed {
        result["usage"] = json!({"total":u.total_tokens,"input":u.input_tokens,"output":u.output_tokens,
            "cached":u.cached_input_tokens,"cacheWrite":u.cache_write_tokens,"thought":u.thought_tokens,"cost":u.cost_usd});
    } else if role == "assistant" {
        // 约值只供回复展示，不能作为本轮用量回填用户消息。
        let estimate: u64 = ["content", "thinking"]
            .iter()
            .map(|key| {
                agent_hub::context::estimate_text_tokens(crate::data::text(&result, key).trim())
            })
            .sum();
        if estimate > 0 {
            result["estimatedTokens"] = json!(estimate);
        }
    }
    Ok(result)
}

pub(super) fn chat(db: &Store, manager: &AgentHubManager, body: &Value) -> Result<Value, String> {
    let c = conversation(db, body)?;
    let before = body["before"].as_i64().unwrap_or(i64::MAX);
    let after = body["after"].as_i64().unwrap_or(0);
    let (run, _, text) = manager.live_snapshot(&c.id);
    let (_, thinking, activity) = manager.live_progress_snapshot(&c.id);
    let conn = db.conn.lock().map_err(|_| UNAVAILABLE)?;
    let mut stmt=conn.prepare(
        "SELECT m.id,m.seq,m.role,m.content,m.message_kind,COALESCE(NULLIF(m.agent_type,''),r.agent_type),
                m.created_at,m.run_id,COALESCE(NULLIF(trim(r.actual_model),''),NULLIF(trim(r.requested_model),'')),
                m.metadata_json,COALESCE(r.connection_id,m.connection_id),r.started_at,r.ended_at,r.usage_json,r.stage,r.handoff_json
         FROM agent_hub_messages m LEFT JOIN agent_hub_runs r ON r.id=m.run_id AND r.conversation_id=m.conversation_id
         WHERE m.conversation_id=?1 AND m.seq>?2 AND m.seq<?3 ORDER BY m.seq DESC LIMIT ?4"
    ).map_err(|_|UNAVAILABLE)?;
    let mut rows = stmt
        .query_map(params![c.id, after, before, PAGE + 1], message)
        .map_err(|_| UNAVAILABLE)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| UNAVAILABLE)?;
    drop(stmt);
    let more = rows.len() > PAGE;
    rows.truncate(PAGE);
    rows.reverse();
    let runs = rows
        .iter()
        .filter(|r| r["role"] == "assistant")
        .filter_map(|m| m["runId"].as_str())
        .chain(run.as_deref())
        .collect::<Vec<_>>();
    let progress = progress(&conn, &c.id, &runs)?;
    let last=conn.query_row(
        "SELECT status,agent_type,COALESCE(NULLIF(trim(actual_model),''),NULLIF(trim(requested_model),'')),started_at,stage,connection_id,id,handoff_json
         FROM agent_hub_runs WHERE conversation_id=?1 AND (?2 IS NULL OR id=?2) ORDER BY started_at DESC,id DESC LIMIT 1",
        params![c.id,run],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,
        r.get::<_,i64>(3)?,r.get::<_,String>(4)?,r.get::<_,String>(5)?,r.get::<_,String>(6)?,handoff_version(r.get(7)?)))
    ).optional().map_err(|_|UNAVAILABLE)?.unwrap_or_default();
    // 与桌面端一致，按运行时间判断方案交接。增量页可能没有任何新消息。
    let implementing_at: Option<i64> = conn
        .query_row(
            "SELECT max(started_at) FROM agent_hub_runs WHERE conversation_id=?1 AND stage='implementing'",
            [&c.id],
            |r| r.get(0),
        )
        .map_err(|_| UNAVAILABLE)?;
    drop(conn);
    let (status, agent, model, start, stage, connection, last_id, plan_version) = last;
    let elapsed = (run.is_some() && start > 0)
        .then(|| (chrono::Utc::now().timestamp_millis() - start).max(0));
    let models = if !rows.is_empty() || run.is_some() {
        store::read_models_cache(db)
    } else {
        vec![]
    };
    let label = |conn: &str, model: &str| {
        models
            .iter()
            .find(|m| m.connection_id == conn && m.id == model)
            .map(|m| m.display_name.trim())
            .filter(|s| !s.is_empty())
            .map(short)
    };
    for row in &mut rows {
        if row["role"] == "assistant" {
            row["modelLabel"] = json!(label(
                crate::data::text(row, "connection"),
                crate::data::text(row, "model")
            ));
            if let Some(p) = progress.get(crate::data::text(row, "runId")) {
                row["progress"] = p.clone();
            }
        }
    }
    let live = mask_secrets(&text);
    // 连续两轮可能产生相同正文和进度，不能用上一轮的摘要跳过新一轮首帧。
    let stamp_for = |value: &str| {
        hex::encode(
            Sha256::new()
                .chain_update(run.as_deref().unwrap_or_default())
                .chain_update([0])
                .chain_update(value)
                .finalize(),
        )
    };
    let stamp = stamp_for(&live);
    let live_progress = json!({"thinking":mask_secrets(&thinking),"activity":activity.as_deref().map(short),
        "handoffPlanVersion":plan_version,
        "compacting":manager.live_compacting_snapshot(&c.id).is_some(),"progress":run.as_ref().and_then(|r|progress.get(r))});
    let progress_stamp = stamp_for(&live_progress.to_string());
    let constraints = c
        .pinned_constraints
        .iter()
        .map(|p| json!({"id":p.id,"text":mask_secrets(&p.text),"sourceMsgId":p.source_msg_id}))
        .collect::<Vec<_>>();
    Ok(
        json!({"id":c.id,"title":mask_secrets(&c.title),"revision":c.revision,"messages":rows,"more":more,
        "mobileActions":true,"pinned":c.pinned,"constraints":constraints,"mode":c.mode,"permissionMode":c.permission_mode,
        "effort":c.active_effort,"fast":c.active_fast_mode,"execModel":c.exec_model_id,"execConnection":c.exec_connection_id,
        "planVersion":c.accepted_plan_version,"approvedPlan":c.accepted_plan_md.as_deref().map(|s|digest(mask_secrets(s.trim()))),
        "status":c.status,"model":c.active_model_id,"connection":c.active_connection_id,
        "runId":run,"lastRunId":last_id,"runStatus":status,"stamp":stamp,"startedAt":start,"stage":stage,"runConnection":connection,
        "latestImplementingAt":implementing_at,"elapsedMs":elapsed,
        "runAgentType":agent,"runModel":model.as_deref().map(short),"runLabel":label(&connection,model.as_deref().unwrap_or_default()),
        "progressStamp":progress_stamp,"liveProgress":(run.is_some() && body["progressStamp"].as_str()!=Some(&progress_stamp)).then_some(live_progress),
        "liveText":(body["stamp"].as_str()!=Some(&stamp)).then_some(live)}),
    )
}
