//! 按本机说话人分离结果标注已有转录，保留正文和人工标记。
use super::{context, db, read, stale_analysis, workspace, write_metadata, CONFLICT, MAX_PLAYBACK};
use crate::{data::text, meeting_realtime, meeting_speech, AppState};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::{ops::Range, time::Duration};
use tauri::{AppHandle, State};
use tokio::sync::Semaphore;

static RUN: Semaphore = Semaphore::const_new(1);
const LOCAL_PREFIX: &str = "local-speaker:";

struct Turn {
    start: i64,
    end: i64,
    speaker: i32,
}

const CONTEXT_MS: i64 = 2_000;
const GAP_MS: i64 = 500;
const NO_AUDIO: &str = "当前会议没有可用于说话人识别的录音";

#[derive(Debug, PartialEq)]
struct Window {
    source: Range<i64>,
    offset: i64,
}

fn named(meeting: &Value, key: &str) -> bool {
    !key.is_empty() && !text(&meeting["speakerNames"], key).trim().is_empty()
}

fn audio_windows(meeting: &Value, sync_names: bool) -> Result<Vec<Window>, String> {
    let segments = meeting["segments"]
        .as_array()
        .filter(|s| !s.is_empty())
        .ok_or("请先完成会议转录")?;
    if segments.iter().all(|s| {
        if sync_names {
            named(meeting, text(s, "speaker"))
        } else {
            !text(s, "speaker").is_empty()
        }
    }) {
        return Ok(vec![]);
    }
    let duration = meeting["durationMs"]
        .as_i64()
        .filter(|d| *d > 0)
        .ok_or(NO_AUDIO)?;
    let mut ranges = Vec::new();
    let mut anchors = HashMap::<&str, Range<i64>>::new();
    for segment in segments {
        let speaker = text(segment, "speaker");
        let (Some(start), Some(end)) = (segment["startMs"].as_i64(), segment["endMs"].as_i64())
        else {
            continue;
        };
        let end = end.min(duration);
        if start < 0 || start >= end {
            continue;
        }
        if speaker.is_empty() || (sync_names && !named(meeting, speaker)) {
            ranges.push(start..end);
        } else if speaker.starts_with(LOCAL_PREFIX) || named(meeting, speaker) {
            // 每个本地身份取最长的一段作锚点，避免续录时重跑全部历史。
            let best = anchors.entry(speaker).or_insert(start..end);
            if end - start > best.end - best.start {
                *best = start..end;
            }
        }
    }
    if ranges.is_empty() {
        return Err(NO_AUDIO.into());
    }
    ranges.extend(anchors.into_values());
    ranges.sort_unstable_by_key(|r| r.start);
    let mut windows: Vec<Window> = Vec::new();
    for range in ranges {
        let source = (range.start - CONTEXT_MS).max(0)..(range.end + CONTEXT_MS).min(duration);
        let mut offset = 0;
        if let Some(last) = windows.last_mut() {
            if source.start <= last.source.end + GAP_MS {
                last.source.end = last.source.end.max(source.end);
                continue;
            }
            offset = last.offset + last.source.end - last.source.start + GAP_MS;
        }
        windows.push(Window { source, offset });
    }
    Ok(windows)
}

pub(crate) fn read_interval(
    conn: &Connection,
    id: &str,
    source: Range<i64>,
) -> Result<Vec<u8>, String> {
    read_pcm(conn, id, &[Window { source, offset: 0 }])
}

// 只扫描分片时长，按交集截取 PCM。窗口间插入静音，所有身份在同一次推理中聚类。
fn read_pcm(conn: &Connection, id: &str, windows: &[Window]) -> Result<Vec<u8>, String> {
    let mut chunks = conn
        .prepare(
            "SELECT sequence,duration_ms FROM meeting_audio_chunks
         WHERE meeting_id=?1 ORDER BY sequence",
        )
        .map_err(db)?;
    let mut rows = chunks.query([id]).map_err(db)?;
    let mut slice = conn
        .prepare(
            "SELECT substr(pcm,?3,?4) FROM meeting_audio_chunks
         WHERE meeting_id=?1 AND sequence=?2",
        )
        .map_err(db)?;
    let mut pcm = Vec::new();
    let mut chunk_end = 0;
    let mut chunk_start = 0;
    let mut sequence = 0i64;
    for window in windows {
        pcm.resize(window.offset as usize * 32, 0);
        let mut pos = window.source.start;
        while pos < window.source.end {
            while chunk_end <= pos {
                let row = rows.next().map_err(db)?.ok_or(NO_AUDIO)?;
                sequence = row.get(0).map_err(db)?;
                let length: i64 = row.get(1).map_err(db)?;
                chunk_start = chunk_end;
                chunk_end = chunk_start
                    .checked_add(length)
                    .filter(|_| length > 0)
                    .ok_or(NO_AUDIO)?;
            }
            let end = chunk_end.min(window.source.end);
            let len = (end - pos) * 32;
            let bytes: Vec<u8> = slice
                .query_row(
                    params![id, sequence, (pos - chunk_start) * 32 + 1, len],
                    |row| row.get(0),
                )
                .map_err(db)?;
            if bytes.len() != len as usize {
                return Err(NO_AUDIO.into());
            }
            pcm.extend(bytes);
            pos = end;
        }
    }
    Ok(pcm)
}

fn restore_timeline(windows: &[Window], turns: Vec<Turn>) -> Vec<Turn> {
    let mut restored = Vec::new();
    for turn in turns {
        let first =
            windows.partition_point(|w| w.offset + (w.source.end - w.source.start) <= turn.start);
        for w in windows[first..].iter().take_while(|w| w.offset < turn.end) {
            let shift = w.source.start - w.offset;
            restored.push(Turn {
                start: (turn.start + shift).max(w.source.start),
                end: (turn.end + shift).min(w.source.end),
                speaker: turn.speaker,
            });
        }
    }
    restored.sort_by_key(|t| t.start);
    restored
}

// 原生推理无法强制中断。超时只丢弃结果，后台线程退出前仍持有许可，写库仅在成功返回后执行。
async fn infer(
    slot: tokio::sync::SemaphorePermit<'static>,
    timeout: Duration,
    work: impl FnOnce() -> Result<Vec<Value>, String> + Send + 'static,
) -> Result<(tokio::sync::SemaphorePermit<'static>, Vec<Value>), String> {
    tokio::time::timeout(
        timeout,
        tokio::task::spawn_blocking(move || {
            let updates = work()?;
            Ok((slot, updates))
        }),
    )
    .await
    .map_err(|_| "本机说话人识别超时，未写入结果，后台任务结束后可重试")?
    .map_err(|_| "本机说话人识别任务异常退出")?
}

#[tauri::command]
pub async fn meeting_diarize(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    id: String,
    revision: i64,
    sync_names: Option<bool>,
) -> Result<Value, String> {
    let sync_names = sync_names.unwrap_or(false);
    let (generation, meeting, slot, windows, pcm) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        workspace(&store, &workspace_id)?;
        meeting_realtime::ensure_idle(&workspace_id, &id)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let meeting = read(&conn, &id)?;
        if meeting["revision"].as_i64() != Some(revision) {
            return Err(CONFLICT.into());
        }
        let windows = audio_windows(&meeting, sync_names)?;
        if windows.is_empty() {
            return Ok(json!({ "meeting": meeting, "assigned": 0 }));
        }
        if windows.last().is_some_and(|w| {
            w.offset + (w.source.end - w.source.start) > (MAX_PLAYBACK / 32) as i64
        }) {
            return Err("单次说话人识别窗口超过 2 小时，请使用本机分窗重转录".into());
        }
        let slot = RUN
            .try_acquire()
            .map_err(|_| "已有会议正在识别说话人，请稍后重试")?;
        let pcm = read_pcm(&conn, &id, &windows)?;
        (store.generation.clone(), meeting, slot, windows, pcm)
    };
    let orig_duration = meeting["durationMs"].as_i64().unwrap_or(0);
    let orig_chunks = meeting["audioChunks"].as_i64().unwrap_or(0);
    let model_path = meeting_speech::speaker_model_path(&app)?;
    let timeout = Duration::from_secs((30 + pcm.len() as u64 / 64_000).clamp(60, 600));
    let (_slot, updates) = infer(slot, timeout, move || {
        let _model_guard = meeting_speech::model_read_lock(&model_path)?;
        let diarizer = meeting_speech::load_speaker_model(&model_path)?;
        if diarizer.sample_rate() != 16_000 || !pcm.len().is_multiple_of(2) {
            return Err("说话人识别模型与录音采样格式不匹配".to_string());
        }
        let duration = (pcm.len() / 32) as i64;
        let samples: Vec<f32> = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0)
            .collect();
        drop(pcm);
        let result = diarizer.process(&samples).ok_or("本机说话人识别失败")?;
        let turns: Vec<_> = result
            .sort_by_start_time()
            .into_iter()
            .filter_map(|turn| {
                let start = (turn.start * 1000.0).round() as i64;
                let end = ((turn.end * 1000.0).round() as i64).min(duration);
                (turn.start.is_finite()
                    && turn.end.is_finite()
                    && start >= 0
                    && end > start
                    && turn.speaker >= 0)
                    .then_some(Turn {
                        start,
                        end,
                        speaker: turn.speaker,
                    })
            })
            .collect();
        Ok(speaker_updates(
            &meeting,
            &restore_timeline(&windows, turns),
            sync_names,
        ))
    })
    .await?;

    let store = state.store.lock().map_err(|e| e.to_string())?;
    context(&store, &workspace_id, &generation)?;
    meeting_realtime::ensure_idle(&workspace_id, &id)?;
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(db)?;
    let mut meeting = read(&tx, &id)?;
    let latest_revision = meeting["revision"].as_i64().ok_or("会议版本无效")?;
    if latest_revision != revision
        && (meeting["durationMs"].as_i64().unwrap_or(0) != orig_duration
            || meeting["audioChunks"].as_i64().unwrap_or(0) != orig_chunks)
    {
        return Err(CONFLICT.into());
    }
    if updates.is_empty() {
        return Ok(json!({ "meeting": meeting, "assigned": 0 }));
    }
    let current_segments: HashMap<String, Value> = meeting["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|s| (text(s, "id").to_owned(), s.clone()))
        .collect();
    let mut applied = Vec::new();
    for segment in &updates {
        let seg_id = text(segment, "id");
        let Some(latest_seg) = current_segments.get(seg_id) else {
            continue;
        };
        if latest_seg["startMs"] != segment["startMs"] || latest_seg["endMs"] != segment["endMs"] {
            continue;
        }
        if latest_revision != revision && !text(latest_seg, "speaker").is_empty() {
            continue;
        }
        let mut merged = latest_seg.clone();
        if let Some(obj) = merged.as_object_mut() {
            if let Some(speaker) = segment.get("speaker") {
                obj.insert("speaker".into(), speaker.clone());
                obj.remove("speakerCandidate");
            } else if let Some(candidate) = segment.get("speakerCandidate") {
                obj.insert("speakerCandidate".into(), candidate.clone());
            }
        }
        tx.execute(
            "UPDATE meeting_segments SET data=?1 WHERE meeting_id=?2 AND id=?3",
            params![merged.to_string(), id, seg_id],
        )
        .map_err(db)?;
        applied.push(merged);
    }
    if applied.is_empty() {
        return Ok(json!({ "meeting": meeting, "assigned": 0 }));
    }
    let assigned = applied
        .iter()
        .filter(|s| !text(s, "speaker").is_empty())
        .count();
    let pending = applied
        .iter()
        .filter(|s| !text(s, "speakerCandidate").is_empty())
        .count();
    if assigned > 0 {
        stale_analysis(&mut meeting);
    }
    write_metadata(&tx, &mut meeting, latest_revision)?;
    let saved = read(&tx, &id)?;
    tx.commit().map_err(db)?;
    Ok(json!({ "meeting": saved, "assigned": assigned, "pending":pending }))
}

// 这是语音覆盖时间的比较，不是模型概率。弱证据只作提示，不进入纪要。
pub(crate) fn attribution<T: Copy + Eq + std::hash::Hash>(
    start: i64,
    end: i64,
    turns: impl Iterator<Item = (i64, i64, T)>,
) -> Option<(T, bool)> {
    if end <= start {
        return None;
    }
    let mut overlap = HashMap::new();
    for (from, to, id) in turns.take_while(|(from, _, _)| *from < end) {
        let shared = to.min(end) - from.max(start);
        if shared > 0 {
            *overlap.entry(id).or_insert(0i64) += shared;
        }
    }
    let (&id, &time) = overlap.iter().max_by_key(|(_, time)| *time)?;
    let other = overlap
        .iter()
        .filter(|(key, _)| **key != id)
        .map(|(_, v)| *v)
        .max()
        .unwrap_or(0);
    let certain = time >= 300 && time * 3 >= end - start && other * 3 < time;
    (certain || (time >= 200 && time * 6 >= end - start && time * 2 >= other * 3))
        .then_some((id, certain))
}

fn classify(segment: &Value, turns: &[Turn]) -> Option<(i32, bool)> {
    attribution(
        segment["startMs"].as_i64()?,
        segment["endMs"].as_i64()?,
        turns.iter().map(|t| (t.start, t.end, t.speaker)),
    )
}

fn speaker_updates(meeting: &Value, turns: &[Turn], sync_names: bool) -> Vec<Value> {
    let Some(segments) = meeting["segments"].as_array() else {
        return vec![];
    };
    let matches: Vec<_> = segments
        .iter()
        .map(|segment| classify(segment, turns))
        .collect();
    let mut used: HashSet<String> = meeting["speakerNames"]
        .as_object()
        .into_iter()
        .flat_map(|names| names.keys().cloned())
        .collect();
    let mut anchors: HashMap<i32, HashSet<String>> = HashMap::new();
    let mut reverse: HashMap<String, HashSet<i32>> = HashMap::new();
    for (segment, speaker) in segments.iter().zip(&matches) {
        let id = text(segment, "speaker");
        if !id.is_empty() {
            used.insert(id.into());
        }
        if id.starts_with("single-speaker:") {
            continue;
        }
        if let Some((speaker, true)) =
            speaker.filter(|_| named(meeting, id) || (!sync_names && id.starts_with(LOCAL_PREFIX)))
        {
            anchors.entry(speaker).or_default().insert(id.into());
            reverse.entry(id.into()).or_default().insert(speaker);
        }
    }
    // 继续录音时只复用单一且双向匹配的标签，保留用户填写的名称。
    let anchored: HashSet<_> = anchors.keys().copied().collect();
    let mut labels: HashMap<i32, String> = anchors
        .into_iter()
        .filter_map(|(speaker, ids)| {
            // 优先复用已命名身份。同名的多个编号可合并，不同姓名冲突时不猜。
            let mut known: Vec<_> = ids.iter().filter(|id| named(meeting, id)).collect();
            known.sort();
            let id = if let Some(&first) = known.first() {
                if known.iter().any(|other| {
                    text(&meeting["speakerNames"], other) != text(&meeting["speakerNames"], first)
                }) {
                    return None;
                }
                first.clone()
            } else if ids.len() == 1 {
                ids.iter().next()?.clone()
            } else {
                return None;
            };
            (reverse.get(&id)?.len() == 1).then_some((speaker, id))
        })
        .collect();
    let mut next = 1;
    segments
        .iter()
        .zip(matches)
        .filter_map(|(segment, speaker)| {
            // 同步姓名只接收有明确姓名的匹配，既不猜测混合发言，也不覆盖已有姓名。
            let key = text(segment, "speaker");
            if named(meeting, key) || (!sync_names && !key.is_empty()) {
                return None;
            }
            let Some((speaker, certain)) = speaker else {
                if !sync_names && segment.get("speakerCandidate").is_some() {
                    let mut updated = segment.clone();
                    updated.as_object_mut()?.remove("speakerCandidate");
                    return Some(updated);
                }
                return None;
            };
            if !certain && !key.is_empty() {
                return None;
            }
            if (sync_names || anchored.contains(&speaker)) && !labels.contains_key(&speaker) {
                return None;
            }
            let label = labels.entry(speaker).or_insert_with(|| loop {
                let id = format!("{LOCAL_PREFIX}{next}");
                next += 1;
                if used.insert(id.clone()) {
                    break id;
                }
            });
            let mut updated = segment.clone();
            updated.as_object_mut()?.remove("speakerCandidate");
            updated[if certain {
                "speaker"
            } else {
                "speakerCandidate"
            }] = json!(label);
            (updated != *segment).then_some(updated)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fully_labeled_skips_audio_even_without_recording() {
        let meeting = json!({"segments":[{"speaker":"人工"},{"speaker":"local-speaker:1"}]});
        assert!(audio_windows(&meeting, false).unwrap().is_empty());
        assert!(audio_windows(&json!({"segments":[]}), false).is_err());
    }

    #[test]
    fn short_transcript_excludes_long_tail() {
        let meeting = json!({"durationMs":2028000,"segments":[
            {"startMs":0,"endMs":30000},{"startMs":30000,"endMs":60000},
            {"startMs":60000,"endMs":90000},{"startMs":90000,"endMs":120000}
        ]});
        assert_eq!(
            audio_windows(&meeting, false).unwrap(),
            [Window {
                source: 0..122000,
                offset: 0
            }]
        );
    }

    #[test]
    fn sparse_audio_keeps_anchor_and_restores_identity_across_gap() {
        let meeting = json!({"durationMs":40000,"segments":[
            {"speaker":"local-speaker:5","startMs":0,"endMs":1000},
            {"speaker":"人工","startMs":10000,"endMs":11000},
            {"id":"b","startMs":29000,"endMs":31000}
        ]});
        let windows = audio_windows(&meeting, false).unwrap();
        assert_eq!(
            windows,
            [
                Window {
                    source: 0..3000,
                    offset: 0
                },
                Window {
                    source: 27000..33000,
                    offset: 3500
                }
            ]
        );
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE meeting_audio_chunks(meeting_id TEXT,sequence INTEGER,duration_ms INTEGER,pcm BLOB)").unwrap();
        for seq in 0..4 {
            // 空洞处故意不提供有效 PCM。
            let bytes = if seq == 1 {
                vec![]
            } else {
                vec![seq as u8 + 1; 320000]
            };
            conn.execute(
                "INSERT INTO meeting_audio_chunks VALUES('m',?1,10000,?2)",
                params![seq, bytes],
            )
            .unwrap();
        }
        let pcm = read_pcm(&conn, "m", &windows).unwrap();
        assert_eq!(
            pcm,
            [
                vec![1; 96000],
                vec![0; 16000],
                vec![3; 96000],
                vec![4; 96000]
            ]
            .concat()
        );
        let turns = restore_timeline(
            &windows,
            vec![Turn {
                start: 0,
                end: 9500,
                speaker: 2,
            }],
        );
        assert_eq!(turns.len(), 2);
        assert_eq!((turns[0].end, turns[1].start), (3000, 27000));
        let updates = speaker_updates(&meeting, &turns, false);
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0]["speaker"], "local-speaker:5");
    }

    #[tokio::test]
    async fn timeout_discards_late_updates_and_holds_slot_until_exit() {
        static TEST_RUN: Semaphore = Semaphore::const_new(1);
        let (release, wait) = std::sync::mpsc::channel();
        let result = infer(
            TEST_RUN.try_acquire().unwrap(),
            Duration::from_millis(20),
            move || {
                wait.recv_timeout(Duration::from_secs(3)).unwrap();
                Ok(vec![json!({"speaker":"late"})])
            },
        )
        .await;
        assert!(matches!(result, Err(message) if message.contains("超时")));
        assert!(TEST_RUN.try_acquire().is_err());
        release.send(()).unwrap();
        let _slot = tokio::time::timeout(Duration::from_secs(2), TEST_RUN.acquire())
            .await
            .unwrap()
            .unwrap();
    }

    #[test]
    fn labels_distinct_speakers_preserves_names_and_skips_mixed_turns() {
        let meeting = json!({
            "speakerNames": {"local-speaker:1":"同事甲"},
            "segments":[
                {"id":"a","text":"已校对","speaker":"local-speaker:1","startMs":0,"endMs":1000},
                {"id":"b","text":"同一个人","startMs":1000,"endMs":2000},
                {"id":"c","text":"另一个人","startMs":2000,"endMs":3000},
                {"id":"d","text":"重叠说话","startMs":3000,"endMs":4000},
            ]
        });
        let turns = [
            Turn {
                start: 0,
                end: 2000,
                speaker: 3,
            },
            Turn {
                start: 2000,
                end: 4000,
                speaker: 7,
            },
            Turn {
                start: 3000,
                end: 4000,
                speaker: 3,
            },
        ];
        let updates = speaker_updates(&meeting, &turns, false);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0]["speaker"], "local-speaker:1");
        assert_eq!(updates[1]["speaker"], "local-speaker:2");
        assert_eq!(updates[1]["text"], "另一个人");
    }

    #[test]
    fn sync_manual_name_only_to_clear_matches() {
        let mut meeting = json!({"durationMs":30000,"speakerNames":{"manual-speaker:a":"甲","local-speaker:2":"乙"},
        "segments":[
          {"id":"a","startMs":0,"endMs":2000,"speaker":"manual-speaker:a"},
          {"id":"b","startMs":10000,"endMs":12000,"text":"已校对"},
          {"id":"c","startMs":12000,"endMs":14000,"speaker":"local-speaker:8"},
          {"id":"d","startMs":14000,"endMs":16000,"speaker":"local-speaker:2"},
          {"id":"e","startMs":16000,"endMs":18000},
          {"id":"f","startMs":18000,"endMs":20000}
        ]});
        assert_eq!(audio_windows(&meeting, true).unwrap()[0].source.start, 0);
        let turns = [
            Turn {
                start: 0,
                end: 14000,
                speaker: 3,
            },
            Turn {
                start: 14000,
                end: 16000,
                speaker: 4,
            },
            Turn {
                start: 16000,
                end: 17000,
                speaker: 3,
            },
            Turn {
                start: 17000,
                end: 18000,
                speaker: 4,
            },
            Turn {
                start: 18000,
                end: 20000,
                speaker: 5,
            },
        ];
        let updates = speaker_updates(&meeting, &turns, true);
        assert_eq!(updates.len(), 2);
        assert_eq!(updates[0]["text"], "已校对");
        assert!(updates.iter().all(|s| s["speaker"] == "manual-speaker:a"));
        meeting["segments"][2]["speaker"] = json!("local-speaker:2");
        assert!(speaker_updates(&meeting, &turns, true).is_empty());
    }

    #[test]
    #[ignore = "需要公开多人录音和 Pyannote + CAM++"]
    fn sync_names_public_audio() {
        let dir = std::path::PathBuf::from(std::env::var_os("PERCH_TEST_SENSE_DIR").unwrap());
        let wave =
            sherpa_onnx::Wave::read(dir.join("0-four-speakers-zh.wav").to_str().unwrap()).unwrap();
        let diarizer = meeting_speech::load_speaker_model(&dir).unwrap();
        let turns: Vec<_> = diarizer
            .process(wave.samples())
            .unwrap()
            .sort_by_start_time()
            .into_iter()
            .map(|t| Turn {
                start: (t.start * 1000.) as i64,
                end: (t.end * 1000.) as i64,
                speaker: t.speaker,
            })
            .collect();
        let mut segments = Vec::new();
        let mut speakers = Vec::new();
        for turn in &turns {
            let seg = json!({"startMs":turn.start,"endMs":turn.end,"id":segments.len()});
            if let Some((speaker, true)) = classify(&seg, &turns) {
                segments.push(seg);
                speakers.push(speaker);
            }
        }
        let anchor = speakers
            .iter()
            .position(|s| speakers.iter().filter(|v| *v == s).count() > 1)
            .unwrap();
        segments[anchor]["speaker"] = json!("manual-speaker:a");
        let meeting = json!({"segments":segments,"speakerNames":{"manual-speaker:a":"甲"}});
        let updated = speaker_updates(&meeting, &turns, true);
        assert!(!updated.is_empty());
        assert!(updated.iter().all(|s| s["speaker"] == "manual-speaker:a"
            && speakers[s["id"].as_u64().unwrap() as usize] == speakers[anchor]));
        eprintln!("{} matched segments", updated.len());
    }

    #[test]
    fn candidate_is_not_a_confirmed_speaker() {
        let m = json!({"speakerNames":{"manual:a":"测试姓名"},"segments":[
            {"startMs":0,"endMs":1000,"speaker":"manual:a"},
            {"startMs":1000,"endMs":2000,"speaker":"local-speaker:8"},
            {"startMs":2000,"endMs":3000},{"startMs":3000,"endMs":4000},{"startMs":4000,"endMs":5000},
            {"startMs":5000,"endMs":6000},{"startMs":6000,"endMs":7000}
        ]});
        let turns = [
            Turn {
                start: 0,
                end: 2650,
                speaker: 1,
            },
            Turn {
                start: 2650,
                end: 3500,
                speaker: 2,
            },
            Turn {
                start: 3500,
                end: 4000,
                speaker: 1,
            },
            Turn {
                start: 4000,
                end: 5000,
                speaker: 1,
            },
            Turn {
                start: 5000,
                end: 6000,
                speaker: 3,
            },
            Turn {
                start: 6000,
                end: 6250,
                speaker: 3,
            },
        ];
        let changes = speaker_updates(&m, &turns, false);
        assert_eq!(changes.len(), 4);
        assert_eq!(changes[0]["speakerCandidate"], "manual:a");
        assert!(changes[0].get("speaker").is_none());
        assert_eq!(changes[1]["speaker"], "manual:a");
        assert_eq!(changes[2]["speaker"], changes[3]["speakerCandidate"]);
        let input = super::super::workflow::generation_input(
            &json!({"speakerNames":m["speakerNames"],"segments":[changes[0]]}),
        )
        .unwrap();
        assert!(!input.contains("测试姓名"));
    }
}
