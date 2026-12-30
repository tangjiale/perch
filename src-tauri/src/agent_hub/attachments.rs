use super::{sanitize_attachment_filename, MAX_ATTACHMENT_BYTES};
use crate::{storage::Store, AppState};
use serde_json::Value;
use std::path::PathBuf;

// 受管目录的每一级都必须在实际数据目录下，不能通过符号链接切换到其他会话。
pub(crate) fn attachment_dir(
    db: &Store,
    conversation: &str,
    create: bool,
) -> Result<PathBuf, String> {
    let mut dir = db.root.canonicalize().map_err(|_| "附件目录不可用")?;
    let folder = sanitize_attachment_filename(conversation);
    if folder == "." || folder == ".." || folder.is_empty() {
        return Err("附件路径无效".into());
    }
    for part in ["attachments", "agent-hub", folder.as_str()] {
        dir.push(part);
        if create {
            match std::fs::create_dir(&dir) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err("附件目录不可用".into()),
            }
        }
        if dir.canonicalize().map_err(|_| "附件目录不存在")? != dir || !dir.is_dir() {
            return Err("附件路径无效".into());
        }
    }
    Ok(dir)
}

// 只接受会话、消息和附件编号。即使消息来自旧备份，也不信任其绝对路径。
pub(crate) fn message_file(
    db: &Store,
    conversation: &str,
    message: &str,
    attachment: &str,
) -> Result<PathBuf, String> {
    let missing = "附件不存在或已移除";
    uuid::Uuid::parse_str(attachment).map_err(|_| missing)?;
    let raw: String = db.conn.lock().map_err(|_| "工作空间暂不可用")?.query_row(
        "SELECT metadata_json FROM agent_hub_messages WHERE conversation_id=?1 AND id=?2 AND role='user'",
        rusqlite::params![conversation, message], |row| row.get(0),
    ).map_err(|_| missing)?;
    let meta: Value = serde_json::from_str(&raw).map_err(|_| missing)?;
    let entry = meta["attachments"]
        .as_array()
        .and_then(|items| items.iter().find(|a| a["id"] == attachment))
        .ok_or(missing)?;
    let name = entry["name"].as_str().ok_or(missing)?;
    if sanitize_attachment_filename(name) != name {
        return Err(missing.into());
    }
    let path = attachment_dir(db, conversation, false)?.join(format!("{attachment}-{name}"));
    let info = path.symlink_metadata().map_err(|_| missing)?;
    if !info.is_file()
        || info.len() > MAX_ATTACHMENT_BYTES
        || path.canonicalize().map_err(|_| missing)? != path
    {
        return Err(missing.into());
    }
    Ok(path)
}

// 文档用默认应用打开。安装包、脚本和未知类型仅在文件管理器中定位，避免意外执行。
fn can_view(name: &std::path::Path) -> bool {
    let ext = name
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "pdf"
            | "doc"
            | "docx"
            | "xls"
            | "xlsx"
            | "ppt"
            | "pptx"
            | "odt"
            | "ods"
            | "odp"
            | "pages"
            | "numbers"
            | "key"
            | "rtf"
            | "txt"
            | "md"
            | "markdown"
            | "log"
            | "csv"
            | "tsv"
            | "json"
            | "yaml"
            | "yml"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "bmp"
            | "heic"
            | "tiff"
            | "mp3"
            | "wav"
            | "m4a"
            | "mp4"
            | "mov"
            | "mkv"
            | "webm"
    )
}

#[tauri::command]
pub async fn agent_hub_open_attachment(
    state: tauri::State<'_, AppState>,
    conversation_id: String,
    message_id: String,
    attachment_id: String,
) -> Result<bool, String> {
    let path = {
        let db = state.store.lock().map_err(|_| "工作空间暂不可用")?;
        message_file(&db, &conversation_id, &message_id, &attachment_id)?
    };
    let view = can_view(&path);
    crate::video_downloader::video_downloader_open_path(
        path.to_string_lossy().into_owned(),
        !view,
    )?;
    Ok(view)
}
