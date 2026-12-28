//! 针对手机每秒分片。序号与 PCM 同事务持久化，续传不会逐片扫描整段录音。
use super::*;
use sha2::{Digest, Sha256};

pub(crate) fn key(body: &Value) -> Result<&str, String> {
    validate_uuid(text(body, "id"))
}

fn validate_uuid(id: &str) -> Result<&str, String> {
    if !uuid::Uuid::parse_str(id).is_ok_and(|u| !u.is_nil() && u.to_string() == id) {
        return Err("手机会议标识无效".into());
    }
    Ok(id)
}

pub(crate) fn push(store: &Store, body: &Value) -> Result<Value, String> {
    let id = key(body)?;
    crate::meeting_realtime::ensure_idle(&store.workspace_id, id)?;
    let seq = body["seq"]
        .as_u64()
        .filter(|n| *n < i64::MAX as u64)
        .ok_or("音频序号无效")?;
    let pcm = validated_pcm(text(body, "wav"))?;
    let capture = body
        .get("capture")
        .map(|_| validate_uuid(text(body, "capture")))
        .transpose()?;
    let mut conn = store.conn.lock().map_err(|_| "会议不可用")?;
    let tx = conn.transaction().map_err(db)?;
    let raw: Option<String> = tx
        .query_row("SELECT data FROM meetings WHERE id=?1", [id], |r| r.get(0))
        .optional()
        .map_err(db)?;
    let mut meta: Value = match raw {
        Some(raw) => {
            let saved: Value = serde_json::from_str(&raw).map_err(|_| "会议记录损坏")?;
            if !saved["mobileUpload"]["nextSeq"].is_u64() {
                // 只有用户刚选定、版本未变且尚无音频和文字的会议可开始手机采集。
                if seq != 0
                    || capture.is_none()
                    || saved["revision"] != body["meetingRevision"]
                    || !saved["mobileUpload"].is_null()
                    || tx
                        .query_row(
                            "SELECT EXISTS(SELECT 1 FROM meeting_segments WHERE meeting_id=?1)",
                            [id],
                            |r| r.get::<_, bool>(0),
                        )
                        .map_err(db)?
                {
                    return Err("会议已变更或已有录音，请刷新会议".into());
                }
            } else if saved["mobileUpload"]["capture"].as_str() != capture {
                return Err("该会议已由其他录音使用".into());
            }
            saved
        }
        None if seq == 0 && capture.is_none() && body.get("meetingRevision").is_none() => {
            // 离线上传可能跨天，按实际开始时间建会。旧分片没有该字段时保留原行为。
            let started = body["startedAt"]
                .as_i64()
                .filter(|ms| *ms > 0 && *ms <= now().saturating_add(300_000))
                .and_then(chrono::DateTime::from_timestamp_millis)
                .map(|t| t.with_timezone(&chrono::Local))
                .unwrap_or_else(chrono::Local::now);
            let title = match body.get("title") {
                Some(title) => {
                    bounded(text(body, "title"), 200, "会议标题", true)?;
                    title.clone()
                }
                None => json!(format!("手机会议 {}", started.format("%m-%d %H:%M"))),
            };
            let context = body
                .get("context")
                .map(|v| workflow::normalize_context(Some(v)))
                .transpose()?;
            create_meeting(&tx, id, &title, context)?;
            let mut created = read(&tx, id)?;
            created["createdAt"] = json!(started.timestamp_millis());
            created
        }
        None => return Err("会议不存在，请从第 0 片上传".into()),
    };
    let next = meta["mobileUpload"]["nextSeq"].as_u64().unwrap_or(0);
    let chunk = format!("mobile:{seq}");
    if seq < next {
        let same:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM meeting_audio_chunks WHERE meeting_id=?1 AND chunk_id=?2 AND sequence=?3 AND pcm=?4)",params![id,chunk,seq,pcm],|r|r.get(0)).map_err(db)?;
        if !same {
            return Err("该序号已保存其他录音".into());
        }
        return Ok(json!({"nextSeq":next}));
    }
    if seq != next || meta["mobileUpload"]["finished"] == true {
        return Err(format!("分片顺序错误或录音已结束，下一序号为 {next}"));
    }
    let actual: u64 = tx
        .query_row(
            "SELECT COALESCE(MAX(sequence)+1,0) FROM meeting_audio_chunks WHERE meeting_id=?1",
            [id],
            |r| r.get(0),
        )
        .map_err(db)?;
    if actual != seq {
        return Err("录音已变化，不能混入其他分片".into());
    }
    let duration = pcm.len() / 32;
    let total = meta["mobileUpload"]["durationMs"]
        .as_i64()
        .unwrap_or(0)
        .checked_add(duration as i64)
        .ok_or("录音时长溢出")?;
    tx.execute("INSERT INTO meeting_audio_chunks(meeting_id,chunk_id,sequence,duration_ms,pcm) VALUES(?1,?2,?3,?4,?5)",params![id,chunk,seq,duration,pcm]).map_err(db)?;
    let rev = meta["revision"].as_i64().ok_or(CONFLICT)?;
    stale_analysis(&mut meta);
    meta["mobileUpload"] = json!({"nextSeq":seq+1,"durationMs":total,"finished":false});
    if let Some(capture) = capture {
        meta["mobileUpload"]["capture"] = json!(capture);
    }
    // 只有首片会增加上传字段，后续只更新定长计数，避免每秒扫描所有会议文本。
    update_metadata(&tx, &mut meta, rev)?;
    if seq == 0 {
        capacity(&tx)?
    }
    tx.commit().map_err(db)?;
    Ok(json!({"nextSeq":seq+1}))
}

pub(crate) fn finish(store: &Store, body: &Value) -> Result<Value, String> {
    let id = key(body)?;
    crate::meeting_realtime::ensure_idle(&store.workspace_id, id)?;
    let count = body["count"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("录音片数无效")?;
    let marks = body["marks"]
        .as_array()
        .filter(|m| m.len() <= 500)
        .ok_or("重点标记无效或超过 500 条")?;
    let hash = hex::encode(Sha256::digest(body["marks"].to_string().as_bytes()));
    let mut conn = store.conn.lock().map_err(|_| "会议不可用")?;
    let tx = conn.transaction().map_err(db)?;
    let mut value = read(&tx, id)?;
    if value["mobileUpload"]["nextSeq"] != count
        || value["mobileUpload"]["capture"] != body["capture"]
    {
        return Err("录音分片尚未传齐".into());
    }
    if value["mobileUpload"]["finished"] == true {
        return if value["mobileUpload"]["marksHash"] == hash {
            Ok(value)
        } else {
            Err("已结束的录音标记不一致".into())
        };
    }
    if value["audioChunks"] != count || value["durationMs"] != value["mobileUpload"]["durationMs"] {
        return Err("实际录音与上传记录不一致".into());
    }
    let stored = value["markers"].as_array_mut().ok_or("会议标记无效")?;
    for (i, m) in marks.iter().enumerate() {
        let marker = if let Some(ms) = m.as_u64() {
            json!({"id":format!("mobile-{i}"),"atMs":ms,"text":format!("重点 {}",i+1)})
        } else {
            json!({"id":m["id"],"atMs":m["atMs"],"text":m["text"]})
        };
        stored.push(marker);
    }
    workflow::normalize_meeting(&mut value)?;
    value["mobileUpload"]["finished"] = json!(true);
    value["mobileUpload"]["marksHash"] = json!(hash);
    if !marks.is_empty() {
        stale_analysis(&mut value)
    }
    let rev = value["revision"].as_i64().ok_or(CONFLICT)?;
    write_metadata(&tx, &mut value, rev)?;
    tx.commit().map_err(db)?;
    Ok(value)
}

pub(crate) fn audio(store: &Store, body: &Value) -> Result<Value, String> {
    let id = text(body, "id");
    identifier(id)?;
    let start = body["startMs"]
        .as_i64()
        .filter(|v| *v >= 0)
        .ok_or("播放起点无效")?;
    let end = body["endMs"]
        .as_i64()
        .filter(|v| *v > start && *v - start <= 20_000)
        .ok_or("每次最多播放 20 秒")?;
    let conn = store.conn.lock().map_err(|_| "会议不可用")?;
    let pcm = speakers::read_interval(&conn, id, start..end)?;
    Ok(json!({"audioBase64":STANDARD.encode(wav(&pcm))}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mobile_capture_attaches_once_and_preserves_meeting_context() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("temp")).unwrap();
        let draft = save(
            &store,
            &store.workspace_id,
            json!({
                "title":"周会","segments":[],"speakerNames":{},"context":{"participants":["许明"]}
            }),
        )
        .unwrap();
        let id = draft["id"].as_str().unwrap();
        let capture = uuid::Uuid::now_v7().to_string();
        let mut packet = json!({"id":id,"seq":0,"capture":capture,
            "meetingRevision":100,"wav":STANDARD.encode(wav(&vec![1;32000]))});
        assert!(push(&store, &packet).is_err());
        packet["meetingRevision"] = draft["revision"].clone();
        assert_eq!(push(&store, &packet).unwrap()["nextSeq"], 1);
        assert_eq!(push(&store, &packet).unwrap()["nextSeq"], 1);
        packet["capture"] = json!(uuid::Uuid::now_v7().to_string());
        assert!(push(&store, &packet).is_err());
        packet["seq"] = json!(1);
        assert!(push(&store, &packet).is_err());
        assert!(finish(&store, &json!({"id":id,"count":1,"marks":[]})).is_err());
        let saved = finish(
            &store,
            &json!({"id":id,"capture":capture,"count":1,"marks":[300]}),
        )
        .unwrap();
        assert_eq!(saved["title"], "周会");
        assert_eq!(saved["audioChunks"], 1);
        assert_eq!(saved["context"]["participants"], json!(["许明"]));
        assert_eq!(list_meetings(&store, &store.workspace_id).unwrap().len(), 1);
    }

    #[test]
    fn mobile_offline_materials_are_validated_before_creation() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("temp")).unwrap();
        let id = uuid::Uuid::now_v7().to_string();
        let mut packet = json!({"id":id,"title":"离线会议","context":{"glossary":"invalid"},
            "seq":0,"wav":STANDARD.encode(wav(&vec![2;32000]))});
        assert!(push(&store, &packet).is_err());
        assert!(list_meetings(&store, &store.workspace_id)
            .unwrap()
            .is_empty());
        packet["context"] = json!({"glossary":["栖点"],"notes":"待补充"});
        push(&store, &packet).unwrap();
        let saved = finish(&store, &json!({"id":id,"count":1,"marks":[]})).unwrap();
        assert_eq!(saved["title"], "离线会议");
        assert_eq!(saved["context"]["glossary"], json!(["栖点"]));
        assert_eq!(saved["context"]["notes"], "待补充");
    }
    #[test]
    fn delayed_upload_keeps_recording_time_and_never_appends_to_desktop_draft() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("temp")).unwrap();
        let id = uuid::Uuid::now_v7().to_string();
        let packet = json!({"id":id,"seq":0,"startedAt":1700000000000_i64,"wav":STANDARD.encode(wav(&vec![1;32000]))});
        push(&store, &packet).unwrap();
        let saved = finish(&store, &json!({"id":id,"count":1,"marks":[]})).unwrap();
        assert_eq!(saved["createdAt"], 1700000000000_i64);
        let when = chrono::DateTime::from_timestamp_millis(1700000000000)
            .unwrap()
            .with_timezone(&chrono::Local);
        assert_eq!(
            saved["title"],
            format!("手机会议 {}", when.format("%m-%d %H:%M"))
        );
        let draft = save(
            &store,
            &store.workspace_id,
            json!({"title":"电脑会议","segments":[],"speakerNames":{}}),
        )
        .unwrap();
        let mut another = packet;
        another["id"] = draft["id"].clone();
        assert!(push(&store, &another).is_err());
        let readback = read(&store.conn.lock().unwrap(), draft["id"].as_str().unwrap()).unwrap();
        assert_eq!(readback["audioChunks"], 0);
    }
    #[test]
    fn mobile_upload_resume_finish_and_playback() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("temp");
        let store = Store::open_at(path.clone()).unwrap();
        let id = uuid::Uuid::now_v7().to_string();
        let packet = |seq: u64, byte: u8| json!({"id":id,"seq":seq,"wav":STANDARD.encode(wav(&vec![byte;32000]))});
        assert!(push(&store, &packet(1, 5)).is_err());
        assert!(push(&store, &json!({"id":id,"seq":0,"wav":"invalid"})).is_err());
        assert!(list_meetings(&store, &store.workspace_id)
            .unwrap()
            .is_empty());
        assert_eq!(push(&store, &packet(0, 5)).unwrap()["nextSeq"], 1);
        drop(store);
        let store = Store::open_at(path).unwrap();
        assert_eq!(push(&store, &packet(0, 5)).unwrap()["nextSeq"], 1);
        assert!(push(&store, &packet(0, 6)).is_err());
        assert!(push(&store, &packet(2, 6)).is_err());
        let request =
            json!({"id":id,"count":2,"marks":[0,{"id":"note","atMs":1234,"text":"结论"}]});
        assert!(finish(&store, &request).is_err());
        assert_eq!(push(&store, &packet(1, 7)).unwrap()["nextSeq"], 2);
        assert!(finish(&store, &json!({"id":id,"count":2,"marks":[0,2001]})).is_err());
        let value = finish(&store, &request).unwrap();
        assert_eq!(value["markers"].as_array().unwrap().len(), 2);
        assert_eq!(finish(&store, &request).unwrap(), value);
        assert!(push(&store, &packet(2, 7)).is_err());
        assert!(finish(&store, &json!({"id":id,"count":2,"marks":[]})).is_err());
        let saved = audio(&store, &json!({"id":id,"startMs":999,"endMs":1001})).unwrap();
        let bytes = STANDARD
            .decode(saved["audioBase64"].as_str().unwrap())
            .unwrap();
        assert_eq!(
            decode_wav(&bytes).unwrap(),
            [vec![5; 32], vec![7; 32]].concat()
        );
        for (a, b) in [(0, 20001), (-1, 1), (0, 2001), (1, 1)] {
            assert!(audio(&store, &json!({"id":id,"startMs":a,"endMs":b})).is_err());
        }
    }
    #[test]
    #[ignore = "约 1 GB 临时磁盘，手动执行长会回归"]
    fn mobile_eight_hours_with_disconnect() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("workspace");
        let mut store = Store::open_at(path.clone()).unwrap();
        let id = uuid::Uuid::now_v7().to_string();
        let blocks = [11, 23].map(|sample| STANDARD.encode(wav(&vec![sample; 640_000])));
        for seq in 0..1441 {
            let packet = json!({"id":id,"seq":seq,"wav":blocks[seq%2]});
            let ack = push(&store, &packet).unwrap();
            assert_eq!(ack["nextSeq"], seq + 1);
            if seq == 359 || seq == 539 {
                drop(store);
                store = Store::open_at(path.clone()).unwrap();
                assert_eq!(push(&store, &packet).unwrap(), ack);
            }
        }
        let saved = finish(
            &store,
            &json!({"id":id,"count":1441,"marks":[7200000,28800000]}),
        )
        .unwrap();
        assert_eq!(saved["durationMs"], 28_820_000);
        assert_eq!(list_meetings(&store, &store.workspace_id).unwrap().len(), 1);
        for boundary in [7_200_000, 10_800_000, 28_800_000] {
            let clip = audio(
                &store,
                &json!({"id":id,"startMs":boundary-1,"endMs":boundary+1}),
            )
            .unwrap();
            let bytes = STANDARD
                .decode(clip["audioBase64"].as_str().unwrap())
                .unwrap();
            assert_eq!(
                decode_wav(&bytes).unwrap(),
                [vec![23; 32], vec![11; 32]].concat()
            );
        }
    }
    #[test]
    fn mobile_groups_are_bounded_and_preserve_offsets() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE meeting_audio_chunks(meeting_id TEXT,sequence INTEGER,chunk_id TEXT,pcm BLOB,full_transcribed INTEGER);
        INSERT INTO meeting_audio_chunks VALUES ('m',0,'a',zeroblob(20971520),0),('m',1,'b',zeroblob(32),0),('m',2,'c',zeroblob(64),0)").unwrap();
        assert_eq!(
            transcription_groups(&conn, "m", None).unwrap(),
            vec![(0, 0, 0), (1, 2, 655360)]
        );
        assert_eq!(
            transcription_groups(&conn, "m", Some("c")).unwrap(),
            vec![(2, 2, 655361)]
        );
    }
}
