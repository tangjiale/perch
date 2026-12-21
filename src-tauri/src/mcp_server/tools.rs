use super::InFlightGuard;
use crate::zentao::{bug_history, bugs, users};
use crate::AppState;
use serde_json::{json, Value};
use tauri::{Emitter, Manager};

pub(super) const PROTOCOL_VERSIONS: [&str; 2] = ["2025-03-26", "2024-11-05"];

pub(super) fn tool_definitions() -> Value {
    json!([
        {
            "name": "zentao_list_bugs",
            "description": "查询当前工作空间缓存的禅道 BUG 列表（仅返回禅道来源，不含本地 BUG）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "status": {
                        "type": "string",
                        "enum": ["active", "resolved", "closed", "all"],
                        "default": "active",
                        "description": "按状态筛选，默认 active（待解决）。"
                    },
                    "query": {
                        "type": "string",
                        "description": "按标题、远程编号、项目名或产品名关键字模糊筛选。"
                    },
                    "limit": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": 100,
                        "default": 20,
                        "description": "最多返回条数，默认 20。"
                    }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "zentao_get_bug",
            "description": "获取指定禅道 BUG 的详情，并可选读取禅道历史记录（含创建人和指派人）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bug_id": {
                        "type": "string",
                        "description": "栖点内部 bug id 或禅道远程编号（如 \"1024\" 或 \"#1024\"）。"
                    },
                    "connection_id": {
                        "type": "string",
                        "description": "可选，当多个禅道连接存在相同远程编号时用于区分。"
                    },
                    "include_history": {
                        "type": "boolean",
                        "default": true,
                        "description": "是否同时读取远端操作历史，默认 true。"
                    }
                },
                "required": ["bug_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "zentao_list_bug_assignees",
            "description": "查询指定 BUG 对应禅道实例的可指派人员列表（账号与姓名）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bug_id": {
                        "type": "string",
                        "description": "栖点内部 bug id 或禅道远程编号。"
                    },
                    "connection_id": {
                        "type": "string",
                        "description": "可选，当多个禅道连接存在相同远程编号时用于区分。"
                    },
                    "query": {
                        "type": "string",
                        "description": "可选，按账号或姓名关键字过滤。"
                    }
                },
                "required": ["bug_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "zentao_resolve_bug",
            "description": "将禅道 BUG 标记为已解决。未传入 assigned_to 时默认指派给该 BUG 的创建人；复用栖点原有基线校验与乐观锁保护，不会自动重放结果未知的写请求。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bug_id": {
                        "type": "string",
                        "description": "栖点内部 bug id 或禅道远程编号。"
                    },
                    "connection_id": {
                        "type": "string",
                        "description": "可选，当多个禅道连接存在相同远程编号时用于区分。"
                    },
                    "resolution": {
                        "type": "string",
                        "enum": ["fixed", "notrepro", "bydesign", "duplicate", "external", "postponed", "willnotfix", "tostory"],
                        "default": "fixed",
                        "description": "解决方案，默认 fixed（已修复）。"
                    },
                    "resolved_build": {
                        "type": "string",
                        "default": "trunk",
                        "description": "解决版本（resolution 为 fixed 时使用，默认 trunk）。"
                    },
                    "duplicate_bug": {
                        "type": "string",
                        "description": "重复 BUG 的禅道编号（resolution 为 duplicate 时必填）。"
                    },
                    "assigned_to": {
                        "type": "string",
                        "description": "可选，解决后指派给的禅道账号；留空则默认指派给 BUG 创建人。"
                    },
                    "comment": {
                        "type": "string",
                        "description": "可选，操作备注。"
                    }
                },
                "required": ["bug_id"],
                "additionalProperties": false
            }
        },
        {
            "name": "zentao_assign_bug",
            "description": "指派禅道 BUG。未传入 assigned_to 时自动按历史解析「将此 BUG 指派给我的人」（若仅返回姓名则要求在人员列表中唯一匹配，重名时报错提示显式传入账号）；若无独立指派记录则回退创建人。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "bug_id": {
                        "type": "string",
                        "description": "栖点内部 bug id 或禅道远程编号。"
                    },
                    "connection_id": {
                        "type": "string",
                        "description": "可选，当多个禅道连接存在相同远程编号时用于区分。"
                    },
                    "assigned_to": {
                        "type": "string",
                        "description": "可选，目标禅道账号；留空则自动指派给将该 BUG 指派给我的人。"
                    },
                    "comment": {
                        "type": "string",
                        "description": "可选，操作备注。"
                    }
                },
                "required": ["bug_id"],
                "additionalProperties": false
            }
        }
    ])
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into(),
        },
    })
}

fn tool_text_result(text: String, is_error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text }],
        "isError": is_error,
    })
}

fn tool_json_ok(value: &Value) -> Value {
    let text = serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string());
    tool_text_result(text, false)
}

fn resolve_bug_record(
    snapshot: &Value,
    bug_id: &str,
    connection_id: Option<&str>,
) -> Result<Value, String> {
    let raw = bug_id.trim();
    if raw.is_empty() {
        return Err("bug_id 不能为空".into());
    }
    let remote = raw.strip_prefix('#').unwrap_or(raw).trim();
    let bugs = snapshot["bugs"]
        .as_array()
        .ok_or_else(|| "工作空间 BUG 快照无效".to_string())?;
    let candidates: Vec<&Value> = bugs
        .iter()
        .filter(|bug| bug["source"] != "local")
        .collect();
    if let Some(exact) = candidates
        .iter()
        .find(|bug| bug["id"].as_str() == Some(raw))
    {
        return Ok((*exact).clone());
    }
    let matches: Vec<&Value> = candidates
        .into_iter()
        .filter(|bug| {
            let remote_match = bug["remoteId"]
                .as_str()
                .map(|v| v == remote)
                .or_else(|| bug["remoteId"].as_u64().map(|n| n.to_string() == remote))
                .unwrap_or(false);
            let conn_match = match connection_id.filter(|s| !s.trim().is_empty()) {
                Some(conn) => bug["connectionId"].as_str() == Some(conn.trim()),
                None => true,
            };
            remote_match && conn_match
        })
        .collect();
    match matches.len() {
        0 => Err(format!("未找到对应的禅道 BUG（{raw}），请先在栖点同步 BUG 列表")),
        1 => Ok(matches[0].clone()),
        _ => Err(format!(
            "存在多个远程编号为 {remote} 的禅道 BUG，请传入 connection_id 或栖点内部 bug_id 指定"
        )),
    }
}

fn match_assignee(candidate: &str, people: &[users::Assignee]) -> Result<Option<String>, String> {
    let target = candidate.trim();
    if target.is_empty() {
        return Ok(None);
    }
    if let Some(exact) = people.iter().find(|p| p.account.trim() == target) {
        return Ok(Some(exact.account.clone()));
    }
    let matches: Vec<&users::Assignee> = people
        .iter()
        .filter(|p| p.realname.trim() == target)
        .collect();
    match matches.len() {
        0 => Ok(None),
        1 => Ok(Some(matches[0].account.clone())),
        _ => Err(format!(
            "人员「{target}」在禅道中存在重名，无法自动确定账号，请先调用 zentao_list_bug_assignees 核对后显式传入 assigned_to"
        )),
    }
}

fn has_assign_history(history: &Value) -> bool {
    history["entries"]
        .as_array()
        .is_some_and(|entries| {
            entries.iter().any(|entry| {
                entry["action"]
                    .as_str()
                    .is_some_and(|a| a.eq_ignore_ascii_case("assigned"))
                    || entry["changes"].as_array().is_some_and(|changes| {
                        changes.iter().any(|change| {
                            change["field"]
                                .as_str()
                                .is_some_and(|f| f.eq_ignore_ascii_case("assignedto"))
                        })
                    })
            })
        })
}

async fn resolve_creator_account(
    state: &AppState,
    bug: &Value,
    cached_history: Option<&Value>,
) -> Result<Option<String>, String> {
    if let Some(account) = bug["openedBy"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(Some(account.to_string()));
    }
    let id = bug["id"].as_str().ok_or("BUG 缺少内部 ID")?;
    let owned_history;
    let history = match cached_history {
        Some(h) => h,
        None => {
            owned_history = bug_history::read_bug_history(state, id.to_string()).await?;
            &owned_history
        }
    };
    if let Some(account) = history["createdByAccount"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Ok(Some(account.to_string()));
    }
    if let Some(name) = history["createdBy"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let people = users::read_bug_assignees(state, id.to_string()).await?;
        return match_assignee(name, &people);
    }
    Ok(None)
}

async fn resolve_default_assignee_for_mcp(
    state: &AppState,
    bug: &Value,
    action: &str,
    explicit: Option<&str>,
) -> Result<String, String> {
    if let Some(account) = explicit.map(str::trim).filter(|s| !s.is_empty()) {
        if account == "closed" {
            return Err("assigned_to 不能为 closed".into());
        }
        return Ok(account.to_string());
    }
    let id = bug["id"].as_str().ok_or("BUG 缺少内部 ID")?;
    if action == "resolve" {
        if let Some(creator) = resolve_creator_account(state, bug, None).await? {
            return Ok(creator);
        }
        if let Some(current) = bug["assignedTo"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(current.to_string());
        }
        return Err("未能自动确定创建人账号，请显式传入 assigned_to".into());
    }
    if action == "assign" {
        let history = bug_history::read_bug_history(state, id.to_string()).await?;
        if let Some(account) = history["assignedByAccount"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(account.to_string());
        }
        if let Some(name) = history["assignedBy"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let people = users::read_bug_assignees(state, id.to_string()).await?;
            return match_assignee(name, &people)?.ok_or_else(|| {
                format!(
                    "无法在禅道人员列表中唯一匹配指派人「{name}」，请显式传入 assigned_to"
                )
            });
        }
        let has_entries = history["entries"]
            .as_array()
            .is_some_and(|rows| !rows.is_empty());
        if has_entries && !has_assign_history(&history) {
            if let Some(creator) = resolve_creator_account(state, bug, Some(&history)).await? {
                return Ok(creator);
            }
        }
        return Err(
            "未能从历史记录确定「将此 BUG 指派给我的人」，请先调用 zentao_list_bug_assignees 核对后显式传入 assigned_to"
                .into(),
        );
    }
    Err(format!("不支持的默认指派动作：{action}"))
}

fn summarize_bug(bug: &Value) -> Value {
    json!({
        "id": bug["id"],
        "remoteId": bug["remoteId"],
        "connectionId": bug["connectionId"],
        "title": bug["title"],
        "status": bug["status"],
        "severity": bug["severity"],
        "priority": bug["priority"],
        "confirmed": bug["confirmed"],
        "assignedTo": bug["assignedTo"],
        "assignedToName": bug["assignedToName"],
        "openedBy": bug["openedBy"],
        "openedByName": bug["openedByName"],
        "productId": bug["productId"],
        "productName": bug["productName"],
        "projectId": bug["projectId"],
        "projectName": bug["projectName"],
        "openedDate": bug["openedDate"],
        "deadline": bug["deadline"],
        "resolution": bug["resolution"],
        "readOnly": bug["readOnly"],
        "resolvedByMe": bug["resolvedByMe"],
        "revision": bug["revision"],
    })
}

fn list_bugs_from_snapshot(snapshot: &Value, args: &Value) -> Result<Value, String> {
    let status = args["status"].as_str().unwrap_or("active").trim();
    if !["active", "resolved", "closed", "all"].contains(&status) {
        return Err("status 必须是 active、resolved、closed 或 all".into());
    }
    let query = args["query"].as_str().unwrap_or("").trim().to_lowercase();
    let limit = args["limit"].as_u64().unwrap_or(20).clamp(1, 100) as usize;
    let bugs = snapshot["bugs"]
        .as_array()
        .ok_or_else(|| "工作空间 BUG 快照无效".to_string())?;
    let mut items: Vec<Value> = bugs
        .iter()
        .filter(|bug| bug["source"] != "local")
        .filter(|bug| status == "all" || bug["status"].as_str() == Some(status))
        .filter(|bug| {
            if query.is_empty() {
                return true;
            }
            ["title", "remoteId", "projectName", "productName", "assignedToName"]
                .iter()
                .any(|key| {
                    bug[*key]
                        .as_str()
                        .is_some_and(|v| v.to_lowercase().contains(&query))
                })
        })
        .map(summarize_bug)
        .collect();
    let total = items.len();
    items.truncate(limit);
    Ok(json!({
        "total": total,
        "returned": items.len(),
        "bugs": items,
    }))
}

async fn call_tool(app: &tauri::AppHandle, name: &str, args: &Value) -> Result<Value, String> {
    let _guard = InFlightGuard::enter();
    let state = app.state::<AppState>();
    let (workspace, snapshot) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        (store.workspace_id.clone(), store.snapshot()?)
    };
    let conn_id = args["connection_id"].as_str();
    match name {
        "zentao_list_bugs" => list_bugs_from_snapshot(&snapshot, args),
        "zentao_get_bug" => {
            let bug_id = args["bug_id"].as_str().ok_or("缺少参数 bug_id")?;
            let bug = resolve_bug_record(&snapshot, bug_id, conn_id)?;
            let include_history = args["include_history"].as_bool().unwrap_or(true);
            let mut result = json!({
                "bug": bug,
            });
            if include_history {
                let id = bug["id"].as_str().ok_or("BUG 缺少内部 ID")?;
                match bug_history::read_bug_history(&state, id.to_string()).await {
                    Ok(history) => result["history"] = history,
                    Err(err) => result["historyError"] = json!(err),
                }
            }
            Ok(result)
        }
        "zentao_list_bug_assignees" => {
            let bug_id = args["bug_id"].as_str().ok_or("缺少参数 bug_id")?;
            let bug = resolve_bug_record(&snapshot, bug_id, conn_id)?;
            let id = bug["id"].as_str().ok_or("BUG 缺少内部 ID")?;
            let query = args["query"].as_str().unwrap_or("").trim().to_lowercase();
            let people = users::read_bug_assignees(&state, id.to_string()).await?;
            let filtered: Vec<Value> = people
                .into_iter()
                .filter(|p| {
                    query.is_empty()
                        || p.account.to_lowercase().contains(&query)
                        || p.realname.to_lowercase().contains(&query)
                })
                .map(|p| json!({ "account": p.account, "realname": p.realname }))
                .collect();
            Ok(json!({
                "bugId": bug["id"],
                "remoteId": bug["remoteId"],
                "count": filtered.len(),
                "assignees": filtered,
            }))
        }
        "zentao_resolve_bug" => {
            let bug_id = args["bug_id"].as_str().ok_or("缺少参数 bug_id")?;
            let bug = resolve_bug_record(&snapshot, bug_id, conn_id)?;
            let id = bug["id"].as_str().ok_or("BUG 缺少内部 ID")?.to_string();
            let revision = bug["revision"].as_i64().ok_or("BUG 缺少 revision 版本号")?;
            let resolution = args["resolution"].as_str().unwrap_or("fixed").trim();
            let comment = args["comment"].as_str().unwrap_or("");
            let assigned_to =
                resolve_default_assignee_for_mcp(&state, &bug, "resolve", args["assigned_to"].as_str())
                    .await?;
            let mut payload = json!({
                "resolution": resolution,
                "assignedTo": assigned_to,
                "comment": comment,
            });
            if resolution == "fixed" {
                let build = args["resolved_build"].as_str().unwrap_or("trunk").trim();
                payload["resolvedBuild"] = json!(if build.is_empty() { "trunk" } else { build });
            }
            if resolution == "duplicate" {
                let dup = args["duplicate_bug"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or("resolution 为 duplicate 时必须提供 duplicate_bug")?;
                let dup_num = dup
                    .parse::<u64>()
                    .map_err(|_| "duplicate_bug 必须是正整数编号")?;
                payload["duplicateBug"] = json!(dup_num);
            }
            let updated =
                bugs::transition_bug(&state, id, revision, "resolve".into(), payload).await?;
            let _ = app.emit("zentao-updated", json!({ "workspaceId": workspace }));
            Ok(json!({
                "action": "resolve",
                "assignedTo": assigned_to,
                "resolution": resolution,
                "bug": summarize_bug(&updated),
            }))
        }
        "zentao_assign_bug" => {
            let bug_id = args["bug_id"].as_str().ok_or("缺少参数 bug_id")?;
            let bug = resolve_bug_record(&snapshot, bug_id, conn_id)?;
            let id = bug["id"].as_str().ok_or("BUG 缺少内部 ID")?.to_string();
            let revision = bug["revision"].as_i64().ok_or("BUG 缺少 revision 版本号")?;
            let comment = args["comment"].as_str().unwrap_or("");
            let assigned_to =
                resolve_default_assignee_for_mcp(&state, &bug, "assign", args["assigned_to"].as_str())
                    .await?;
            let payload = json!({
                "assignedTo": assigned_to,
                "comment": comment,
            });
            let updated =
                bugs::transition_bug(&state, id, revision, "assign".into(), payload).await?;
            let _ = app.emit("zentao-updated", json!({ "workspaceId": workspace }));
            Ok(json!({
                "action": "assign",
                "assignedTo": assigned_to,
                "bug": summarize_bug(&updated),
            }))
        }
        _ => Err(format!("未知工具：{name}")),
    }
}

pub(super) fn handle_meta_request(msg: &Value) -> Result<Option<Value>, Value> {
    let Some(obj) = msg.as_object() else {
        return Err(jsonrpc_err(Value::Null, -32600, "无效的 JSON-RPC 请求"));
    };
    if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        return Err(jsonrpc_err(id, -32600, "仅支持 JSON-RPC 2.0"));
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        let id = obj.get("id").cloned().unwrap_or(Value::Null);
        return Err(jsonrpc_err(id, -32600, "缺少有效的 method 字段"));
    };
    let id = obj.get("id").cloned();
    if id.is_none() || method.starts_with("notifications/") {
        return Ok(None);
    }
    let id = id.unwrap();
    match method {
        "initialize" => {
            let requested = obj
                .get("params")
                .and_then(|p| p.get("protocolVersion"))
                .and_then(Value::as_str);
            let version = requested
                .filter(|v| PROTOCOL_VERSIONS.contains(v))
                .unwrap_or(PROTOCOL_VERSIONS[0]);
            Ok(Some(jsonrpc_ok(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": "perch-mcp",
                        "title": "栖点（Perch）禅道 BUG MCP 服务",
                        "version": env!("CARGO_PKG_VERSION"),
                    },
                    "instructions": "栖点本地 MCP 服务，提供禅道 BUG 查询、解决与指派工具。zentao_resolve_bug 未传 assigned_to 时默认指派给创建人；zentao_assign_bug 未传 assigned_to 时默认指派给将该 BUG 指派给我的人。"
                }),
            )))
        }
        "ping" => Ok(Some(jsonrpc_ok(id, json!({})))),
        "tools/list" => Ok(Some(jsonrpc_ok(id, json!({ "tools": tool_definitions() })))),
        "tools/call" => Err(Value::Null), // sentinel: needs async app context
        _ => Ok(Some(jsonrpc_err(
            id,
            -32601,
            format!("不支持的方法：{method}"),
        ))),
    }
}

async fn handle_single(app: &tauri::AppHandle, msg: &Value) -> Option<Value> {
    match handle_meta_request(msg) {
        Ok(resp) => resp,
        Err(sentinel) if sentinel.is_null() => {
            let id = msg.get("id").cloned().unwrap_or(Value::Null);
            let params = msg.get("params").unwrap_or(&Value::Null);
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(jsonrpc_err(id, -32602, "tools/call 缺少工具名称 name"));
            };
            let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            if !args.is_object() {
                return Some(jsonrpc_err(id, -32602, "tools/call arguments 必须是 JSON 对象"));
            }
            let result = match call_tool(app, name, &args).await {
                Ok(value) => tool_json_ok(&value),
                Err(message) => tool_text_result(message, true),
            };
            Some(jsonrpc_ok(id, result))
        }
        Err(err_resp) => Some(err_resp),
    }
}

pub(super) async fn handle_jsonrpc(app: &tauri::AppHandle, payload: &Value) -> Option<Value> {
    if let Some(batch) = payload.as_array() {
        if batch.is_empty() {
            return Some(jsonrpc_err(Value::Null, -32600, "批量请求不能为空"));
        }
        let mut responses = Vec::new();
        for item in batch {
            if let Some(resp) = handle_single(app, item).await {
                responses.push(resp);
            }
        }
        return if responses.is_empty() {
            None
        } else {
            Some(Value::Array(responses))
        };
    }
    handle_single(app, payload).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_bug_by_internal_id_or_remote_id_with_disambiguation() {
        let snapshot = json!({
            "bugs": [
                { "id": "local-1", "source": "local", "remoteId": "10", "connectionId": "c1" },
                { "id": "zt-a", "source": "zentao", "remoteId": "10", "connectionId": "c1", "title": "A" },
                { "id": "zt-b", "source": "zentao", "remoteId": "10", "connectionId": "c2", "title": "B" },
                { "id": "zt-c", "source": "zentao", "remoteId": "42", "connectionId": "c1", "title": "C" }
            ]
        });
        assert_eq!(resolve_bug_record(&snapshot, "zt-a", None).unwrap()["id"], "zt-a");
        assert_eq!(resolve_bug_record(&snapshot, "#42", None).unwrap()["id"], "zt-c");
        assert!(resolve_bug_record(&snapshot, "10", None).is_err());
        assert_eq!(
            resolve_bug_record(&snapshot, "10", Some("c2")).unwrap()["id"],
            "zt-b"
        );
        assert!(resolve_bug_record(&snapshot, "999", None).is_err());
    }

    #[test]
    fn assignee_matching_rejects_ambiguous_realname() {
        let people = vec![
            users::Assignee {
                account: "boss".into(),
                realname: "负责人".into(),
            },
            users::Assignee {
                account: "dup1".into(),
                realname: "重名".into(),
            },
            users::Assignee {
                account: "dup2".into(),
                realname: "重名".into(),
            },
        ];
        assert_eq!(
            match_assignee("boss", &people).unwrap(),
            Some("boss".into())
        );
        assert_eq!(
            match_assignee("负责人", &people).unwrap(),
            Some("boss".into())
        );
        assert_eq!(match_assignee("无人", &people).unwrap(), None);
        assert!(match_assignee("重名", &people).is_err());
    }

    #[test]
    fn list_bugs_filters_local_and_respects_status_and_limit() {
        let snapshot = json!({
            "bugs": [
                { "id": "l1", "source": "local", "status": "active", "title": "本地" },
                { "id": "b1", "source": "zentao", "status": "active", "remoteId": "1", "title": "登录失败" },
                { "id": "b2", "source": "zentao", "status": "resolved", "remoteId": "2", "title": "登录样式" },
                { "id": "b3", "source": "zentao", "status": "active", "remoteId": "3", "title": "导出超时" }
            ]
        });
        let active = list_bugs_from_snapshot(&snapshot, &json!({ "status": "active" })).unwrap();
        assert_eq!(active["total"], 2);
        let filtered =
            list_bugs_from_snapshot(&snapshot, &json!({ "status": "all", "query": "登录", "limit": 1 }))
                .unwrap();
        assert_eq!(filtered["total"], 2);
        assert_eq!(filtered["returned"], 1);
    }

    #[test]
    fn meta_requests_handle_initialize_ping_list_and_notifications() {
        let init = handle_meta_request(&json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "initialize",
            "params": { "protocolVersion": "2024-11-05" }
        }))
        .unwrap()
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2024-11-05");

        let tools = handle_meta_request(&json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/list"
        }))
        .unwrap()
        .unwrap();
        assert_eq!(tools["result"]["tools"].as_array().unwrap().len(), 5);

        assert!(handle_meta_request(&json!({
            "jsonrpc": "2.0",
            "method": "notifications/initialized"
        }))
        .unwrap()
        .is_none());

        let unknown = handle_meta_request(&json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "unknown/method"
        }))
        .unwrap()
        .unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }
}
