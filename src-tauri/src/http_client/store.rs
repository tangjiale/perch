use std::collections::{BTreeMap, HashSet};

use chrono::Utc;
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use uuid::Uuid;

use crate::credential_vault;
use crate::storage::Store;

use super::types::*;

const MAX_HISTORY_UNSTARRED: i64 = 200;
const GLOBAL_ENV_NAME: &str = "全局变量";

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn new_id() -> String {
    Uuid::now_v7().to_string()
}

fn collection_auth_purpose(id: &str) -> String {
    format!("http_collection_auth:{id}")
}

fn request_auth_purpose(id: &str) -> String {
    format!("http_request_auth:{id}")
}

fn env_secrets_purpose(id: &str) -> String {
    format!("http_env_secrets:{id}")
}

fn encrypt_auth(workspace: &str, purpose: &str, auth: &HttpAuth) -> Result<String, String> {
    let value = serde_json::to_value(auth).map_err(|e| e.to_string())?;
    credential_vault::encrypt_json(workspace, purpose, &value).map_err(|e| e.to_string())
}

fn decrypt_auth(workspace: &str, purpose: &str, raw: &str) -> HttpAuth {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return HttpAuth::default();
    }
    if let Ok(value) = credential_vault::decrypt_json(workspace, purpose, trimmed) {
        if let Ok(auth) = serde_json::from_value::<HttpAuth>(value) {
            return auth;
        }
    }
    serde_json::from_str::<HttpAuth>(trimmed).unwrap_or_default()
}

fn encrypt_env_secrets(
    workspace: &str,
    env_id: &str,
    secrets: &BTreeMap<String, String>,
) -> Result<String, String> {
    if secrets.is_empty() {
        return Ok(String::new());
    }
    let value = serde_json::to_value(secrets).map_err(|e| e.to_string())?;
    credential_vault::encrypt_json(workspace, &env_secrets_purpose(env_id), &value)
        .map_err(|e| e.to_string())
}

fn decrypt_env_secrets(workspace: &str, env_id: &str, raw: &str) -> BTreeMap<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return BTreeMap::new();
    }
    credential_vault::decrypt_json(workspace, &env_secrets_purpose(env_id), trimmed)
        .ok()
        .and_then(|v| serde_json::from_value::<BTreeMap<String, String>>(v).ok())
        .unwrap_or_default()
}

fn ensure_global_env_in_conn(conn: &Connection) -> Result<(), String> {
    let exists: Option<String> = conn
        .query_row(
            "SELECT id FROM http_environments WHERE is_global = 1 LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    if exists.is_some() {
        return Ok(());
    }
    let now = now_ms();
    conn.execute(
        "INSERT INTO http_environments(id,name,is_global,variables_json,secrets_encrypted,sort_order,revision,created_at,updated_at)
         VALUES(?1,?2,1,'[]','',0,1,?3,?3)",
        params![new_id(), GLOBAL_ENV_NAME, now],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn load_collections(conn: &Connection, workspace: &str) -> Result<Vec<HttpCollection>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id,parent_id,name,description,auth_json,headers_json,sort_order,revision,created_at,updated_at
             FROM http_collections ORDER BY sort_order ASC, created_at ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let auth_raw: String = r.get(4)?;
            let headers_raw: String = r.get(5)?;
            Ok(HttpCollection {
                auth: decrypt_auth(workspace, &collection_auth_purpose(&id), &auth_raw),
                headers: serde_json::from_str(&headers_raw).unwrap_or_default(),
                id,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                description: r.get(3)?,
                sort_order: r.get(6)?,
                revision: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn load_requests(conn: &Connection, workspace: &str) -> Result<Vec<HttpSavedRequest>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id,collection_id,name,method,url,params_json,headers_json,auth_json,body_json,tests_json,extracts_json,options_json,sort_order,revision,created_at,updated_at
             FROM http_requests ORDER BY sort_order ASC, created_at ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let params_raw: String = r.get(5)?;
            let headers_raw: String = r.get(6)?;
            let auth_raw: String = r.get(7)?;
            let body_raw: String = r.get(8)?;
            let tests_raw: String = r.get(9)?;
            let extracts_raw: String = r.get(10)?;
            let options_raw: String = r.get(11)?;
            Ok(HttpSavedRequest {
                auth: decrypt_auth(workspace, &request_auth_purpose(&id), &auth_raw),
                params: serde_json::from_str(&params_raw).unwrap_or_default(),
                headers: serde_json::from_str(&headers_raw).unwrap_or_default(),
                body: serde_json::from_str(&body_raw).unwrap_or_default(),
                tests: serde_json::from_str(&tests_raw).unwrap_or_default(),
                extracts: serde_json::from_str(&extracts_raw).unwrap_or_default(),
                options: serde_json::from_str(&options_raw).unwrap_or_default(),
                id,
                collection_id: r.get(1)?,
                name: r.get(2)?,
                method: r.get(3)?,
                url: r.get(4)?,
                sort_order: r.get(12)?,
                revision: r.get(13)?,
                created_at: r.get(14)?,
                updated_at: r.get(15)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn load_environments(conn: &Connection, workspace: &str) -> Result<Vec<HttpEnvironment>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id,name,is_global,variables_json,secrets_encrypted,sort_order,revision,created_at,updated_at
             FROM http_environments ORDER BY is_global DESC, sort_order ASC, created_at ASC",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let id: String = r.get(0)?;
            let vars_raw: String = r.get(3)?;
            let secrets_raw: String = r.get(4)?;
            let secrets = decrypt_env_secrets(workspace, &id, &secrets_raw);
            let mut variables: Vec<HttpEnvVariable> =
                serde_json::from_str(&vars_raw).unwrap_or_default();
            for var in &mut variables {
                if var.secret {
                    var.has_secret = secrets
                        .get(&var.id)
                        .is_some_and(|val| !val.is_empty());
                    var.value.clear();
                    var.keep_secret = var.has_secret;
                } else {
                    var.has_secret = false;
                    var.keep_secret = false;
                }
            }
            Ok(HttpEnvironment {
                id,
                name: r.get(1)?,
                is_global: r.get::<_, i64>(2)? != 0,
                variables,
                sort_order: r.get(5)?,
                revision: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

fn load_history(conn: &Connection) -> Result<Vec<HttpHistoryItem>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id,method,url,request_json,status,status_text,duration_ms,response_bytes,response_preview,starred,created_at
             FROM http_history ORDER BY starred DESC, created_at DESC LIMIT 200",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            let req_raw: String = r.get(3)?;
            let method: String = r.get(1)?;
            let url: String = r.get(2)?;
            let request: HttpRequestSnapshot =
                serde_json::from_str(&req_raw).unwrap_or_else(|_| HttpRequestSnapshot {
                    name: String::new(),
                    method: method.clone(),
                    url: url.clone(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    auth: HttpAuth::default(),
                    body: HttpBody::default(),
                    tests: Vec::new(),
                    extracts: Vec::new(),
                    options: HttpRequestOptions::default(),
                });
            Ok(HttpHistoryItem {
                id: r.get(0)?,
                method,
                url,
                request,
                status: r.get::<_, Option<i64>>(4)?.map(|s| s as u16),
                status_text: r.get(5)?,
                duration_ms: r.get(6)?,
                response_bytes: r.get(7)?,
                response_preview: r.get(8)?,
                starred: r.get::<_, i64>(9)? != 0,
                created_at: r.get(10)?,
            })
        })
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| e.to_string())?);
    }
    Ok(out)
}

pub fn load_workspace_state(store: &Store) -> Result<HttpWorkspaceState, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    ensure_global_env_in_conn(&conn)?;
    Ok(HttpWorkspaceState {
        collections: load_collections(&conn, &store.workspace_id)?,
        requests: load_requests(&conn, &store.workspace_id)?,
        environments: load_environments(&conn, &store.workspace_id)?,
        history: load_history(&conn)?,
    })
}

fn load_collection_by_id(
    conn: &Connection,
    workspace: &str,
    id: &str,
) -> Result<HttpCollection, String> {
    conn.query_row(
        "SELECT id,parent_id,name,description,auth_json,headers_json,sort_order,revision,created_at,updated_at
         FROM http_collections WHERE id=?1",
        params![id],
        |r| {
            let cid: String = r.get(0)?;
            let auth_raw: String = r.get(4)?;
            let headers_raw: String = r.get(5)?;
            Ok(HttpCollection {
                auth: decrypt_auth(workspace, &collection_auth_purpose(&cid), &auth_raw),
                headers: serde_json::from_str(&headers_raw).unwrap_or_default(),
                id: cid,
                parent_id: r.get(1)?,
                name: r.get(2)?,
                description: r.get(3)?,
                sort_order: r.get(6)?,
                revision: r.get(7)?,
                created_at: r.get(8)?,
                updated_at: r.get(9)?,
            })
        },
    )
    .map_err(|e| format!("读取集合失败：{e}"))
}

fn load_request_by_id(
    conn: &Connection,
    workspace: &str,
    id: &str,
) -> Result<HttpSavedRequest, String> {
    conn.query_row(
        "SELECT id,collection_id,name,method,url,params_json,headers_json,auth_json,body_json,tests_json,extracts_json,options_json,sort_order,revision,created_at,updated_at
         FROM http_requests WHERE id=?1",
        params![id],
        |r| {
            let rid: String = r.get(0)?;
            let params_raw: String = r.get(5)?;
            let headers_raw: String = r.get(6)?;
            let auth_raw: String = r.get(7)?;
            let body_raw: String = r.get(8)?;
            let tests_raw: String = r.get(9)?;
            let extracts_raw: String = r.get(10)?;
            let options_raw: String = r.get(11)?;
            Ok(HttpSavedRequest {
                auth: decrypt_auth(workspace, &request_auth_purpose(&rid), &auth_raw),
                params: serde_json::from_str(&params_raw).unwrap_or_default(),
                headers: serde_json::from_str(&headers_raw).unwrap_or_default(),
                body: serde_json::from_str(&body_raw).unwrap_or_default(),
                tests: serde_json::from_str(&tests_raw).unwrap_or_default(),
                extracts: serde_json::from_str(&extracts_raw).unwrap_or_default(),
                options: serde_json::from_str(&options_raw).unwrap_or_default(),
                id: rid,
                collection_id: r.get(1)?,
                name: r.get(2)?,
                method: r.get(3)?,
                url: r.get(4)?,
                sort_order: r.get(12)?,
                revision: r.get(13)?,
                created_at: r.get(14)?,
                updated_at: r.get(15)?,
            })
        },
    )
    .map_err(|e| format!("读取请求失败：{e}"))
}

fn load_environment_by_id(
    conn: &Connection,
    workspace: &str,
    id: &str,
) -> Result<HttpEnvironment, String> {
    conn.query_row(
        "SELECT id,name,is_global,variables_json,secrets_encrypted,sort_order,revision,created_at,updated_at
         FROM http_environments WHERE id=?1",
        params![id],
        |r| {
            let eid: String = r.get(0)?;
            let vars_raw: String = r.get(3)?;
            let secrets_raw: String = r.get(4)?;
            let secrets = decrypt_env_secrets(workspace, &eid, &secrets_raw);
            let mut variables: Vec<HttpEnvVariable> =
                serde_json::from_str(&vars_raw).unwrap_or_default();
            for var in &mut variables {
                if var.secret {
                    var.has_secret = secrets
                        .get(&var.id)
                        .is_some_and(|val| !val.is_empty());
                    var.value.clear();
                    var.keep_secret = var.has_secret;
                } else {
                    var.has_secret = false;
                    var.keep_secret = false;
                }
            }
            Ok(HttpEnvironment {
                id: eid,
                name: r.get(1)?,
                is_global: r.get::<_, i64>(2)? != 0,
                variables,
                sort_order: r.get(5)?,
                revision: r.get(6)?,
                created_at: r.get(7)?,
                updated_at: r.get(8)?,
            })
        },
    )
    .map_err(|e| format!("读取环境失败：{e}"))
}

pub fn save_collection(
    store: &Store,
    input: HttpCollectionInput,
) -> Result<HttpCollection, String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("集合名称不能为空".into());
    }
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = save_collection_tx(&tx, &store.workspace_id, name, &input)?;
    let out = load_collection_by_id(&tx, &store.workspace_id, &id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(out)
}

fn save_collection_tx(
    tx: &Transaction<'_>,
    workspace: &str,
    name: &str,
    input: &HttpCollectionInput,
) -> Result<String, String> {
    let now = now_ms();
    let headers_json = serde_json::to_string(&input.headers).map_err(|e| e.to_string())?;
    if let Some(existing_id) = input.id.as_deref().filter(|s| !s.trim().is_empty()) {
        let expected_rev = input.revision.ok_or("更新集合时缺少 revision")?;
        if input.parent_id.as_deref() == Some(existing_id) {
            return Err("集合不能设为自己的子文件夹".into());
        }
        let auth_enc = encrypt_auth(workspace, &collection_auth_purpose(existing_id), &input.auth)?;
        let changed = tx
            .execute(
                "UPDATE http_collections
                 SET parent_id=?1, name=?2, description=?3, auth_json=?4, headers_json=?5, sort_order=?6, revision=revision+1, updated_at=?7
                 WHERE id=?8 AND revision=?9",
                params![
                    input.parent_id,
                    name,
                    input.description,
                    auth_enc,
                    headers_json,
                    input.sort_order,
                    now,
                    existing_id,
                    expected_rev,
                ],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("集合已被其他操作修改或不存在，请刷新后重试".into());
        }
        Ok(existing_id.to_string())
    } else {
        let id = new_id();
        let auth_enc = encrypt_auth(workspace, &collection_auth_purpose(&id), &input.auth)?;
        tx.execute(
            "INSERT INTO http_collections(id,parent_id,name,description,auth_json,headers_json,sort_order,revision,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,1,?8,?8)",
            params![
                id,
                input.parent_id,
                name,
                input.description,
                auth_enc,
                headers_json,
                input.sort_order,
                now,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(id)
    }
}

pub fn delete_collection(store: &Store, id: &str, revision: i64) -> Result<(), String> {
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let changed = tx
        .execute(
            "DELETE FROM http_collections WHERE id=?1 AND revision=?2",
            params![id, revision],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("集合已被修改或不存在，请刷新后重试".into());
    }
    tx.commit().map_err(|e| e.to_string())
}

fn normalize_method(raw: &str) -> Result<String, String> {
    let upper = raw.trim().to_ascii_uppercase();
    if upper.is_empty()
        || upper.len() > 24
        || !upper.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err("HTTP 方法格式无效".into());
    }
    Ok(upper)
}

pub fn save_request(
    store: &Store,
    input: HttpSavedRequestInput,
) -> Result<HttpSavedRequest, String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("请求名称不能为空".into());
    }
    let method = normalize_method(&input.method)?;
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = save_request_tx(&tx, &store.workspace_id, name, &method, &input)?;
    let out = load_request_by_id(&tx, &store.workspace_id, &id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(out)
}

fn save_request_tx(
    tx: &Transaction<'_>,
    workspace: &str,
    name: &str,
    method: &str,
    input: &HttpSavedRequestInput,
) -> Result<String, String> {
    let now = now_ms();
    let params_json = serde_json::to_string(&input.params).map_err(|e| e.to_string())?;
    let headers_json = serde_json::to_string(&input.headers).map_err(|e| e.to_string())?;
    let body_json = serde_json::to_string(&input.body).map_err(|e| e.to_string())?;
    let tests_json = serde_json::to_string(&input.tests).map_err(|e| e.to_string())?;
    let extracts_json = serde_json::to_string(&input.extracts).map_err(|e| e.to_string())?;
    let options_json = serde_json::to_string(&input.options).map_err(|e| e.to_string())?;

    if let Some(existing_id) = input.id.as_deref().filter(|s| !s.trim().is_empty()) {
        let expected_rev = input.revision.ok_or("更新请求时缺少 revision")?;
        let auth_enc = encrypt_auth(workspace, &request_auth_purpose(existing_id), &input.auth)?;
        let changed = tx
            .execute(
                "UPDATE http_requests
                 SET collection_id=?1, name=?2, method=?3, url=?4, params_json=?5, headers_json=?6, auth_json=?7, body_json=?8, tests_json=?9, extracts_json=?10, options_json=?11, sort_order=?12, revision=revision+1, updated_at=?13
                 WHERE id=?14 AND revision=?15",
                params![
                    input.collection_id,
                    name,
                    method,
                    input.url,
                    params_json,
                    headers_json,
                    auth_enc,
                    body_json,
                    tests_json,
                    extracts_json,
                    options_json,
                    input.sort_order,
                    now,
                    existing_id,
                    expected_rev,
                ],
            )
            .map_err(|e| e.to_string())?;
        if changed == 0 {
            return Err("请求已被其他操作修改或不存在，请刷新后重试".into());
        }
        Ok(existing_id.to_string())
    } else {
        let id = new_id();
        let auth_enc = encrypt_auth(workspace, &request_auth_purpose(&id), &input.auth)?;
        tx.execute(
            "INSERT INTO http_requests(id,collection_id,name,method,url,params_json,headers_json,auth_json,body_json,tests_json,extracts_json,options_json,sort_order,revision,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,1,?14,?14)",
            params![
                id,
                input.collection_id,
                name,
                method,
                input.url,
                params_json,
                headers_json,
                auth_enc,
                body_json,
                tests_json,
                extracts_json,
                options_json,
                input.sort_order,
                now,
            ],
        )
        .map_err(|e| e.to_string())?;
        Ok(id)
    }
}

pub fn delete_request(store: &Store, id: &str, revision: i64) -> Result<(), String> {
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let changed = tx
        .execute(
            "DELETE FROM http_requests WHERE id=?1 AND revision=?2",
            params![id, revision],
        )
        .map_err(|e| e.to_string())?;
    if changed == 0 {
        return Err("请求已被修改或不存在，请刷新后重试".into());
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn save_environment(
    store: &Store,
    input: HttpEnvironmentInput,
) -> Result<HttpEnvironment, String> {
    let name = input.name.trim();
    if name.is_empty() {
        return Err("环境名称不能为空".into());
    }
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let now = now_ms();

    let (id, existing_secrets, existing_is_global) =
        if let Some(eid) = input.id.as_deref().filter(|s| !s.trim().is_empty()) {
            let expected_rev = input.revision.ok_or("更新环境时缺少 revision")?;
            let row: Option<(String, i64, i64)> = tx
                .query_row(
                    "SELECT secrets_encrypted, is_global, revision FROM http_environments WHERE id=?1",
                    params![eid],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()
                .map_err(|e| e.to_string())?;
            let Some((raw_sec, is_g, rev)) = row else {
                return Err("环境不存在，请刷新后重试".into());
            };
            if rev != expected_rev {
                return Err("环境已被其他操作修改，请刷新后重试".into());
            }
            (
                eid.to_string(),
                decrypt_env_secrets(&store.workspace_id, eid, &raw_sec),
                is_g != 0,
            )
        } else {
            (new_id(), BTreeMap::new(), input.is_global)
        };

    let mut sanitized_vars = Vec::with_capacity(input.variables.len());
    let mut new_secrets = BTreeMap::new();
    for mut var in input.variables {
        if var.id.trim().is_empty() {
            var.id = new_id();
        }
        if var.secret {
            let plaintext = if !var.value.is_empty() {
                var.value.clone()
            } else if var.keep_secret {
                existing_secrets.get(&var.id).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            if !plaintext.is_empty() {
                new_secrets.insert(var.id.clone(), plaintext);
                var.has_secret = true;
            } else {
                var.has_secret = false;
            }
            var.value.clear();
            var.keep_secret = var.has_secret;
        } else {
            var.has_secret = false;
            var.keep_secret = false;
        }
        sanitized_vars.push(var);
    }

    let vars_json = serde_json::to_string(&sanitized_vars).map_err(|e| e.to_string())?;
    let secrets_enc = encrypt_env_secrets(&store.workspace_id, &id, &new_secrets)?;

    if input.id.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        tx.execute(
            "UPDATE http_environments
             SET name=?1, is_global=?2, variables_json=?3, secrets_encrypted=?4, sort_order=?5, revision=revision+1, updated_at=?6
             WHERE id=?7",
            params![
                name,
                if existing_is_global { 1 } else { 0 },
                vars_json,
                secrets_enc,
                input.sort_order,
                now,
                id,
            ],
        )
        .map_err(|e| e.to_string())?;
    } else {
        tx.execute(
            "INSERT INTO http_environments(id,name,is_global,variables_json,secrets_encrypted,sort_order,revision,created_at,updated_at)
             VALUES(?1,?2,?3,?4,?5,?6,1,?7,?7)",
            params![
                id,
                name,
                if existing_is_global { 1 } else { 0 },
                vars_json,
                secrets_enc,
                input.sort_order,
                now,
            ],
        )
        .map_err(|e| e.to_string())?;
    }

    let out = load_environment_by_id(&tx, &store.workspace_id, &id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(out)
}

pub fn delete_environment(store: &Store, id: &str, revision: i64) -> Result<(), String> {
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let is_global: Option<i64> = tx
        .query_row(
            "SELECT is_global FROM http_environments WHERE id=?1 AND revision=?2",
            params![id, revision],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    match is_global {
        None => return Err("环境已被修改或不存在，请刷新后重试".into()),
        Some(1) => return Err("全局环境不可删除".into()),
        Some(_) => {}
    }
    tx.execute("DELETE FROM http_environments WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}

/// 合并全局变量与选中环境（同名时选中环境覆盖全局变量），仅在后端内存中使用。
pub fn resolve_env_map(
    store: &Store,
    environment_id: Option<&str>,
) -> Result<BTreeMap<String, String>, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    ensure_global_env_in_conn(&conn)?;
    let mut map = BTreeMap::new();

    let mut apply_row = |env_id: &str, vars_raw: &str, secrets_raw: &str| {
        let secrets = decrypt_env_secrets(&store.workspace_id, env_id, secrets_raw);
        let vars: Vec<HttpEnvVariable> = serde_json::from_str(vars_raw).unwrap_or_default();
        for var in vars {
            if !var.enabled || var.key.trim().is_empty() {
                continue;
            }
            let val = if var.secret {
                secrets.get(&var.id).cloned().unwrap_or_default()
            } else {
                var.value
            };
            map.insert(var.key.trim().to_string(), val);
        }
    };

    if let Some((gid, gvars, gsec)) = conn
        .query_row(
            "SELECT id,variables_json,secrets_encrypted FROM http_environments WHERE is_global=1 LIMIT 1",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    {
        apply_row(&gid, &gvars, &gsec);
    }

    if let Some(eid) = environment_id.filter(|s| !s.trim().is_empty()) {
        if let Some((id, vars, sec)) = conn
            .query_row(
                "SELECT id,variables_json,secrets_encrypted FROM http_environments WHERE id=?1 AND is_global=0",
                params![eid],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
        {
            apply_row(&id, &vars, &sec);
        }
    }

    Ok(map)
}

/// 沿 collection_id -> parent_id 向上回溯，合并祖先->子级公共 Headers 与首个非 inherit 的 Auth。
pub fn resolve_collection_chain(
    store: &Store,
    collection_id: Option<&str>,
) -> Result<(Option<HttpAuth>, Vec<HttpKvItem>), String> {
    let Some(start_id) = collection_id.filter(|s| !s.trim().is_empty()) else {
        return Ok((None, Vec::new()));
    };
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut chain = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor = Some(start_id.to_string());

    while let Some(cid) = cursor {
        if !seen.insert(cid.clone()) {
            break;
        }
        let row: Option<(Option<String>, String, String)> = conn
            .query_row(
                "SELECT parent_id, auth_json, headers_json FROM http_collections WHERE id=?1",
                params![cid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let Some((parent_id, auth_raw, headers_raw)) = row else {
            break;
        };
        let auth = decrypt_auth(&store.workspace_id, &collection_auth_purpose(&cid), &auth_raw);
        let headers: Vec<HttpKvItem> = serde_json::from_str(&headers_raw).unwrap_or_default();
        chain.push((auth, headers));
        cursor = parent_id;
    }

    let mut inherited_auth = None;
    for (auth, _) in &chain {
        if auth.kind != "inherit" && !auth.kind.is_empty() {
            inherited_auth = Some(auth.clone());
            break;
        }
    }
    let mut inherited_headers = Vec::new();
    for (_, headers) in chain.into_iter().rev() {
        for h in headers {
            if h.enabled && !h.key.trim().is_empty() {
                inherited_headers.push(h);
            }
        }
    }
    Ok((inherited_auth, inherited_headers))
}

pub fn apply_extracted_vars(
    store: &Store,
    environment_id: Option<&str>,
    extracted: &mut [HttpExtractedVar],
) -> Result<Vec<HttpEnvironment>, String> {
    if extracted.is_empty() {
        return Ok(Vec::new());
    }
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    ensure_global_env_in_conn(&conn)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;

    let target_row: Option<(String, String, String)> = if let Some(eid) =
        environment_id.filter(|s| !s.trim().is_empty())
    {
        tx.query_row(
            "SELECT id,variables_json,secrets_encrypted FROM http_environments WHERE id=?1",
            params![eid],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(|e| e.to_string())?
    } else {
        None
    };

    let (target_id, vars_raw, secrets_raw) = match target_row {
        Some(row) => row,
        None => tx
            .query_row(
                "SELECT id,variables_json,secrets_encrypted FROM http_environments WHERE is_global=1 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|e| e.to_string())?,
    };

    let mut vars: Vec<HttpEnvVariable> = serde_json::from_str(&vars_raw).unwrap_or_default();
    let mut secrets = decrypt_env_secrets(&store.workspace_id, &target_id, &secrets_raw);
    let mut changed = false;

    for item in extracted.iter_mut() {
        let key = item.target_var.trim();
        if key.is_empty() {
            item.applied = false;
            item.message = "目标变量名为空".into();
            continue;
        }
        if let Some(existing) = vars.iter_mut().find(|v| v.key.trim() == key) {
            if existing.secret {
                secrets.insert(existing.id.clone(), item.value.clone());
                existing.value.clear();
                existing.has_secret = !item.value.is_empty();
                existing.keep_secret = existing.has_secret;
            } else {
                existing.value = item.value.clone();
            }
            existing.enabled = true;
        } else {
            vars.push(HttpEnvVariable {
                id: new_id(),
                key: key.to_string(),
                value: item.value.clone(),
                secret: false,
                enabled: true,
                has_secret: false,
                keep_secret: false,
            });
        }
        item.applied = true;
        item.message = "已写入环境变量".into();
        changed = true;
    }

    if changed {
        let new_vars_json = serde_json::to_string(&vars).map_err(|e| e.to_string())?;
        let new_sec_enc = encrypt_env_secrets(&store.workspace_id, &target_id, &secrets)?;
        tx.execute(
            "UPDATE http_environments SET variables_json=?1, secrets_encrypted=?2, revision=revision+1, updated_at=?3 WHERE id=?4",
            params![new_vars_json, new_sec_enc, now_ms(), target_id],
        )
        .map_err(|e| e.to_string())?;
    }

    let envs = load_environments(&tx, &store.workspace_id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(envs)
}

pub fn insert_history(
    store: &Store,
    snapshot: &HttpRequestSnapshot,
    status: Option<u16>,
    status_text: Option<&str>,
    duration_ms: i64,
    response_bytes: usize,
    response_preview: &str,
) -> Result<HttpHistoryItem, String> {
    let mut sanitized = snapshot.clone();
    sanitized.auth = sanitized.auth.redacted();
    let req_json = serde_json::to_string(&sanitized).map_err(|e| e.to_string())?;
    let preview: String = response_preview.chars().take(1200).collect();
    let id = new_id();
    let now = now_ms();

    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute(
        "INSERT INTO http_history(id,method,url,request_json,status,status_text,duration_ms,response_bytes,response_preview,starred,created_at)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,0,?10)",
        params![
            id,
            sanitized.method,
            sanitized.url,
            req_json,
            status.map(i64::from),
            status_text,
            duration_ms,
            response_bytes as i64,
            preview,
            now,
        ],
    )
    .map_err(|e| e.to_string())?;

    tx.execute(
        "DELETE FROM http_history
         WHERE starred = 0 AND id NOT IN (
           SELECT id FROM http_history WHERE starred = 0 ORDER BY created_at DESC LIMIT ?1
         )",
        params![MAX_HISTORY_UNSTARRED],
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())?;

    Ok(HttpHistoryItem {
        id,
        method: sanitized.method.clone(),
        url: sanitized.url.clone(),
        request: sanitized,
        status,
        status_text: status_text.map(str::to_string),
        duration_ms,
        response_bytes: response_bytes as i64,
        response_preview: preview,
        starred: false,
        created_at: now,
    })
}

pub fn toggle_history_star(store: &Store, id: &str) -> Result<bool, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let current: Option<i64> = conn
        .query_row(
            "SELECT starred FROM http_history WHERE id=?1",
            params![id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(cur) = current else {
        return Err("历史记录不存在".into());
    };
    let next = if cur == 0 { 1 } else { 0 };
    conn.execute(
        "UPDATE http_history SET starred=?1 WHERE id=?2",
        params![next, id],
    )
    .map_err(|e| e.to_string())?;
    Ok(next != 0)
}

pub fn delete_history(store: &Store, id: &str) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute("DELETE FROM http_history WHERE id=?1", params![id])
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn clear_history(store: &Store, include_starred: bool) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    if include_starred {
        conn.execute("DELETE FROM http_history", [])
            .map_err(|e| e.to_string())?;
    } else {
        conn.execute("DELETE FROM http_history WHERE starred = 0", [])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn import_node_tx(
    tx: &Transaction<'_>,
    workspace: &str,
    parent_id: Option<&str>,
    node: &HttpImportCollectionNode,
    sort_order: i64,
) -> Result<(), String> {
    let name = node.name.trim();
    let final_name = if name.is_empty() { "导入集合" } else { name };
    let col_input = HttpCollectionInput {
        id: None,
        revision: None,
        parent_id: parent_id.map(str::to_string),
        name: final_name.to_string(),
        description: node.description.clone(),
        auth: node.auth.clone(),
        headers: node.headers.clone(),
        sort_order,
    };
    let col_id = save_collection_tx(tx, workspace, final_name, &col_input)?;

    for (idx, req) in node.requests.iter().enumerate() {
        let req_name = req.name.trim();
        let final_req_name = if req_name.is_empty() {
            "未命名请求"
        } else {
            req_name
        };
        let method = normalize_method(&req.method).unwrap_or_else(|_| "GET".to_string());
        let mut copy = req.clone();
        copy.id = None;
        copy.revision = None;
        copy.collection_id = Some(col_id.clone());
        copy.sort_order = idx as i64;
        save_request_tx(tx, workspace, final_req_name, &method, &copy)?;
    }

    for (idx, folder) in node.folders.iter().enumerate() {
        import_node_tx(tx, workspace, Some(&col_id), folder, idx as i64)?;
    }
    Ok(())
}

pub fn import_collections_batch(
    store: &Store,
    payload: HttpImportPayload,
) -> Result<HttpWorkspaceState, String> {
    if payload.collections.is_empty() {
        return Err("没有可导入的集合内容".into());
    }
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    ensure_global_env_in_conn(&conn)?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    for (idx, node) in payload.collections.iter().enumerate() {
        import_node_tx(&tx, &store.workspace_id, None, node, idx as i64)?;
    }
    let state = HttpWorkspaceState {
        collections: load_collections(&tx, &store.workspace_id)?,
        requests: load_requests(&tx, &store.workspace_id)?,
        environments: load_environments(&tx, &store.workspace_id)?,
        history: load_history(&tx)?,
    };
    tx.commit().map_err(|e| e.to_string())?;
    Ok(state)
}
