//! 需求独立于任务存储，转换时才在任务保存事务中写入关联。
use crate::{storage::Store, AppState};
use rusqlite::{params, Connection, Row};
use serde::Deserialize;
use serde_json::{json, Value};
use tauri::State;

const CONFLICT: &str = "需求已变化、已转换或不存在，请刷新后重试";
const COLUMNS: &str = "id,revision,title,project_id,estimated_start,priority,created_at,updated_at,task_id,converted_at";

// 旧开发版可能只有基础字段，或已存附件但尚无摘要。只补缺项，保留正文和版本号。
pub(crate) fn upgrade_media(tx: &rusqlite::Transaction<'_>) -> rusqlite::Result<()> {
    let has = |column: &str| -> rusqlite::Result<bool> {
        tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('requirements') WHERE name=?1)",
            [column],
            |r| r.get(0),
        )
    };
    if !has("attachments")? {
        tx.execute_batch(
            "ALTER TABLE requirements ADD COLUMN attachments TEXT NOT NULL DEFAULT '[]'
            CHECK(json_valid(attachments) AND json_type(attachments)='array')",
        )?;
    }
    if !has("attachment_count")? {
        tx.execute_batch(
            "ALTER TABLE requirements ADD COLUMN attachment_count INTEGER NOT NULL DEFAULT 0;
            UPDATE requirements SET attachment_count=json_array_length(attachments)",
        )?;
    }
    if !has("summary")? {
        tx.execute_batch("ALTER TABLE requirements ADD COLUMN summary TEXT NOT NULL DEFAULT ''")?;
        let mut rows =
            tx.prepare("SELECT id,description FROM requirements WHERE description<>''")?;
        let mut update = tx.prepare("UPDATE requirements SET summary=?1 WHERE id=?2")?;
        let mut cursor = rows.query([])?;
        while let Some(row) = cursor.next()? {
            let html: String = row.get(1)?;
            let parsed = scraper::Html::parse_fragment(&html);
            let mut text = parsed.root_element().text().collect::<Vec<_>>().join(" ");
            if text.trim().is_empty() && html.contains("<img") {
                text = "[图片]".into();
            }
            update.execute(params![text, row.get::<_, String>(0)?])?;
        }
    }
    Ok(())
}

fn metadata(r: &Row<'_>) -> rusqlite::Result<Value> {
    Ok(json!({
        "id":r.get::<_,String>(0)?, "revision":r.get::<_,i64>(1)?,
        "title":r.get::<_,String>(2)?, "projectId":r.get::<_,Option<String>>(3)?,
        "estimatedStart":r.get::<_,Option<String>>(4)?, "priority":r.get::<_,String>(5)?,
        "createdAt":r.get::<_,i64>(6)?, "updatedAt":r.get::<_,i64>(7)?,
        "taskId":r.get::<_,Option<String>>(8)?, "convertedAt":r.get::<_,Option<i64>>(9)?
    }))
}

pub(crate) fn detail(conn: &Connection, id: &str) -> Result<Value, String> {
    conn.query_row(
        &format!("SELECT {COLUMNS},description,attachments FROM requirements WHERE id=?1"),
        [id],
        |r| {
            let mut item = metadata(r)?;
            item["description"] = Value::String(r.get(10)?);
            item["attachments"] = serde_json::from_str(&r.get::<_, String>(11)?).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(
                    11,
                    rusqlite::types::Type::Text,
                    Box::new(e),
                )
            })?;
            Ok(item)
        },
    )
    .map_err(|e| match e {
        rusqlite::Error::QueryReturnedNoRows => CONFLICT.into(),
        _ => db_error(e),
    })
}

#[tauri::command]
pub async fn get_requirement(
    state: State<'_, AppState>,
    workspace_id: String,
    id: String,
) -> Result<Value, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    workspace(&store, &workspace_id)?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    detail(&conn, &id)
}

fn db_error(e: rusqlite::Error) -> String {
    e.to_string()
}

fn workspace(store: &Store, id: &str) -> Result<(), String> {
    if store.workspace_id != id {
        return Err("工作空间已切换，请刷新后重试".into());
    }
    Ok(())
}

#[tauri::command]
pub fn list_requirements(
    state: State<AppState>,
    workspace_id: String,
) -> Result<Vec<Value>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    list(&store, &workspace_id)
}

pub(crate) fn list(store: &Store, id: &str) -> Result<Vec<Value>, String> {
    workspace(store, id)?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut stmt = conn
        .prepare(&format!("SELECT {COLUMNS},summary,attachment_count FROM requirements ORDER BY created_at DESC,rowid DESC"))
        .map_err(db_error)?;
    let rows = stmt
        .query_map([], |r| {
            let mut item = metadata(r)?;
            item["summary"] = Value::String(r.get(10)?);
            item["attachmentCount"] = json!(r.get::<_, i64>(11)?);
            Ok(item)
        })
        .map_err(db_error)?;
    rows.collect::<Result<_, _>>().map_err(db_error)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    id: String,
    revision: i64,
    title: String,
    description: String,
    #[serde(default)]
    attachments: Vec<Value>,
    priority: String,
    project_id: Option<String>,
    estimated_start: Option<String>,
}

#[tauri::command]
pub async fn save_requirement(
    state: State<'_, AppState>,
    workspace_id: String,
    value: Draft,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    save(&store, &workspace_id, value)
}

pub(crate) fn save(store: &Store, workspace_id: &str, v: Draft) -> Result<(), String> {
    workspace(store, workspace_id)?;
    if !uuid::Uuid::parse_str(&v.id).is_ok_and(|id| id.to_string() == v.id) || v.revision < 0 {
        return Err("需求标识或版本无效".into());
    }
    if v.title.trim().is_empty() || !matches!(v.priority.as_str(), "low" | "normal" | "high") {
        return Err("请填写需求标题并选择有效优先级".into());
    }
    let parsed = crate::bug_steps::HtmlSteps::parse(&v.description)
        .map_err(|e| e.replace("复现步骤", "需求正文"))?;
    // 列表搜索只读纯文本，避免每次刷新传输整批图片与附件。
    let plain = parsed.render(|_, _| String::new());
    let fragment = scraper::Html::parse_fragment(&plain);
    let mut summary = fragment.root_element().text().collect::<Vec<_>>().join(" ");
    if summary.trim().is_empty() && !parsed.images.is_empty() {
        summary = "[图片]".into();
    }
    let description = parsed.local_html();
    let attachment_count = v.attachments.len();
    let attachments = Value::Array(v.attachments);
    crate::requirement_files::validate(&attachments)?;
    let attachments = attachments.to_string();
    if let Some(date) = &v.estimated_start {
        let fmt = "%Y-%m-%dT%H:%M";
        if date.len() != 16
            || !chrono::NaiveDateTime::parse_from_str(date, fmt)
                .is_ok_and(|d| d.format(fmt).to_string() == *date)
        {
            return Err("预计开始时间无效".into());
        }
    }
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(db_error)?;
    if let Some(project) = &v.project_id {
        if !tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1)",
                [project],
                |r| r.get::<_, bool>(0),
            )
            .map_err(db_error)?
        {
            return Err("所属项目不存在，请刷新后重试".into());
        }
    }
    let now = chrono::Utc::now().timestamp_millis();
    let count = if v.revision == 0 {
        tx.execute("INSERT INTO requirements(id,title,description,project_id,estimated_start,priority,created_at,updated_at,revision,attachments,summary,attachment_count)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?7,1,?8,?9,?10) ON CONFLICT(id) DO NOTHING",
            params![v.id, v.title.trim(), description, v.project_id, v.estimated_start, v.priority, now, attachments, summary, attachment_count])
    } else {
        tx.execute("UPDATE requirements SET title=?2,description=?3,project_id=?4,estimated_start=?5,priority=?6,updated_at=?7,attachments=?9,summary=?10,attachment_count=?11,revision=revision+1 WHERE id=?1 AND revision=?8",
            params![v.id, v.title.trim(), description, v.project_id, v.estimated_start, v.priority, now, v.revision, attachments, summary, attachment_count])
    }
    .map_err(db_error)?;
    if count != 1 {
        return Err(CONFLICT.into());
    }
    tx.commit().map_err(db_error)
}

#[tauri::command]
pub fn delete_requirement(
    state: State<AppState>,
    workspace_id: String,
    id: String,
    revision: i64,
) -> Result<(), String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    delete(&store, &workspace_id, &id, revision)
}

fn delete(store: &Store, workspace_id: &str, id: &str, revision: i64) -> Result<(), String> {
    workspace(store, workspace_id)?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    if conn
        .execute(
            "DELETE FROM requirements WHERE id=?1 AND revision=?2",
            params![id, revision],
        )
        .map_err(db_error)?
        != 1
    {
        return Err(CONFLICT.into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Origin {
    pub id: String,
    revision: i64,
    workspace_id: String,
}

// 转换草稿与需求共用 UUID。遗漏来源时不能绕过校验走普通新建或再次 POST。
pub(crate) fn check_plain_draft(store: &Store, id: &str) -> Result<(), String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let reserved: bool = conn
        .query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM tasks WHERE id=?1) AND (
            EXISTS(SELECT 1 FROM requirements WHERE id=?1)
            OR EXISTS(SELECT 1 FROM settings WHERE key=?2))",
            params![id, format!("requirement-create:{id}")],
            |r| r.get(0),
        )
        .map_err(db_error)?;
    if reserved {
        return Err("该任务标识已用于需求转换，请从需求池重新打开".into());
    }
    Ok(())
}

impl Origin {
    pub fn take(value: &mut Value) -> Result<Option<Self>, String> {
        let Some(raw) = value
            .as_object_mut()
            .and_then(|v| v.remove("requirementOrigin"))
        else {
            return Ok(None);
        };
        let origin: Self = serde_json::from_value(raw).map_err(|_| "需求来源无效")?;
        if value["id"] != origin.id
            || value["source"] != "local"
            || value.get("revision").is_some_and(|r| r != 0)
        {
            return Err("请使用需求标识创建新任务".into());
        }
        crate::requirement_files::validate_converted(&value["attachments"])?;
        Ok(Some(origin))
    }

    // 同一需求跨连接共用提交意图，禁止未知结果后改用另一连接或本地任务。
    pub fn key(&self) -> String {
        format!("requirement-create:{}", self.id)
    }

    pub fn check(&self, store: &Store, remote: bool) -> Result<(), String> {
        workspace(store, &self.workspace_id)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let valid: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM requirements WHERE id=?1 AND revision=?2 AND task_id IS NULL)
            AND NOT EXISTS(SELECT 1 FROM tasks WHERE id=?1)",
            params![self.id, self.revision], |r| r.get(0),
        ).map_err(db_error)?;
        if !valid {
            return Err(CONFLICT.into());
        }
        if !remote
            && conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM settings WHERE key=?1)",
                    [self.key()],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(db_error)?
        {
            return Err("该需求已提交禅道创建请求，请先同步核对".into());
        }
        Ok(())
    }

    pub fn link(&self, conn: &Connection, workspace_id: &str, task_id: &str) -> Result<(), String> {
        if self.workspace_id != workspace_id {
            return Err("工作空间已切换，请刷新后重试".into());
        }
        let changed = conn.execute(
            "UPDATE requirements SET task_id=?3,converted_at=?4,updated_at=?4,revision=revision+1
            WHERE id=?1 AND revision=?2 AND task_id IS NULL AND EXISTS(SELECT 1 FROM tasks WHERE id=?3)",
            params![self.id, self.revision, task_id, chrono::Utc::now().timestamp_millis()],
        ).map_err(db_error)?;
        if changed != 1 {
            return Err(CONFLICT.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft() -> Value {
        json!({"id":uuid::Uuid::now_v7().to_string(),"revision":0,"title":" 标题 ",
            "priority":"normal","description":"<p>说明</p>","estimatedStart":"2028-02-29T09:30"})
    }

    fn put(store: &Store, value: &Value) -> Result<Value, String> {
        save(
            store,
            &store.workspace_id,
            serde_json::from_value(value.clone()).unwrap(),
        )?;
        detail(&store.conn.lock().unwrap(), value["id"].as_str().unwrap())
    }

    fn task(store: &Store, v: &Value) -> Value {
        json!({"id":v["id"],"title":"任务","source":"local","status":"todo","priority":"normal",
            "attachments":v["attachments"],
            "requirementOrigin":{"id":v["id"],"revision":v["revision"],"workspaceId":store.workspace_id}})
    }

    #[test]
    fn upgrades_early_v18_with_and_without_attachments() {
        for with_files in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let store = Store::open_at(dir.path().into()).unwrap();
            let mut v = draft();
            if with_files {
                v["attachments"] =
                    json!([{"name":"a.txt","dataUrl":"data:application/octet-stream;base64,YQ=="}]);
            }
            let before = put(&store, &v).unwrap();
            {
                let conn = store.conn.lock().unwrap();
                conn.execute_batch(
                    "DROP TABLE requirement_task_files;
                    ALTER TABLE requirements DROP COLUMN summary;
                    ALTER TABLE requirements DROP COLUMN attachment_count;
                    DELETE FROM schema_migrations WHERE version>=19;
                    DROP TABLE IF EXISTS agent_hub_events; DROP TABLE IF EXISTS agent_hub_runs; DROP TABLE IF EXISTS agent_hub_native_bindings; DROP TABLE IF EXISTS agent_hub_messages; DROP TABLE IF EXISTS agent_hub_conversations; DROP TABLE IF EXISTS agent_hub_projects; DROP TABLE IF EXISTS agent_hub_usage_snapshots; DROP TABLE IF EXISTS agent_hub_connections; PRAGMA user_version=18;",
                )
                .unwrap();
                if !with_files {
                    conn.execute_batch("ALTER TABLE requirements DROP COLUMN attachments")
                        .unwrap();
                }
            }
            assert!(list(&store, &store.workspace_id)
                .unwrap_err()
                .contains("no such column: summary"));
            drop(store);
            let store = Store::open_at(dir.path().into()).unwrap();
            let rows = list(&store, &store.workspace_id).unwrap();
            assert_eq!(rows[0]["summary"], "说明");
            assert_eq!(rows[0]["attachmentCount"], i64::from(with_files));
            assert_eq!(
                detail(&store.conn.lock().unwrap(), before["id"].as_str().unwrap()).unwrap(),
                before
            );
            let mut t = task(&store, &before);
            let origin = Origin::take(&mut t).unwrap().unwrap();
            store.save_with_origin("tasks", t, Some(&origin)).unwrap();
            drop(store);
            let reopened = Store::open_at(dir.path().into()).unwrap();
            assert_eq!(
                list(&reopened, &reopened.workspace_id).unwrap()[0]["taskId"],
                before["id"]
            );
        }
    }

    #[test]
    fn crud_revisions_files_and_project_removal() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        let ws = &store.workspace_id;
        assert!(list(&store, "other").is_err());
        let mut v = draft();
        v["projectId"] = json!("p");
        assert!(put(&store, &v).is_err());
        store
            .save("project", json!({"id":"p","name":"项目","source":"local"}))
            .unwrap();
        let first = put(&store, &v).unwrap();
        assert_eq!(first["attachments"], json!([]));
        assert_eq!(first["title"], "标题");
        assert!(put(&store, &v).is_err());
        let mut edit = first.clone();
        edit["attachments"] =
            json!([{"name":"a.txt","dataUrl":"data:application/octet-stream;base64,YQ=="}]);
        edit["taskId"] = json!("spoof");
        let edited = put(&store, &edit).unwrap();
        assert!(edited["taskId"].is_null());
        assert_eq!(edited["attachments"], edit["attachments"]);
        assert!(put(&store, &first).is_err());
        let second = put(&store, &draft()).unwrap();
        store.delete("project", "p", Some(1)).unwrap();
        let rows = list(&store, ws).unwrap();
        assert_eq!(rows[0]["id"], second["id"]);
        assert_eq!(rows[1]["attachmentCount"], 1);
        assert!(rows[1].get("attachments").is_none());
        assert!(rows[1]["projectId"].is_null());
        assert_eq!(rows[1]["revision"], 3);
        let id = v["id"].as_str().unwrap();
        assert!(delete(&store, ws, id, 2).is_err());
        delete(&store, ws, id, 3).unwrap();
        drop(store);
        let store = Store::open_at(dir.path().into()).unwrap();
        assert_eq!(
            list(&store, &store.workspace_id).unwrap(),
            vec![rows[0].clone()]
        );
    }

    #[test]
    fn stores_only_safe_html_with_valid_inline_images() {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        let mut v = draft();
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(2, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let data = STANDARD.encode(png.into_inner());
        let safe = format!(r#"<p>说明</p><img src="data:image/png;base64,{data}">"#);
        v["description"] = json!(format!(
            r#"{safe}<script>bad()</script><img src="https://external.invalid/x">"#
        ));
        put(&store, &v).unwrap();
        let summary = list(&store, &store.workspace_id).unwrap().remove(0);
        assert_eq!(summary["summary"], "说明");
        assert!(!summary.to_string().contains("base64"));
        assert_eq!(
            detail(&store.conn.lock().unwrap(), v["id"].as_str().unwrap()).unwrap()["description"],
            safe
        );
        let mut bad = draft();
        bad["description"] = json!(r#"<img src="data:image/png;base64,AAAA">"#);
        assert!(put(&store, &bad).is_err());
    }

    #[test]
    fn rejects_spoofed_origin() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        let v = put(&store, &draft()).unwrap();
        assert!(check_plain_draft(&store, v["id"].as_str().unwrap()).is_err());
        let mut wrong_id = task(&store, &v);
        wrong_id["id"] = json!("other");
        assert!(Origin::take(&mut wrong_id).is_err());
        let mut other = task(&store, &v);
        other["requirementOrigin"]["workspaceId"] = json!("other");
        assert!(Origin::take(&mut other)
            .unwrap()
            .unwrap()
            .check(&store, true)
            .is_err());
    }

    #[test]
    fn rejects_invalid_inputs() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        for (field, bad) in [
            ("title", json!(" ")),
            ("priority", json!("urgent")),
            ("estimatedStart", json!("2027-02-29T09:30")),
            (
                "attachments",
                json!([{"name":"x","dataUrl":"https://invalid"}]),
            ),
        ] {
            let mut v = draft();
            v[field] = bad;
            assert!(put(&store, &v).is_err());
        }
        let mut v: Draft = serde_json::from_value(draft()).unwrap();
        v.description = "x".repeat(64 * 1024 + 1);
        assert!(save(&store, &store.workspace_id, v).is_err());
    }

    #[test]
    fn task_files_outlive_requirement_and_follow_task_deletion() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        let mut v = draft();
        v["attachments"] =
            json!([{"name":"说明.txt","dataUrl":"data:application/octet-stream;base64,YQ=="}]);
        let req = put(&store, &v).unwrap();
        let mut t = task(&store, &req);
        let origin = Origin::take(&mut t).unwrap().unwrap();
        let saved = store.save_with_origin("tasks", t, Some(&origin)).unwrap();
        let id = saved["attachments"][0]["fileId"].as_str().unwrap();
        delete(&store, &store.workspace_id, &origin.id, 2).unwrap();
        let read = || crate::requirement_files::read_file(&store.conn.lock().unwrap(), id);
        assert_eq!(read().unwrap().1, b"a");
        store.delete("task", &origin.id, Some(1)).unwrap();
        assert!(read().is_err());
    }

    #[test]
    fn conversion_is_atomic_and_never_reopens() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        let ws = &store.workspace_id;
        let v = put(&store, &draft()).unwrap();
        let mut t = task(&store, &v);
        let old = Origin::take(&mut t).unwrap().unwrap();
        assert!(t.get("requirementOrigin").is_none());
        let edited = put(&store, &v).unwrap();
        assert!(store.save_with_origin("tasks", t, Some(&old)).is_err());
        let mut t = task(&store, &edited);
        let origin = Origin::take(&mut t).unwrap().unwrap();
        origin.check(&store, false).unwrap();
        let saved = store.save_with_origin("tasks", t, Some(&origin)).unwrap();
        check_plain_draft(&store, &origin.id).unwrap();
        assert!(saved.get("requirementOrigin").is_none());
        assert_eq!(saved["attachments"], edited["attachments"]);
        let linked = list(&store, ws).unwrap().remove(0);
        assert_eq!(linked["taskId"], v["id"]);
        assert!(linked["convertedAt"].is_number());
        store.delete("task", &origin.id, Some(1)).unwrap();
        let mut retry = task(&store, &linked);
        assert!(Origin::take(&mut retry)
            .unwrap()
            .unwrap()
            .check(&store, true)
            .is_err());
        assert_eq!(list(&store, ws).unwrap(), vec![linked]);
    }

    #[test]
    fn pending_remote_blocks_local_and_import_uses_actual_id() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().into()).unwrap();
        let ws = &store.workspace_id;
        let v = put(&store, &draft()).unwrap();
        let mut t = task(&store, &v);
        let origin = Origin::take(&mut t).unwrap().unwrap();
        store
            .conn
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO settings(key,value) VALUES(?1,'{}')",
                [origin.key()],
            )
            .unwrap();
        assert!(origin.check(&store, false).is_err());
        t["id"] = json!("imported");
        store.save("task", t).unwrap();
        origin
            .link(&store.conn.lock().unwrap(), ws, "imported")
            .unwrap();
        assert_eq!(list(&store, ws).unwrap()[0]["taskId"], "imported");
        delete(&store, ws, &origin.id, 2).unwrap();
        assert!(store.snapshot().unwrap()["tasks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["id"] == "imported"));
    }
}
