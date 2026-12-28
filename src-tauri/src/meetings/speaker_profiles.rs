//! 手动标记与本地声纹登记。IPC 只返回姓名和版本，声纹向量留在原生层。
use super::{
    bounded, context, db, identifier, read, stale_analysis, workspace, write_metadata,
    MAX_SPEAKER_NAMES,
};
use crate::{credential_vault, data::text, meeting_realtime, meeting_speech, AppState};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sherpa_onnx::{OfflineSpeakerDiarization, SpeakerEmbeddingExtractor};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, State};

const KEY: &str = "meeting-speaker-profiles";
const PURPOSE: &str = "settings:meeting-speaker-profiles";
const MAX_PROFILES: usize = 128;
const SAMPLE_RATE: i32 = 16_000;
const MAX_SAMPLE_MS: i64 = 20_000;
const MIN_SAMPLE_MS: i64 = 2_500;
const PROFILE_CONFLICT: &str = "说话人已变更，请刷新后重试";
const SHORT_SAMPLE: &str = "请选一段至少包含约 3 秒清晰单人发言的转录，再登记声纹";
static ENROLLMENT: Mutex<()> = Mutex::new(());

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileInfo {
    id: String,
    pub name: String,
    revision: u32,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct VoiceProfile {
    #[serde(flatten)]
    info: ProfileInfo,
    model: String,
    voice: Vec<f32>,
}

fn profiles(conn: &Connection, workspace_id: &str) -> Result<Vec<VoiceProfile>, String> {
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key=?1", [KEY], |row| {
            row.get(0)
        })
        .optional()
        .map_err(db)?;
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let decoded = credential_vault::decrypt_json(workspace_id, PURPOSE, &raw)?;
    serde_json::from_value(decoded).map_err(|_| "说话人档案格式无效".into())
}

fn save_profiles(
    conn: &Connection,
    workspace_id: &str,
    profiles: Vec<VoiceProfile>,
) -> Result<Arc<[VoiceProfile]>, String> {
    let data = serde_json::to_value(&profiles).map_err(|_| "说话人档案格式无效")?;
    let raw = credential_vault::encrypt_json(workspace_id, PURPOSE, &data)?;
    conn.execute(
        "INSERT INTO settings(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![KEY, raw],
    )
    .map_err(db)?;
    Ok(profiles.into())
}

pub(crate) fn recognition_profiles(
    conn: &Connection,
    workspace_id: &str,
) -> Result<Arc<[VoiceProfile]>, String> {
    profiles(conn, workspace_id).map(Into::into)
}

pub(crate) fn normalize(vector: &mut [f32]) -> Option<()> {
    let norm = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
    if !norm.is_finite() || norm <= f32::EPSILON {
        return None;
    }
    vector.iter_mut().for_each(|value| *value /= norm);
    Some(())
}

pub(crate) fn matching_name<'a>(voice: &[f32], profiles: &'a [VoiceProfile]) -> Option<&'a str> {
    let mut best = None;
    let mut best_score = -1.0_f32;
    let mut runner_up = -1.0_f32;
    for profile in profiles.iter().filter(|profile| {
        profile.model == meeting_speech::speaker_embedding_model_id()
            && profile.voice.len() == voice.len()
    }) {
        let score = profile
            .voice
            .iter()
            .zip(voice)
            .map(|(a, b)| a * b)
            .sum::<f32>();
        if score > best_score {
            runner_up = best_score;
            best_score = score;
            best = Some(profile.info.name.as_str());
        } else {
            runner_up = runner_up.max(score);
        }
    }
    // 既要有足够相似度，也要和候选中的第二名拉开距离。
    best.filter(|_| best_score >= 0.72 && best_score - runner_up >= 0.10)
}

fn clean_name(name: &str) -> Result<String, String> {
    let name = name.trim();
    bounded(name, 100, "说话人姓名", true)?;
    if name.chars().any(char::is_control) {
        return Err("说话人姓名包含无效字符".into());
    }
    Ok(name.into())
}

fn check_unique(profiles: &[VoiceProfile], name: &str, except: Option<&str>) -> Result<(), String> {
    let name = name.to_lowercase();
    if profiles.iter().any(|profile| {
        Some(profile.info.id.as_str()) != except && profile.info.name.to_lowercase() == name
    }) {
        return Err("已有同名的说话人，请使用已有档案或填写可区分的姓名".into());
    }
    Ok(())
}

#[tauri::command]
pub fn meeting_speaker_profiles(
    state: State<'_, AppState>,
    workspace_id: String,
) -> Result<Vec<ProfileInfo>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    workspace(&store, &workspace_id)?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let mut names: Vec<_> = profiles(&conn, &workspace_id)?
        .into_iter()
        .map(|profile| profile.info)
        .collect();
    names.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    Ok(names)
}

#[tauri::command]
pub fn meeting_speaker_profile_rename(
    state: State<'_, AppState>,
    workspace_id: String,
    profile_id: String,
    revision: u32,
    name: String,
) -> Result<ProfileInfo, String> {
    let name = clean_name(&name)?;
    change_profile(&state, &workspace_id, &profile_id, revision, Some(name))?
        .ok_or_else(|| PROFILE_CONFLICT.into())
}

#[tauri::command]
pub fn meeting_speaker_profile_delete(
    state: State<'_, AppState>,
    workspace_id: String,
    profile_id: String,
    revision: u32,
) -> Result<(), String> {
    change_profile(&state, &workspace_id, &profile_id, revision, None)?;
    Ok(())
}

fn change_profile(
    state: &AppState,
    workspace_id: &str,
    profile_id: &str,
    revision: u32,
    name: Option<String>,
) -> Result<Option<ProfileInfo>, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    workspace(&store, workspace_id)?;
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(db)?;
    let mut items = profiles(&tx, workspace_id)?;
    let index = items
        .iter()
        .position(|profile| profile.info.id == profile_id && profile.info.revision == revision)
        .ok_or(PROFILE_CONFLICT)?;
    let changed = if let Some(name) = name {
        check_unique(&items, &name, Some(profile_id))?;
        let info = &mut items[index].info;
        info.name = name;
        info.revision = info.revision.checked_add(1).ok_or(PROFILE_CONFLICT)?;
        Some(info.clone())
    } else {
        items.remove(index);
        None
    };
    let updated = save_profiles(&tx, workspace_id, items)?;
    tx.commit().map_err(db)?;
    meeting_realtime::refresh_speaker_profiles(workspace_id, &store.generation, updated);
    Ok(changed)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleRange {
    start_ms: i64,
    end_ms: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkRequest {
    #[serde(default)]
    single_segment: bool,
    sample_range: Option<SampleRange>,
    segment_id: String,
    start_ms: i64,
    end_ms: i64,
    session_id: Option<String>,
    revision: Option<i64>,
    name: Option<String>,
    profile_id: Option<String>,
    remember: bool,
}

#[tauri::command]
pub async fn meeting_mark_speaker(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    id: String,
    request: MarkRequest,
) -> Result<Value, String> {
    identifier(&request.segment_id)?;
    if request.start_ms < 0 || request.end_ms < request.start_ms {
        return Err("转录时间无效".into());
    }
    let (generation, mut meeting, name, sample) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        workspace(&store, &workspace_id)?;
        let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
        let name = match (&request.name, &request.profile_id, request.remember) {
            (Some(name), None, _) => clean_name(name)?,
            (None, Some(id), false) => {
                profiles(&conn, &workspace_id)?
                    .into_iter()
                    .find(|profile| profile.info.id == *id)
                    .ok_or(PROFILE_CONFLICT)?
                    .info
                    .name
            }
            _ => return Err("请选择已有说话人或输入姓名".into()),
        };
        let mut meeting = read(&conn, &id)?;
        let (start, end) = if let Some(session_id) = &request.session_id {
            let names = meeting["speakerNames"]
                .as_object()
                .ok_or("会议说话人格式无效")?;
            meeting_realtime::mark_live_speaker(
                &store,
                &id,
                session_id,
                (&request.segment_id, request.single_segment),
                (request.start_ms, request.end_ms),
                &name,
                names,
            )?
        } else {
            let tx = conn.transaction().map_err(db)?;
            let range = mark_saved(&tx, &id, &mut meeting, &request, &name)?;
            tx.commit().map_err(db)?;
            range
        };
        let sample = request.remember.then(|| {
            let range = request.sample_range.unwrap_or(SampleRange {
                start_ms: start,
                end_ms: end.min(start.saturating_add(MAX_SAMPLE_MS)),
            });
            if range.start_ms < start || range.end_ms > end {
                return Err("所选声纹范围已超出当前发言，请重新选取".into());
            }
            read_sample(&conn, &id, range)
        });
        (store.generation.clone(), meeting, name, sample)
    };

    let warning = if let Some(sample) = sample {
        match enroll(&app, &state, &workspace_id, &generation, name, sample).await {
            Ok(()) => None,
            Err(error) => Some(format!("已标记本次发言。未记住声纹，{error}")),
        }
    } else {
        None
    };
    // 提取声纹时录音仍可写入，返回当前版本供前端合并。
    if request.remember {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        if context(&store, &workspace_id, &generation).is_ok() {
            let conn = store.conn.lock().map_err(|e| e.to_string())?;
            if let Ok(value) = read(&conn, &id) {
                meeting = value;
            }
        }
    }
    let mut result =
        json!({"meeting":meeting, "remembered": request.remember && warning.is_none()});
    if let Some(warning) = warning {
        result["warning"] = json!(warning);
    }
    Ok(result)
}

fn mark_saved(
    conn: &Connection,
    id: &str,
    meeting: &mut Value,
    request: &MarkRequest,
    name: &str,
) -> Result<(i64, i64), String> {
    let revision = meeting["revision"].as_i64().ok_or("会议版本无效")?;
    if request.revision != Some(revision) {
        return Err(super::CONFLICT.into());
    }
    let segment = meeting["segments"]
        .as_array_mut()
        .and_then(|segments| {
            segments
                .iter_mut()
                .find(|segment| text(segment, "id") == request.segment_id)
        })
        .ok_or("此转录片段已变化，请重新选择")?;
    let start = segment["startMs"].as_i64().ok_or("转录时间无效")?;
    let end = segment["endMs"].as_i64().ok_or("转录时间无效")?;
    if (start, end) != (request.start_ms, request.end_ms) {
        return Err("此转录片段已变化，请重新选择".into());
    }
    let previous = text(segment, "speaker").to_owned();
    let upgrading_single = !request.single_segment && previous.starts_with("single-speaker:");
    let key = match previous.as_str() {
        old if old.is_empty() || request.single_segment || upgrading_single => {
            let key = if request.single_segment {
                single_key()
            } else {
                manual_key()
            };
            segment
                .as_object_mut()
                .ok_or("片段无效")?
                .remove("speakerCandidate");
            segment["speaker"] = json!(key);
            conn.execute(
                "UPDATE meeting_segments SET data=?1 WHERE meeting_id=?2 AND id=?3",
                params![segment.to_string(), id, request.segment_id],
            )
            .map_err(db)?;
            key
        }
        key => key.to_owned(),
    };
    let orphaned = (request.single_segment || upgrading_single)
        && !previous.is_empty()
        && !meeting["segments"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| text(s, "speaker") == previous);
    let names = meeting["speakerNames"]
        .as_object_mut()
        .ok_or("会议说话人格式无效")?;
    if orphaned {
        names.remove(&previous);
    }
    if !names.contains_key(&key) && names.len() >= MAX_SPEAKER_NAMES {
        return Err("本场会议已达到说话人标记上限".into());
    }
    names.insert(key, json!(name));
    stale_analysis(meeting);
    write_metadata(conn, meeting, revision)?;
    Ok((start, end))
}

pub(crate) fn single_key() -> String {
    format!("single-speaker:{}", uuid::Uuid::now_v7())
}

pub(crate) fn manual_key() -> String {
    format!("manual-speaker:{}", uuid::Uuid::now_v7())
}

pub(super) fn sample_pcm(
    conn: &Connection,
    id: &str,
    range: SampleRange,
) -> Result<Vec<u8>, String> {
    let (start, end) = (range.start_ms, range.end_ms);
    if start < 0 || end <= start || end - start > MAX_SAMPLE_MS {
        return Err("请在当前发言中选择不超过 20 秒的录音".into());
    }
    if end - start < MIN_SAMPLE_MS {
        return Err(SHORT_SAMPLE.into());
    }
    super::speakers::read_interval(conn, id, start..end)
}

fn read_sample(conn: &Connection, id: &str, range: SampleRange) -> Result<Vec<f32>, String> {
    Ok(sample_pcm(conn, id, range)?
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&bytes| f32::from(i16::from_le_bytes(bytes)) / 32768.0)
        .collect())
}

async fn enroll(
    app: &AppHandle,
    state: &AppState,
    workspace_id: &str,
    generation: &std::path::PathBuf,
    name: String,
    sample: Result<Vec<f32>, String>,
) -> Result<(), String> {
    let sample = sample?;
    let path = meeting_speech::speaker_model_path(app)?;
    let extraction = tokio::task::spawn_blocking(move || {
        let _slot = ENROLLMENT
            .try_lock()
            .map_err(|_| "正在登记另一份声纹，请稍后重试")?;
        let _model = meeting_speech::model_read_lock(&path)?;
        let (diarizer, extractor) = meeting_speech::load_live_speaker_models(&path)?;
        enrollment_voice(&diarizer, &extractor, &sample)
    });
    let voice = tokio::time::timeout(std::time::Duration::from_secs(30), extraction)
        .await
        .map_err(|_| "声纹提取超时，请稍后重试")?
        .map_err(|_| "声纹提取任务异常退出")??;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    context(&store, workspace_id, generation)?;
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(db)?;
    let mut all = profiles(&tx, workspace_id)?;
    check_unique(&all, &name, None)?;
    if all.len() >= MAX_PROFILES {
        return Err("本机说话人档案已满，请先移除不再使用的档案".into());
    }
    all.push(VoiceProfile {
        info: ProfileInfo {
            id: uuid::Uuid::now_v7().to_string(),
            name,
            revision: 1,
        },
        model: meeting_speech::speaker_embedding_model_id().into(),
        voice,
    });
    let updated = save_profiles(&tx, workspace_id, all)?;
    tx.commit().map_err(db)?;
    meeting_realtime::refresh_speaker_profiles(workspace_id, generation, updated);
    Ok(())
}

pub(crate) fn embedding(
    extractor: &SpeakerEmbeddingExtractor,
    samples: &[f32],
) -> Option<Vec<f32>> {
    let stream = extractor.create_stream()?;
    stream.accept_waveform(SAMPLE_RATE, samples);
    stream.input_finished();
    if !extractor.is_ready(&stream) {
        return None;
    }
    let mut voice = extractor.compute(&stream)?;
    normalize(&mut voice)?;
    Some(voice)
}

fn enrollment_voice(
    diarizer: &OfflineSpeakerDiarization,
    extractor: &SpeakerEmbeddingExtractor,
    samples: &[f32],
) -> Result<Vec<f32>, String> {
    let result = diarizer.process(samples).ok_or("无法分析这段录音")?;
    let duration_ms = (samples.len() / 16) as i64;
    let regions: Vec<_> = result
        .sort_by_start_time()
        .into_iter()
        .filter(|t| t.speaker >= 0 && t.start.is_finite() && t.end.is_finite())
        .filter_map(|t| {
            let start = ((t.start * 1000.0).round() as i64).clamp(0, duration_ms);
            let end = ((t.end * 1000.0).round() as i64).clamp(0, duration_ms);
            (end > start).then_some((start, end, t.speaker))
        })
        .collect();
    let ranges = enrollment_ranges(&regions)?;
    let mut clean = Vec::new();
    for (start, end) in ranges {
        clean.extend_from_slice(&samples[start as usize * 16..end as usize * 16]);
    }
    embedding(extractor, &clean).ok_or_else(|| SHORT_SAMPLE.into())
}

// 跳过交叠语音与短暂插话，合并同一人被停顿分开的发言。身份不明确时由用户试听选段。
fn enrollment_ranges(regions: &[(i64, i64, i32)]) -> Result<Vec<(i64, i64)>, String> {
    let clean = meeting_realtime::exclusive_regions(regions);
    let mut durations = std::collections::HashMap::new();
    for &(start, end, speaker) in &clean {
        *durations.entry(speaker).or_insert(0i64) += end - start;
    }
    let (&speaker, &duration) = durations
        .iter()
        .max_by_key(|(_, ms)| **ms)
        .ok_or(SHORT_SAMPLE)?;
    let others = durations.values().sum::<i64>() - duration;
    if others > 1000 || others * 5 > duration {
        return Err("有多人发言，请试听并选取目标说话人的单人区间".into());
    }
    if duration < MIN_SAMPLE_MS {
        return Err(SHORT_SAMPLE.into());
    }
    Ok(clean
        .into_iter()
        .filter_map(|(start, end, id)| (id == speaker).then_some((start, end)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Store;

    #[test]
    fn enrollment_skips_overlap_and_interjections_but_rejects_ambiguous_voices() {
        assert_eq!(
            enrollment_ranges(&[(0, 2000, 1), (1600, 2400, 2), (2600, 4700, 1)]).unwrap(),
            vec![(0, 1600), (2600, 4700)]
        );
        assert!(enrollment_ranges(&[(0, 4000, 1), (4000, 7000, 2)]).is_err());
        assert!(enrollment_ranges(&[(0, 3000, 1), (1000, 3000, 2)]).is_err());
        assert!(enrollment_ranges(&[]).is_err());
    }

    #[test]
    #[ignore = "使用临时目录内的本机模型与单人语音样例"]
    fn local_voice_roundtrips_through_encrypted_profiles() {
        let path =
            std::path::PathBuf::from(std::env::var_os("PERCH_TEST_SPEAKER_MODEL_DIR").unwrap());
        let wave =
            sherpa_onnx::Wave::read(&std::env::var("PERCH_TEST_SINGLE_WAV").unwrap()).unwrap();
        let (diarizer, extractor) = meeting_speech::load_live_speaker_models(&path).unwrap();
        let voice = enrollment_voice(&diarizer, &extractor, wave.samples()).unwrap();
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().join("fixture")).unwrap();
        let conn = store.conn.lock().unwrap();
        save_profiles(
            &conn,
            &store.workspace_id,
            vec![profile("测试", voice.clone())],
        )
        .unwrap();
        let saved = profiles(&conn, &store.workspace_id).unwrap();
        assert_eq!(matching_name(&voice, &saved), Some("测试"));
    }

    fn profile(name: &str, voice: Vec<f32>) -> VoiceProfile {
        VoiceProfile {
            info: ProfileInfo {
                id: uuid::Uuid::now_v7().to_string(),
                name: name.into(),
                revision: 1,
            },
            model: meeting_speech::speaker_embedding_model_id().into(),
            voice,
        }
    }

    #[test]
    fn encrypted_profiles_reload_and_match_only_a_clear_candidate() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open_at(temp.path().join("speaker-workspace")).unwrap();
        let conn = store.conn.lock().unwrap();
        save_profiles(
            &conn,
            &store.workspace_id,
            vec![
                profile("林晓", vec![1.0, 0.0]),
                profile("何晨", vec![0.0, 1.0]),
            ],
        )
        .unwrap();
        let raw: String = conn
            .query_row("SELECT value FROM settings WHERE key=?1", [KEY], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(!raw.contains("林晓"));
        assert!(profiles(&conn, "another-workspace").is_err());
        let bank = recognition_profiles(&conn, &store.workspace_id).unwrap();
        assert_eq!(matching_name(&[1.0, 0.0], &bank), Some("林晓"));
        assert_eq!(matching_name(&[0.0, 1.0], &bank), Some("何晨"));
        assert_eq!(matching_name(&[0.707, 0.707], &bank), None);
        assert_eq!(matching_name(&[1.0, 0.0, 0.0], &bank), None);
        assert_eq!(
            matching_name(
                &[1.0, 0.0],
                &[
                    profile("林晓", vec![1.0, 0.0]),
                    profile("相近候选", vec![0.98, 0.18]),
                ]
            ),
            None
        );
        let first = &bank[0].info;
        drop(conn);
        let workspace_id = store.workspace_id.clone();
        let state = AppState {
            store: Mutex::new(store),
        };
        let renamed = change_profile(
            &state,
            &workspace_id,
            &first.id,
            first.revision,
            Some("林老师".into()),
        )
        .unwrap()
        .unwrap();
        assert_eq!(renamed.revision, 2);
        assert!(change_profile(&state, &workspace_id, &first.id, first.revision, None).is_err());
        {
            let store = state.store.lock().unwrap();
            let conn = store.conn.lock().unwrap();
            let fresh = recognition_profiles(&conn, &workspace_id).unwrap();
            assert_eq!(matching_name(&[1.0, 0.0], &fresh), Some("林老师"));
        }
        change_profile(&state, &workspace_id, &first.id, renamed.revision, None).unwrap();
        let store = state.store.lock().unwrap();
        let conn = store.conn.lock().unwrap();
        let fresh = recognition_profiles(&conn, &workspace_id).unwrap();
        assert_eq!(matching_name(&[1.0, 0.0], &fresh), None);
    }

    #[test]
    fn marks_a_saved_unknown_segment_with_revision_check_and_reads_only_its_audio() {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open_at(temp.path().join("mark-workspace")).unwrap();
        let mut conn = store.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO meetings VALUES ('meeting',1,?1)",
            [json!({
                "id":"meeting", "revision":1, "title":"周会", "analysis":{"stale":false,"actionItems":[]}
            })
            .to_string()],
        )
        .unwrap();
        for (id, sequence, value) in [("a", 0, 0.25), ("b", 1, 0.5)] {
            let pcm = ((value * 32768.0) as i16).to_le_bytes().repeat(16 * 2_000);
            conn.execute("INSERT INTO meeting_audio_chunks (meeting_id,chunk_id,sequence,duration_ms,pcm) VALUES ('meeting',?1,?2,2000,?3)", params![id, sequence, pcm]).unwrap();
        }
        super::super::insert_segment(
            &conn,
            "meeting",
            &json!({
                "id":"segment","startMs":1_000,"endMs":3_600,"text":"我来补充计划。"
            }),
            None,
        )
        .unwrap();
        let request = MarkRequest {
            single_segment: false,
            sample_range: None,
            segment_id: "segment".into(),
            start_ms: 1_000,
            end_ms: 3_600,
            session_id: None,
            revision: Some(1),
            name: Some("林晓".into()),
            profile_id: None,
            remember: true,
        };
        let tx = conn.transaction().unwrap();
        let mut meeting = read(&tx, "meeting").unwrap();
        let (start, end) = mark_saved(&tx, "meeting", &mut meeting, &request, "林晓").unwrap();
        tx.commit().unwrap();
        let updated = read(&conn, "meeting").unwrap();
        let key = updated["segments"][0]["speaker"].as_str().unwrap();
        assert_eq!(updated["speakerNames"][key], "林晓");
        assert_eq!(updated["analysis"]["stale"], true);
        assert_eq!(updated["revision"], 2);
        let samples = read_sample(
            &conn,
            "meeting",
            SampleRange {
                start_ms: start,
                end_ms: end,
            },
        )
        .unwrap();
        assert_eq!(samples.len(), 2_600 * 16);
        for (start_ms, end_ms) in [(-1, 3000), (0, 2400), (0, 20001), (1_000, 4500)] {
            assert!(sample_pcm(&conn, "meeting", SampleRange { start_ms, end_ms }).is_err());
        }
        assert_eq!(samples[1_000 * 16 - 1], 0.25);
        assert_eq!(samples[1_000 * 16], 0.5);
        assert!(mark_saved(&conn, "meeting", &mut meeting, &request, "迟到的编辑").is_err());
        super::super::insert_segment(
            &conn,
            "meeting",
            &json!({"id":"other","startMs":3600,"endMs":4000,"text":"另一段","speaker":key}),
            None,
        )
        .unwrap();
        let mut saved = read(&conn, "meeting").unwrap();
        let single = MarkRequest {
            revision: Some(2),
            single_segment: true,
            ..request
        };
        mark_saved(&conn, "meeting", &mut saved, &single, "另一人").unwrap();
        let result = read(&conn, "meeting").unwrap();
        let isolated = text(&result["segments"][0], "speaker");
        assert!(isolated.starts_with("single-speaker:"));
        assert_eq!(result["speakerNames"][isolated], "另一人");
        assert_eq!(result["segments"][1]["speaker"], key);
        assert_eq!(result["speakerNames"][key], "林晓");
    }

    #[test]
    #[ignore = "需要已安装的说话人模型和 sherpa-onnx 公开四人中文 WAV 样例"]
    fn local_model_matches_a_different_utterance_after_enrollment() {
        let path =
            std::path::PathBuf::from(std::env::var_os("PERCH_TEST_SPEAKER_MODEL_DIR").unwrap());
        let sample = std::env::var("PERCH_PUBLIC_DIARIZATION_SAMPLE").unwrap();
        let wave = sherpa_onnx::Wave::read(&sample).unwrap();
        let (diarizer, extractor) = meeting_speech::load_live_speaker_models(&path).unwrap();
        let turns = diarizer
            .process(wave.samples())
            .unwrap()
            .sort_by_start_time();
        let clear: Vec<_> = turns
            .iter()
            .filter(|turn| {
                turn.end - turn.start > 1.8
                    && !turns.iter().any(|other| {
                        other.speaker != turn.speaker
                            && other.start < turn.end
                            && other.end > turn.start
                    })
            })
            .collect();
        let (first, again) = clear
            .iter()
            .filter(|turn| turn.end - turn.start > 2.8)
            .find_map(|a| {
                clear
                    .iter()
                    .find(|b| a.speaker == b.speaker && (b.start > a.end || b.end < a.start))
                    .map(|b| (a, b))
            })
            .unwrap_or_else(|| {
                let spans: Vec<_> = turns
                    .iter()
                    .map(|turn| (turn.speaker, turn.start, turn.end))
                    .collect();
                panic!("公开样例应含同一人两段独立发言，模型分段为 {spans:?}");
            });
        let other = clear
            .iter()
            .find(|turn| turn.speaker != first.speaker)
            .unwrap();
        let region = |turn: &sherpa_onnx::OfflineSpeakerDiarizationSegment| {
            let start = (turn.start * SAMPLE_RATE as f32) as usize;
            let end = (turn.end * SAMPLE_RATE as f32) as usize;
            &wave.samples()[start..end.min(wave.samples().len())]
        };
        let learned = enrollment_voice(&diarizer, &extractor, region(first)).unwrap();
        let bank = [profile("林晓", learned)];
        let same = embedding(&extractor, region(again)).unwrap();
        let different = embedding(&extractor, region(other)).unwrap();
        assert_eq!(matching_name(&same, &bank), Some("林晓"));
        assert_eq!(matching_name(&different, &bank), None);
        assert!(enrollment_voice(&diarizer, &extractor, &[0.0; 3 * SAMPLE_RATE as usize]).is_err());
    }
}
