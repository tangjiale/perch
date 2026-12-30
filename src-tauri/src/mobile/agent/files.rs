use super::*;
use crate::data::text;
use agent_hub::attachments::{attachment_dir, message_file};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use std::io::{Read, Seek, SeekFrom, Write};

const MAX_FILE: usize = 20 * 1024 * 1024;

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
    if body.get("attachment").is_some() {
        let file = message_file(db, &c.id, text(body, "messageId"), text(body, "attachment"))?;
        return image_bytes(file);
    }
    let content: String = db
        .conn
        .lock()
        .map_err(|_| UNAVAILABLE)?
        .query_row(
            "SELECT content FROM agent_hub_messages WHERE conversation_id=?1 AND id=?2",
            params![c.id, text(body, "messageId")],
            |r| r.get(0),
        )
        .map_err(|_| "missing")?;
    let mut roots: Vec<_> = attachment_dir(db, &c.id, false).ok().into_iter().collect();
    let path = {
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
    image_bytes(allowed)
}

fn image_bytes(allowed: PathBuf) -> Result<Value, String> {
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

// 分段传输，避免大附件的编码与 JSON 解析长期占用服务锁。每段都重新经过设备授权。
pub(super) fn read_chunk(db: &Store, body: &Value) -> Result<Value, String> {
    let c = conversation(db, body)?;
    let path = message_file(db, &c.id, text(body, "messageId"), text(body, "attachment"))?;
    let offset = body["offset"].as_u64().ok_or("invalid")?;
    let mut file = std::fs::File::open(path).map_err(|_| "missing")?;
    let size = file.metadata().map_err(|_| "missing")?.len();
    if size > MAX_FILE as u64 || offset > size {
        return Err("invalid".into());
    }
    file.seek(SeekFrom::Start(offset)).map_err(|_| "invalid")?;
    let mut bytes = vec![0; (size - offset).min(1024 * 1024) as usize];
    file.read_exact(&mut bytes).map_err(|_| "missing")?;
    Ok(json!({"bytes":STANDARD.encode(bytes), "size":size, "offset":offset}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_attachment_is_scoped_to_message_and_read_in_chunks() {
        let temp = tempfile::tempdir().unwrap();
        let db = Store::open_at(temp.path().join("state")).unwrap();
        let project =
            store::upsert_project(&db, temp.path().to_str().unwrap(), Some("文件"), None).unwrap();
        let create_chat = || {
            super::super::create(&db, &json!({"projectId":project.id,"title":"附件测试"})).unwrap()
                ["id"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let id = create_chat();
        let data = vec![23; 1024 * 1024 + 5];
        let file = attachment(
            &db,
            &id,
            &json!({"name":"说明.pdf","bytes":STANDARD.encode(&data)}),
        )
        .unwrap();
        let add = |role| {
            store::append_message(
                &db,
                &id,
                role,
                None,
                None,
                None,
                "附件",
                "text",
                json!({"attachments":[file]}),
            )
            .unwrap()
        };
        let msg = add("user");
        let request = |conv: &str, message: &str, file_id: &str, offset: u64| {
            read_chunk(
                &db,
                &json!({"id":conv,"messageId":message,"attachment":file_id,"offset":offset}),
            )
        };
        let chunk = |offset| request(&id, &msg.id, &file.id, offset);
        let first = chunk(0).unwrap();
        assert_eq!(first["size"], data.len());
        assert_eq!(first["bytes"], STANDARD.encode(&data[..1024 * 1024]));
        assert!(!first.to_string().contains(&file.path));
        assert_eq!(
            chunk(1024 * 1024).unwrap()["bytes"],
            STANDARD.encode([23; 5])
        );
        assert!(chunk(data.len() as u64 + 1).is_err());
        assert!(request(&create_chat(), &msg.id, &file.id, 0).is_err());
        assert!(request(&id, &add("assistant").id, &file.id, 0).is_err());
        assert!(request(&id, &msg.id, "../other", 0).is_err());
        assert!(image(
            &db,
            &json!({"id":id,"messageId":msg.id,"attachment":file.id})
        )
        .is_err());
        #[cfg(unix)]
        {
            let other = temp.path().join("other");
            std::fs::rename(&file.path, &other).unwrap();
            assert!(chunk(0).is_err());
            std::os::unix::fs::symlink(other, &file.path).unwrap();
            assert!(chunk(0).is_err());
        }
    }
}
