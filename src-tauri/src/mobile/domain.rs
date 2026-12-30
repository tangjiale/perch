//! 只暴露工作项，禁止客户端传任意实体名或原生命令。
use super::*;
use crate::{data::text, local_bugs, meetings, requirements, zentao};
use std::collections::HashMap;
use tauri::State;

// 轮询只读摘要，不能经 meetings::read 加载全文、转录或录音内容。
fn meeting_summaries(store: &Store) -> Result<Value, String> {
    let conn = store.conn.lock().map_err(|_| UNAVAILABLE)?;
    let mut query=conn.prepare(
        "SELECT m.id, m.revision, json_extract(m.data,'$.title'),
                json_extract(m.data,'$.createdAt'), json_extract(m.data,'$.updatedAt'),
                COALESCE((SELECT SUM(duration_ms) FROM meeting_audio_chunks WHERE meeting_id=m.id),0)
         FROM meetings m ORDER BY 5 DESC,m.id LIMIT 501"
    ).map_err(|_|"无法读取会议摘要")?;
    let rows=query.query_map([],|r|Ok(json!({
        "id":r.get::<_,String>(0)?, "revision":r.get::<_,i64>(1)?, "title":r.get::<_,String>(2)?,
        "createdAt":r.get::<_,Option<i64>>(3)?, "updatedAt":r.get::<_,Option<i64>>(4)?,
        "durationMs":r.get::<_,i64>(5)?
    }))).map_err(|_|"无法读取会议摘要")?;
    rows.collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
        .map_err(|_| "会议摘要无效".into())
}

// 仅向手机暴露删除入口提示，真正删除仍由禅道模块核验实时账号、创建人和版本。
fn decorate_bug(store: &Store, item: &mut Value, cache: &mut HashMap<String, String>) {
    let connection = text(item, "connectionId");
    let account = cache.entry(connection.to_owned()).or_insert_with(|| {
        let Ok(c) = store.entity("connection", connection) else {
            return String::new();
        };
        if c["enabled"] == false {
            return String::new();
        }
        let sync = text(&c, "syncAccount").trim();
        if sync.is_empty() {
            text(&c, "loginAccount").trim().to_owned()
        } else {
            sync.to_owned()
        }
    });
    let can_delete = !account.is_empty() && account.as_str() == text(item, "openedBy").trim();
    item["canDelete"] = json!(can_delete);
    item["source"] = json!("zentao");
}

fn list(store: &Store, kind: &str) -> Result<Value, String> {
    let w = &store.workspace_id;
    let table = match kind {
        "meeting" => return meeting_summaries(store),
        "requirement" => return requirements::list(store, w).map(Value::Array),
        "project" => "projects",
        "bug" => "bugs",
        "task" => "tasks",
        _ => return Err("无效列表".into()),
    };
    let conn = store.conn.lock().map_err(|_| UNAVAILABLE)?;
    let mut q = conn
        .prepare(&format!("SELECT data FROM {table} ORDER BY rowid DESC"))
        .map_err(|_| "读取列表失败")?;
    let mut rows = q.query([]).map_err(|_| "读取列表失败")?;
    let mut items = Vec::new();
    let mut total = 0;
    while let Some(row) = rows.next().map_err(|_| "读取列表失败")? {
        let raw: String = row.get(0).map_err(|_| "记录损坏")?;
        total += raw.len();
        if total > 64 * 1024 * 1024 {
            return Err("列表内容超过容量限制".into());
        }
        let mut item: Value = serde_json::from_str(&raw).map_err(|_| "记录损坏")?;
        if kind == "project" {
            item = json!({
                "id":item["id"], "name":item["name"], "source":item["source"],
                "connectionId":item["connectionId"], "remoteId":item["remoteId"]
            });
        }
        items.push(item);
    }
    if kind == "bug" {
        let local = local_bugs::list(&conn)?;
        drop(rows);
        drop(q);
        drop(conn);
        let mut accounts = HashMap::new();
        for item in &mut items {
            decorate_bug(store, item, &mut accounts)
        }
        items.extend(local)
    }
    Ok(Value::Array(items))
}

fn get(store: &Store, kind: &str, id: &str) -> Result<Value, String> {
    if id.is_empty() {
        return Err("缺少记录标识".into());
    }
    match kind {
        "task" => store.entity("task", id),
        "bug" if !id.starts_with("local-bug-") => {
            let mut v = store.entity("bug", id)?;
            decorate_bug(store, &mut v, &mut HashMap::new());
            Ok(v)
        }
        "meeting" | "bug" | "requirement" => {
            let conn = store.conn.lock().map_err(|_| UNAVAILABLE)?;
            match kind {
                "meeting" => meetings::read(&conn, id),
                "requirement" => requirements::detail(&conn, id),
                _ => {
                    let raw: String = conn
                        .query_row("SELECT data FROM local_bugs WHERE id=?1", [id], |r| {
                            r.get(0)
                        })
                        .map_err(|_| "本地 BUG 不存在")?;
                    serde_json::from_str(&raw).map_err(|_| "本地 BUG 记录损坏".into())
                }
            }
        }
        _ => Err("不支持读取该类型".into()),
    }
}

// 修改只接收白名单字段。原始关联、附件和未提交字段均从当前版本补全。
fn draft(store: &Store, kind: &str, patch: &Value) -> Result<Value, String> {
    let revision = patch
        .get("revision")
        .map_or(Some(0), Value::as_i64)
        .filter(|r| *r >= 0)
        .ok_or("无效版本")?;
    let id = text(patch, "id");
    if revision == 0 && kind == "task" {
        if patch["source"] == "zentao" {
            return Err("禅道执行只能通过关联项目创建".into());
        }
        if id.is_empty() && !text(patch, "projectId").is_empty() {
            return Err("关联项目的任务需要稳定草稿标识".into());
        }
    }
    let mut item = if revision > 0 {
        let existing = get(store, kind, id)?;
        if existing["revision"] != revision {
            return Err("记录已变化，请刷新后重试".into());
        }
        existing
    } else {
        let id = if id.is_empty() {
            uuid::Uuid::now_v7().to_string()
        } else {
            id.to_owned()
        };
        if !uuid::Uuid::parse_str(&id).is_ok_and(|u| !u.is_nil() && u.to_string() == id) {
            return Err("新记录需要有效 UUID".into());
        }
        let mut v = match kind {
            "task" => {
                json!({"source":"local","notes":"","sortOrder":chrono::Utc::now().timestamp_millis(),"priority":"normal","status":"todo"})
            }
            "bug" => {
                json!({"source":"local","steps":"","bugType":"codeerror","priority":3,"severity":3,"status":"active"})
            }
            "meeting" => json!({"revision":0,"speakerNames":{},"segments":[]}),
            "requirement" => {
                json!({"description":"","attachments":[],"priority":"normal","revision":0})
            }
            _ => return Err("无效记录类型".into()),
        };
        v["id"] = json!(id);
        v
    };
    let fields: &[&str] = match kind {
        "meeting" => &["title", "context", "segments", "speakerNames"],
        "requirement" => &[
            "title",
            "description",
            "priority",
            "projectId",
            "estimatedStart",
            "attachments",
        ],
        "task" => &[
            "title",
            "notes",
            "priority",
            "status",
            "schedule",
            "projectId",
            "reminder",
            "closedWithoutCompletion",
            "boardBeforeId",
        ],
        "bug" if item["source"] == "local" => &[
            "title",
            "steps",
            "stepsFormat",
            "bugType",
            "severity",
            "priority",
            "deadline",
            "status",
        ],
        "bug" => &[
            "title",
            "steps",
            "severity",
            "priority",
            "assignedTo",
            "status",
        ],
        _ => return Err("无效记录类型".into()),
    };
    for key in fields {
        if let Some(v) = patch.get(*key) {
            if kind == "meeting" && *key == "context" && revision > 0 {
                let partial = v.as_object().ok_or("会议资料格式无效")?;
                item["context"]
                    .as_object_mut()
                    .ok_or("会议资料格式无效")?
                    .extend(partial.clone());
            } else {
                item[*key] = v.clone();
            }
        }
    }
    if kind == "task" {
        if !matches!(
            text(&item, "status"),
            "todo" | "doing" | "suspended" | "done"
        ) {
            return Err("任务状态无效".into());
        }
        if let Some(schedule) = patch.get("schedule").filter(|s| !s.is_null()) {
            if text(schedule, "timezone").parse::<chrono_tz::Tz>().is_err() {
                return Err("任务排期时区无效".into());
            }
        }
        if !matches!(text(&item, "priority"), "low" | "normal" | "high")
            || !item["notes"].is_string()
        {
            return Err("任务优先级或备注格式无效".into());
        }
        if let Some(origin) = patch.get("requirementOrigin") {
            let req = get(store, "requirement", text(&item, "id"))?;
            if req["revision"] != origin["revision"] || revision != 0 {
                return Err("需求已变化，请刷新".into());
            }
            item["requirementOrigin"] =
                json!({"id":req["id"],"revision":req["revision"],"workspaceId":store.workspace_id});
            item["attachments"] = req["attachments"].clone();
            if let Some(project) = item["projectId"].as_str() {
                if store.entity("project", project)?["source"] == "zentao" {
                    prepare_execution_images(&mut item)?;
                }
            }
        }
    }
    Ok(item)
}

// 新执行没有可供上传的远端 ID。与桌面端一样，只提交文字说明，图片随任务在本地落库。
fn prepare_execution_images(item: &mut Value) -> Result<(), String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let notes = text(item, "notes");
    if !notes.to_ascii_lowercase().contains("data:image/") {
        return Ok(());
    }
    let parsed = crate::bug_steps::HtmlSteps::parse(notes)?;
    let files = item["attachments"].as_array_mut().ok_or("附件列表无效")?;
    let html = parsed.render_image_labels(|index, image| {
        let name = format!("需求图片-{}.{}", index + 1, image.extension);
        files.push(json!({
            "name":name,
            "dataUrl":format!("data:application/octet-stream;base64,{}", STANDARD.encode(&image.bytes))
        }));
        format!("[{name}，保存在栖点本地]")
    });
    if html.to_ascii_lowercase().contains("data:image/") {
        return Err("请移除备注中无法转换的图片数据".into());
    }
    item["notes"] = json!(html);
    Ok(())
}

fn save_local(store: &Store, kind: &str, mut item: Value) -> Result<Value, String> {
    let w = &store.workspace_id;
    match kind {
        "meeting" => meetings::save(store, w, item),
        "requirement" => {
            let id = text(&item, "id").to_string();
            let input = serde_json::from_value(item).map_err(|_| "需求格式无效")?;
            requirements::save(store, w, input)?;
            get(store, kind, &id)
        }
        "bug" => {
            let id = text(&item, "id")
                .trim_start_matches("local-bug-")
                .to_string();
            item["id"] = json!(id);
            item.as_object_mut().ok_or("BUG 格式无效")?.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "id" | "revision"
                        | "title"
                        | "steps"
                        | "stepsFormat"
                        | "bugType"
                        | "severity"
                        | "priority"
                        | "deadline"
                        | "status"
                )
            });
            let input: local_bugs::LocalBugInput =
                serde_json::from_value(item).map_err(|_| "本地 BUG 格式无效")?;
            local_bugs::save(store, local_bugs::prepare_mobile(input)?)
        }
        _ => Err("无效记录类型".into()),
    }
}

// 只在响应中关联原草稿。远端创建成功后若同步先导入，保存会返回已导入的本地 ID。
fn task_response(mut saved: Value, draft_id: &str) -> Value {
    if !draft_id.is_empty() && saved["id"] != draft_id {
        saved["draftId"] = json!(draft_id);
    }
    saved
}

pub(super) async fn dispatch(
    state: State<'_, AppState>,
    path: &str,
    body: Value,
) -> Result<Value, String> {
    let kind = text(&body, "kind");
    let patch = &body["item"];
    let id = text(patch, "id");
    let rev = || {
        patch["revision"]
            .as_i64()
            .filter(|n| *n > 0)
            .ok_or("请携带记录版本")
    };
    // 旧桌面会拒绝未知 action，旧手机也不能仅靠 projectId 触发远端创建。
    let create_execution = kind == "task" && body["action"] == "createExecution";
    if path == "/save" && create_execution {
        if patch["revision"].as_i64() != Some(0) || body.get("payload").is_some() {
            return Err("新建禅道执行需明确提交版本为 0 的任务草稿".into());
        }
    } else if path == "/save"
        && body.get("action").is_some()
        && (kind != "bug"
            || !matches!(
                text(&body, "action"),
                "assign" | "confirm" | "activate" | "resolve" | "close"
            )
            || body.get("payload").is_some_and(|v| !v.is_object()))
    {
        return Err("无效的操作或参数".into());
    }
    let workspace = {
        let store = state.store.lock().map_err(|_| UNAVAILABLE)?;
        match path {
            "/list" => return list(&store, kind),
            "/get" => return get(&store, kind, text(&body, "id")),
            "/audio" => return meetings::upload::audio(&store, &body),
            "/chunk" => return meetings::upload::push(&store, &body),
            "/finish" => return meetings::upload::finish(&store, &body),
            _ => store.workspace_id.clone(),
        }
    };
    match path {
        "/task-image" | "/bug-image" => {
            let record_id = text(&body, "id");
            let source = text(&body, "source");
            if record_id.trim().is_empty() || source.trim().is_empty() {
                return Err("缺少记录标识或图片引用".into());
            }
            // 分别核验所属记录及原文引用，不能借用另一类记录的附件权限。
            if path == "/bug-image" {
                zentao::media::zentao_bug_image_read(state, record_id.into(), source.into()).await
            } else {
                zentao::media::zentao_task_image_read(state, record_id.into(), source.into()).await
            }
        }
        "/delete" => {
            let revision = rev()?;
            match kind {
                "meeting" => {
                    meetings::meeting_delete(state, workspace, id.to_owned(), revision, None)?
                }
                "task" => zentao::delete_task(&state, id, Some(revision)).await?,
                "requirement" => {
                    requirements::delete_requirement(state, workspace, id.to_owned(), revision)?
                }
                "bug" if id.starts_with("local-bug-") => {
                    local_bugs::local_bug_delete(state, workspace, id.to_owned(), revision).await?
                }
                "bug" => zentao::bugs::delete_bug(&state, id.to_owned(), revision).await?,
                _ => return Err("无效删除类型".into()),
            }
            Ok(json!({"ok":true}))
        }
        "/bug-options" => {
            zentao::bug_create::zentao_bug_create_options(
                state,
                workspace,
                text(&body, "projectId").into(),
            )
            .await
        }
        "/bug-assignees" => zentao::users::read_bug_assignees(&state, text(&body, "id").into())
            .await
            .map(|r| json!(r)),
        "/bug-history" => {
            zentao::bug_history::read_bug_history(&state, text(&body, "id").into()).await
        }
        "/save" if kind == "bug" && body.get("action").is_some() => {
            zentao::bugs::transition_bug(
                &state,
                id.into(),
                rev()?,
                text(&body, "action").into(),
                body.get("payload").cloned().unwrap_or_else(|| json!({})),
            )
            .await
        }
        "/save"
            if kind == "bug"
                && patch["source"] == "zentao"
                && patch.get("revision").is_none_or(|r| r == 0) =>
        {
            let mut fields = patch.clone();
            fields
                .as_object_mut()
                .ok_or("BUG 格式无效")?
                .retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "id" | "title"
                            | "steps"
                            | "stepsFormat"
                            | "bugType"
                            | "severity"
                            | "priority"
                            | "deadline"
                            | "projectId"
                            | "productId"
                            | "executionId"
                            | "assignedTo"
                            | "openedBuild"
                            | "mailto"
                    )
                });
            zentao::bug_create::zentao_bug_create(state, workspace, fields).await
        }
        "/save" if patch.is_object() => {
            let item = {
                let store = state.store.lock().map_err(|_| UNAVAILABLE)?;
                let item = draft(&store, kind, patch)?;
                if kind == "task" && patch["revision"].as_i64().unwrap_or(0) == 0 {
                    let remote = match &item["projectId"] {
                        Value::Null => false,
                        Value::String(project) => {
                            store.entity("project", project)?["source"] == "zentao"
                        }
                        _ => return Err("项目标识无效".into()),
                    };
                    if remote != create_execution {
                        return Err("请核对项目并明确确认是否新建禅道执行".into());
                    }
                }
                if kind != "task" && !(kind == "bug" && item["source"] == "zentao") {
                    return save_local(&store, kind, item);
                }
                item
            };
            if kind == "task" {
                let saved = zentao::save_task(state, item).await?;
                Ok(if create_execution {
                    task_response(saved, id)
                } else {
                    saved
                })
            } else {
                zentao::bugs::zentao_bug_save(state, item).await
            }
        }
        _ => Err("不支持的移动端请求".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requirement_execution_only_sends_labels_for_inline_images() {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let mut item = json!({
            "notes":format!(r#"<p>正文<img src="data:image/png;base64,{png}">结尾</p>"#),
            "attachments":[{"name":"a.txt","dataUrl":"data:application/octet-stream;base64,YQ=="}]
        });
        prepare_execution_images(&mut item).unwrap();
        assert_eq!(
            item["notes"],
            "<p>正文[需求图片-1.png，保存在栖点本地]结尾</p>"
        );
        assert_eq!(item["attachments"][0]["name"], "a.txt");
        assert_eq!(
            item["attachments"][1]["dataUrl"],
            format!("data:application/octet-stream;base64,{png}")
        );
        crate::requirement_files::validate_converted(&item["attachments"]).unwrap();
        item["notes"] = json!(r#"<img src="data:image/png;base64,AAAA">"#);
        assert!(prepare_execution_images(&mut item).is_err());
    }

    #[test]
    fn partial_meeting_edits_keep_hidden_context() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().to_owned()).unwrap();
        let input = json!({"title":"项目会","context":{"participants":["甲"],"background":"项目背景","glossary":["栖点"],"summaryStyle":"brief"}});
        let saved =
            save_local(&store, "meeting", draft(&store, "meeting", &input).unwrap()).unwrap();
        let patch = json!({"id":saved["id"],"revision":1,"context":{"notes":"结论"}});
        let edited =
            save_local(&store, "meeting", draft(&store, "meeting", &patch).unwrap()).unwrap();
        assert_eq!(edited["context"]["notes"], "结论");
        for key in ["participants", "background", "glossary", "summaryStyle"] {
            assert_eq!(edited["context"][key], saved["context"][key], "{key}");
        }
    }

    #[test]
    fn task_response_links_only_a_different_imported_id() {
        let saved = json!({"id":"imported","remoteId":"99","revision":1});
        assert_eq!(task_response(saved.clone(), "imported"), saved);
        let linked = task_response(saved.clone(), "draft");
        assert_eq!(linked["id"], saved["id"]);
        assert_eq!(linked["draftId"], "draft");
    }

    #[tokio::test]
    async fn task_local_schedule_and_reminder_survive_edits_and_reject_invalid_creation() {
        let dir = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        let store = Store::open_at(dir.path().to_owned()).unwrap();
        store
            .save(
                "project",
                json!({"id":"p","name":"本地项目","source":"local"}),
            )
            .unwrap();
        app.manage(AppState {
            store: Mutex::new(store),
        });
        let id = uuid::Uuid::now_v7().to_string();
        let save = |item: Value| dispatch(app.state(), "/save", json!({"kind":"task","item":item}));
        let draft = json!({"id":id,"title":"提醒","projectId":"p","revision":0,
            "schedule":{"kind":"all_day","timezone":"America/New_York","start":"2026-11-01","end":"2026-11-02"},
            "reminder":{"enabled":true,"advanceMinutes":15}});
        assert!(dispatch(
            app.state(),
            "/save",
            json!({"kind":"task","action":"createExecution","item":draft})
        )
        .await
        .is_err());
        let mut invalid = draft.clone();
        invalid["schedule"]["timezone"] = json!("not/a-zone");
        assert!(save(invalid).await.is_err());
        let mut invalid = draft.clone();
        invalid["reminder"]["advanceMinutes"] = json!(30);
        assert!(save(invalid).await.is_err());
        let saved = save(draft.clone()).await.unwrap();
        assert_eq!(saved["source"], "local");
        let patch = json!({"id":id,"revision":1,"title":"改名"});
        assert!(dispatch(
            app.state(),
            "/save",
            json!({"kind":"task","action":"createExecution","item":patch})
        )
        .await
        .is_err());
        let edited = save(patch).await.unwrap();
        assert_eq!(edited["reminder"], draft["reminder"]);
        assert_eq!(edited["schedule"], draft["schedule"]);
        assert!(save(json!({"id":id,"revision":2,"schedule":null}))
            .await
            .is_err());
    }

    #[test]
    fn task_rejects_invalid_fields_and_missing_remote_draft_identity() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().to_owned()).unwrap();
        for patch in [
            json!({"title":"新增","projectId":"remote"}),
            json!({"title":"新增","source":"zentao"}),
            json!({"title":"新增","status":null}),
            json!({"title":"新增","schedule":{"kind":"all_day","start":"2026-10-03","timezone":null}}),
        ] {
            assert!(draft(&store, "task", &patch).is_err(), "{patch}");
        }
    }

    #[tokio::test]
    async fn invalid_action_cannot_fall_through_to_save() {
        let dir = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        app.manage(AppState {
            store: Mutex::new(Store::open_at(dir.path().to_owned()).unwrap()),
        });
        for kind in ["task", "requirement", "meeting"] {
            let request = json!({"kind":kind,"action":"close","item":{"title":"不应创建"}});
            assert!(
                dispatch(app.state(), "/save", request).await.is_err(),
                "{kind}"
            );
        }
    }

    #[test]
    fn meeting_list_never_loads_transcripts_or_notes() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().to_owned()).unwrap();
        let input = json!({"title":"会议","context":{"notes":"详情"}});
        let saved =
            save_local(&store, "meeting", draft(&store, "meeting", &input).unwrap()).unwrap();
        let id = text(&saved, "id");
        {
            let conn = store.conn.lock().unwrap();
            conn.execute("INSERT INTO meeting_audio_chunks(meeting_id,chunk_id,sequence,duration_ms,pcm) VALUES (?1,'a',0,10,zeroblob(320))",[id]).unwrap();
            conn.execute(r#"INSERT INTO meeting_segments(meeting_id,id,start_ms,end_ms,data) VALUES (?1,'s',0,10,'{"text":"原文"}')"#,[id]).unwrap();
        }
        assert_eq!(
            get(&store, "meeting", id).unwrap()["segments"][0]["text"],
            "原文"
        );
        let summary = list(&store, "meeting").unwrap();
        assert_eq!(summary[0]["durationMs"], 10);
        assert_eq!(summary[0]["revision"], 1);
        assert!(summary[0].get("segments").is_none());
        assert!(summary[0].get("context").is_none());
        // 临时库中重命名转录表，证明轮询 SQL 不依赖转录表。
        store
            .conn
            .lock()
            .unwrap()
            .execute_batch("ALTER TABLE meeting_segments RENAME TO hidden_segments")
            .unwrap();
        assert_eq!(list(&store, "meeting").unwrap(), summary);
    }

    #[test]
    fn mobile_bug_delete_hint_uses_enabled_creator_connection() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().to_owned()).unwrap();
        let connection = store
            .save(
                "connection",
                json!({"id":"c","name":"禅道","syncAccount":"me","enabled":true}),
            )
            .unwrap();
        let mut bug = json!({"id":"b","title":"故障","connectionId":connection["id"],"openedBy":"me","readOnly":true});
        store.conn.lock().unwrap().execute("INSERT INTO bugs(id,revision,title,connection_id,remote_id,status,data) VALUES ('b',1,'故障','c','1','resolved',?1)",[bug.to_string()]).unwrap();
        assert_eq!(get(&store, "bug", "b").unwrap()["canDelete"], true);
        bug["openedBy"] = json!("other");
        store
            .conn
            .lock()
            .unwrap()
            .execute("UPDATE bugs SET data=?1 WHERE id='b'", [bug.to_string()])
            .unwrap();
        assert_eq!(list(&store, "bug").unwrap()[0]["canDelete"], false);
    }

    #[tokio::test]
    async fn pending_upload_is_not_deletable_from_mobile() {
        let dir = tempfile::tempdir().unwrap();
        let app = tauri::test::mock_app();
        let store = Store::open_at(dir.path().to_owned()).unwrap();
        let item = save_local(
            &store,
            "meeting",
            draft(&store, "meeting", &json!({"title":"上传中"})).unwrap(),
        )
        .unwrap();
        store
            .conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE meetings SET data=json_set(data,'$.mobileUpload.finished',json('false'))",
                [],
            )
            .unwrap();
        let workspace = store.workspace_id.clone();
        app.manage(AppState {
            store: Mutex::new(store),
        });
        assert!(dispatch(
            app.state(),
            "/delete",
            json!({"kind":"meeting","item":item,"discardUpload":true})
        )
        .await
        .is_err());
        let id = text(&item, "id").to_owned();
        let rev = item["revision"].as_i64().unwrap();
        // 仅允许电脑明确放弃，并仍然核对版本。
        assert!(meetings::meeting_delete(
            app.state(),
            workspace.clone(),
            id.clone(),
            rev + 1,
            Some(true)
        )
        .is_err());
        meetings::meeting_delete(app.state(), workspace, id, rev, Some(true)).unwrap();
    }
}
