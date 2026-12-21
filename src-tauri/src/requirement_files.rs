//! 附件随需求及任务的本地记录保存。导出路径只能由用户在系统对话框选择。
use base64::{engine::general_purpose::STANDARD, Engine};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use tauri::Manager;
use tauri_plugin_dialog::DialogExt;

const FILE_LIMIT: usize = 5 * 1024 * 1024;

fn decode(file: &Value) -> Result<(&str, Vec<u8>), String> {
    let name = file["name"].as_str().ok_or("附件名称无效")?;
    if name.trim().is_empty()
        || matches!(name, "." | "..")
        || name.len() > 255
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
        || file.as_object().is_none_or(|obj| obj.len() != 2)
    {
        return Err("附件名称或格式无效".into());
    }
    let encoded = file["dataUrl"]
        .as_str()
        .and_then(|s| s.strip_prefix("data:application/octet-stream;base64,"))
        .ok_or("附件格式无效")?;
    if encoded.len() > FILE_LIMIT.div_ceil(3) * 4 {
        return Err("单个附件不能超过 5 MB".into());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| "附件编码无效")?;
    if bytes.len() > FILE_LIMIT {
        return Err("单个附件不能超过 5 MB".into());
    }
    Ok((name, bytes))
}

pub(crate) fn validate(files: &Value) -> Result<(), String> {
    validate_limits(files, 20, FILE_LIMIT * 2)
}

pub(crate) fn validate_converted(files: &Value) -> Result<(), String> {
    // 除普通附件外，禅道执行的本地副本还可保留 8 张正文图片（合计 12 MB）。
    validate_limits(files, 28, 22 * 1024 * 1024)
}

fn validate_limits(files: &Value, count: usize, bytes: usize) -> Result<(), String> {
    if files.is_null() {
        return Ok(());
    }
    let items = files.as_array().ok_or("附件列表无效")?;
    if items.len() > count {
        return Err(format!("附件不能超过 {count} 个"));
    }
    let mut total = 0;
    for file in items {
        total += decode(file)?.1.len();
        if total > bytes {
            return Err(format!("附件合计不能超过 {} MB", bytes / 1024 / 1024));
        }
    }
    Ok(())
}

// 与任务、转换状态共用事务。延迟外键允许先写文件，再写只含文件索引的任务。
pub(crate) fn store_for_task(
    tx: &rusqlite::Transaction<'_>,
    task: &mut Value,
) -> Result<(), String> {
    let id = task["id"].as_str().ok_or("缺少任务标识")?.to_owned();
    let Some(files) = task["attachments"].as_array() else {
        return Ok(());
    };
    validate_converted(&task["attachments"])?;
    let mut refs = Vec::with_capacity(files.len());
    for file in files {
        let (name, bytes) = decode(file)?;
        let file_id = uuid::Uuid::now_v7().to_string();
        tx.execute(
            "INSERT INTO requirement_task_files(id,task_id,name,content) VALUES(?1,?2,?3,?4)",
            params![file_id, id, name, bytes],
        )
        .map_err(|_| "任务附件写入失败")?;
        refs.push(json!({"fileId":file_id,"name":name,"size":bytes.len()}));
    }
    task["attachments"] = Value::Array(refs);
    Ok(())
}

pub(crate) fn read_file(conn: &Connection, id: &str) -> Result<(String, Vec<u8>), String> {
    conn.query_row(
        "SELECT name,content FROM requirement_task_files WHERE id=?1",
        [id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .map_err(|_| "附件不存在或已删除".into())
}

#[tauri::command]
pub async fn download_requirement_attachment(
    webview: tauri::Webview,
    file: Value,
) -> Result<bool, String> {
    if webview.label() != "main" {
        return Err("仅主窗口可以导出附件".into());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let (name, bytes) = if let Some(id) = file["fileId"].as_str() {
            let state = webview.state::<crate::AppState>();
            let store = state.store.lock().map_err(|_| "工作空间正忙")?;
            let conn = store.conn.lock().map_err(|_| "数据库正忙")?;
            read_file(&conn, id)?
        } else {
            let (name, bytes) = decode(&file)?;
            (name.to_owned(), bytes)
        };
        let Some(selected) = webview
            .dialog()
            .file()
            .set_title("另存附件")
            .set_file_name(name)
            .blocking_save_file()
        else {
            return Ok(false);
        };
        let path = selected.into_path().map_err(|_| "请选择本地文件保存位置")?;
        std::fs::write(path, bytes).map_err(|_| "附件保存失败，请检查目标位置")?;
        Ok(true)
    })
    .await
    .map_err(|_| "附件导出任务失败".to_owned())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn validates_names_and_data_before_download() {
        let mut file =
            json!({"name":"说明.pdf","dataUrl":"data:application/octet-stream;base64,AAEC"});
        assert_eq!(decode(&file).unwrap().1, vec![0, 1, 2]);
        assert!(validate(&json!([file])).is_ok());
        assert!(validate(&json!(vec![file.clone(); 21])).is_err());
        file["name"] = json!("../path");
        assert!(decode(&file).is_err());
        file["name"] = json!("normal");
        file["dataUrl"] = json!("https://example.invalid/a");
        assert!(decode(&file).is_err());
    }
}
