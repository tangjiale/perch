use super::*;
use crate::data::text;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{Read, Write};

const MAX_FILE: usize = 20 * 1024 * 1024;

// 受管目录的每一级都必须在实际数据目录下，不能通过符号链接切换到其他会话。
fn attachment_dir(db: &Store, conversation: &str, create: bool) -> Result<PathBuf, String> {
    let mut dir = db.root.canonicalize().map_err(|_| UNAVAILABLE)?;
    let folder = agent_hub::sanitize_attachment_filename(conversation);
    if folder == "." || folder == ".." || folder.is_empty() {
        return Err("invalid".into());
    }
    for part in ["attachments", "agent-hub", folder.as_str()] {
        dir.push(part);
        if create {
            match std::fs::create_dir(&dir) {
                Ok(()) => (),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => (),
                Err(_) => return Err(UNAVAILABLE.into()),
            }
        }
        if dir.canonicalize().map_err(|_| "missing")? != dir || !dir.is_dir() {
            return Err("invalid".into());
        }
    }
    Ok(dir)
}

pub(super) fn attachment(
    db: &Store,
    conversation_id: &str,
    data: &Value,
) -> Result<AgentHubAttachment, String> {
    let name = agent_hub::sanitize_attachment_filename(text(data, "name"));
    let bytes = STANDARD
        .decode(text(data, "bytes"))
        .map_err(|_| "invalid")?;
    if bytes.is_empty() || bytes.len() > MAX_FILE {
        return Err("invalid".into());
    }
    let (mime_type, is_image) =
        agent_hub::infer_mime_and_is_image(&name, agent_hub::detect_raster_image_mime(&bytes));
    let id = uuid::Uuid::now_v7().to_string();
    let dir = attachment_dir(db, conversation_id, true)?;
    let path = dir.join(format!("{id}-{name}"));
    let mut file = std::fs::File::create_new(&path).map_err(|_| UNAVAILABLE)?;
    file.write_all(&bytes).map_err(|_| UNAVAILABLE)?;
    Ok(AgentHubAttachment {
        id,
        name,
        path: path.to_string_lossy().into_owned(),
        mime_type,
        is_image,
        size: bytes.len() as u64,
    })
}

pub(super) fn image(db: &Store, body: &Value) -> Result<Value, String> {
    let c = conversation(db, body)?;
    let (content,raw)=db.conn.lock().map_err(|_|UNAVAILABLE)?.query_row(
        "SELECT content,metadata_json FROM agent_hub_messages WHERE conversation_id=?1 AND id=?2",
        params![c.id,text(body,"messageId")],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?))
    ).map_err(|_|"missing")?;
    // 手机不能指定电脑文件路径。只解析该条消息里已有的图片和本会话的受管附件。
    let mut roots: Vec<_> = attachment_dir(db, &c.id, false).ok().into_iter().collect();
    let path = if let Some(id) = body["attachment"].as_str() {
        let meta = serde_json::from_str::<Value>(&raw).map_err(|_| "invalid")?;
        let att = meta["attachments"]
            .as_array()
            .and_then(|list| list.iter().find(|a| a["id"] == id && a["isImage"] == true))
            .ok_or("missing")?;
        PathBuf::from(text(att, "path"))
    } else {
        let src = text(body, "source");
        if src.is_empty()
            || src.len() > 4096
            || !content.split("![").skip(1).any(|s| {
                s.split_once("](").is_some_and(|(_, r)| {
                    r.starts_with(&format!("{src})")) || r.starts_with(&format!("<{src}>)"))
                })
            })
        {
            return Err("invalid".into());
        }
        let normalized = agent_hub::normalize_local_image_ref(src).ok_or("invalid")?;
        if normalized.starts_with("//") || normalized.starts_with("\\") {
            return Err("invalid".into());
        }
        roots.insert(0, PathBuf::from(&c.workspace_path));
        roots.extend(
            store::get_project(db, &c.project_id)?
                .workspace_roots
                .into_iter()
                .map(PathBuf::from),
        );
        PathBuf::from(normalized)
    };
    let allowed = roots
        .into_iter()
        .filter_map(|r| r.canonicalize().ok())
        .find_map(|root| {
            let file = root.join(&path).canonicalize().ok()?;
            (file.starts_with(root) && file.is_file()).then_some(file)
        })
        .ok_or("missing")?;
    let mut bytes = Vec::new();
    std::fs::File::open(allowed)
        .map_err(|_| "missing")?
        .take((MAX_FILE + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| "missing")?;
    if bytes.len() > MAX_FILE || agent_hub::detect_raster_image_mime(&bytes).is_none() {
        return Err("invalid".into());
    }
    Ok(json!({"bytes":STANDARD.encode(bytes)}))
}
