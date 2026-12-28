//! 本机重转只生成候选稿。用户确认后由原生端按工作空间和原会议版本提交。
use super::*;
use crate::meeting_speech::sensevoice::SenseVoice;
use tauri::Manager;

const CHANGED: &str = "会议已变化，请重新转写";
const CANCELLED: &str = "本机重新转写已取消";
const WINDOW_MS: i64 = 24_000;

#[derive(Default)]
pub(crate) struct Replays(Mutex<Option<Arc<Replay>>>);

struct Replay {
    workspace: String,
    meeting: String,
    generation: PathBuf,
    revision: i64,
    request: String,
    model: MeetingSpeechModel,
    cancelled: AtomicBool,
    preview: Mutex<Option<Preview>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Preview {
    segments: Vec<TranscriptEntry>,
    speaker_names: HashMap<String, String>,
}

impl Replay {
    fn check(&self, store: &Store) -> Result<(), String> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(CANCELLED.into());
        }
        meetings::context(store, &self.workspace, &self.generation)?;
        ensure_idle(&self.workspace, &self.meeting)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let revision = conn
            .query_row(
                "SELECT revision FROM meetings WHERE id=?1",
                [&self.meeting],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        if revision != Some(self.revision) {
            return Err(CHANGED.into());
        }
        Ok(())
    }

    fn commit(&self, store: &Store, preview: &Preview) -> Result<Value, String> {
        self.check(store)?;
        let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut value = meetings::read(&tx, &self.meeting)?;
        let duration = value["durationMs"].as_i64().ok_or("录音时长无效")?;
        if value["revision"] != self.revision || preview.segments.is_empty() {
            return Err(CHANGED.into());
        }
        meetings::clear_full_transcript(&tx, &self.meeting)?;
        for entry in &preview.segments {
            let segment = json!(entry);
            meetings::validate_segment(&segment, duration)?;
            meetings::insert_segment(&tx, &self.meeting, &segment, None)?;
        }
        value["speakerNames"] = json!(preview.speaker_names);
        value["transcriptionModelId"] = json!(self.model);
        meetings::stale_analysis(&mut value);
        meetings::write_metadata(&tx, &mut value, self.revision)?;
        let saved = meetings::read(&tx, &self.meeting)?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(saved)
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReplayOptions {
    revision: i64,
    request_id: String,
    model: MeetingSpeechModel,
    speakers: bool,
}

#[tauri::command]
pub(crate) async fn meeting_local_preview(
    app: AppHandle,
    workspace_id: String,
    id: String,
    options: ReplayOptions,
    on_progress: Channel<u8>,
) -> Result<Value, String> {
    use tokio::sync::Semaphore;
    static RUN: Semaphore = Semaphore::const_new(1);
    let permit = RUN
        .try_acquire()
        .map_err(|_| "上一场转写正在收尾，请稍后重试")?;
    options.model.check_supported()?;
    let path = meeting_speech::model_path(&app, options.model)?;
    let speakers = options
        .speakers
        .then(|| meeting_speech::speaker_model_path(&app))
        .transpose()?;
    uuid::Uuid::parse_str(&options.request_id).map_err(|_| "转写请求标识无效")?;
    let state = app.state::<AppState>();
    let replay = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let job = Arc::new(Replay {
            workspace: workspace_id,
            meeting: id,
            generation: store.generation.clone(),
            revision: options.revision,
            request: options.request_id,
            model: options.model,
            cancelled: AtomicBool::new(false),
            preview: Mutex::new(None),
        });
        job.check(&store)?;
        job
    };
    let jobs = app.state::<Replays>();
    *jobs.0.lock().map_err(|e| e.to_string())? = Some(replay.clone());
    let worker = replay.clone();
    let handle = app.clone();
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let state = handle.state::<AppState>();
        transcribe(
            &worker,
            &state.store,
            &path,
            speakers
                .as_deref()
                .map(speakers::ReplaySpeakers::load)
                .transpose()?,
            |percent| {
                let _ = on_progress.send(percent);
            },
        )
    })
    .await
    .map_err(|_| "本机重新转写中断".to_string())
    .and_then(|r| r);
    let mut active = jobs.0.lock().map_err(|e| e.to_string())?;
    if !active.as_ref().is_some_and(|job| Arc::ptr_eq(job, &replay)) {
        return Err(CANCELLED.into());
    }
    match result {
        Ok(preview) => {
            let value = json!(preview);
            *replay.preview.lock().map_err(|e| e.to_string())? = Some(preview);
            Ok(value)
        }
        Err(error) => {
            *active = None;
            Err(error)
        }
    }
}

#[tauri::command]
pub(crate) async fn meeting_local_finish(
    state: State<'_, AppState>,
    jobs: State<'_, Replays>,
    workspace_id: String,
    id: String,
    request_id: String,
    apply: bool,
) -> Result<Option<Value>, String> {
    let mut active = jobs.0.lock().map_err(|e| e.to_string())?;
    let job = active
        .as_ref()
        .filter(|j| j.workspace == workspace_id && j.meeting == id && j.request == request_id)
        .ok_or("转写预览已失效，请重新转写")?;
    let saved = if apply {
        let preview = job.preview.lock().map_err(|e| e.to_string())?;
        let store = state.store.lock().map_err(|e| e.to_string())?;
        Some(job.commit(&store, preview.as_ref().ok_or("请等待转写完成")?)?)
    } else {
        job.cancelled.store(true, Ordering::Release);
        None
    };
    *active = None;
    Ok(saved)
}

// 最多读入一个窗口。优先在尾部的自然停顿切分，下一次从实际切点继续。
fn window_len(samples: &[f32], window_ms: i64) -> usize {
    if samples.len() < window_ms as usize * 16 {
        return samples.len();
    }
    let mut quiet = 0;
    for (i, part) in samples
        .as_chunks::<320>()
        .0
        .iter()
        .enumerate()
        .rev()
        .take(300)
    {
        if has_audible_signal(part) {
            quiet = 0;
        } else {
            quiet += 1;
        }
        if quiet == 12 {
            return (i + 6) * 320;
        }
    }
    samples.len()
}

fn transcribe(
    job: &Replay,
    store: &Mutex<Store>,
    path: &Path,
    mut speaker: Option<speakers::ReplaySpeakers>,
    progress: impl Fn(u8),
) -> Result<Preview, String> {
    let (duration, profiles) = {
        let store = store.lock().map_err(|e| e.to_string())?;
        job.check(&store)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let value = meetings::read(&conn, &job.meeting)?;
        let duration = value["durationMs"]
            .as_i64()
            .filter(|d| *d > 0)
            .ok_or("会议尚无录音")?;
        let profiles = if speaker.is_some() {
            speaker_profiles::recognition_profiles(&conn, &job.workspace)?
        } else {
            Arc::from([])
        };
        (duration, profiles)
    };
    let _guard = meeting_speech::model_read_lock(path)?;
    let mut decode = batch_decoder(job.model, path)?;
    let mut offset = 0;
    let mut segments = Vec::new();
    let mut bytes = 0;
    // SenseVoice 内部会再切短句，较长的说话人聚类窗口能减少跨窗口身份漂移。
    let window_ms = if speaker.is_some() && job.model == MeetingSpeechModel::SenseVoice {
        60_000
    } else {
        WINDOW_MS
    };
    while offset < duration {
        let mut pcm = {
            let store = store.lock().map_err(|e| e.to_string())?;
            job.check(&store)?;
            let conn = store.conn.lock().map_err(|e| e.to_string())?;
            meetings::speakers::read_interval(
                &conn,
                &job.meeting,
                offset..(offset + window_ms).min(duration),
            )?
        };
        let mut samples: Vec<_> = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&pair| f32::from(i16::from_le_bytes(pair)) / 32768.0)
            .collect();
        samples.truncate(window_len(&samples, window_ms));
        pcm.truncate(samples.len() * 2);
        let length = (samples.len() / 16) as i64;
        let turns = speaker
            .as_mut()
            .map(|s| s.turns(&samples))
            .unwrap_or_default();
        // 相邻不同发言人之间切段，保留停顿和未分类的音频，不丢掉交界处的发言。
        let cuts = turns
            .windows(2)
            .filter(|w| w[0].speaker != w[1].speaker)
            .map(|w| (w[0].end_ms + w[1].start_ms) / 2)
            .chain([length]);
        let mut from = 0;
        for to in cuts {
            if job.cancelled.load(Ordering::Acquire) {
                return Err(CANCELLED.into());
            }
            if to <= from {
                continue;
            }
            let a = from as usize * 16;
            let b = to as usize * 16;
            for (start, end, text) in decode(&samples[a..b], &pcm[a * 2..b * 2], &job.cancelled)? {
                bytes += text.len() + 1;
                if bytes > MAX_TEXT_BYTES || segments.len() >= 50_000 {
                    return Err("重新转写内容过长".into());
                }
                let start = start + from;
                let end = end + from;
                let speaker = dominant_speaker(&turns, start, end).map(speaker_key);
                segments.push(TranscriptEntry {
                    id: format!("replay:{}:{}", job.request, segments.len()),
                    start_ms: start + offset,
                    end_ms: end + offset,
                    speaker_candidate: if speaker.is_none() {
                        candidate(&turns, start, end)
                    } else {
                        None
                    },
                    speaker,
                    text,
                });
            }
            from = to;
        }
        offset += length;
        progress((offset * 100 / duration) as u8);
    }
    if segments.is_empty() {
        return Err("没有识别到有效语音，原转录已保留".into());
    }
    let store = store.lock().map_err(|e| e.to_string())?;
    job.check(&store)?;
    let speaker_names = speaker.map(|s| s.names(&profiles)).unwrap_or_default();
    Ok(Preview {
        segments,
        speaker_names,
    })
}

// 只处理已封存、未转写的手机录音。网络回执与本机模型处理相互独立。
pub(crate) fn transcribe_upload(
    app: &AppHandle<impl tauri::Runtime>,
    generation: PathBuf,
    id: String,
    revision: i64,
) -> Result<bool, String> {
    let state = app.state::<AppState>();
    let (job, diarize) = {
        let store = state.store.lock().map_err(|_| CHANGED)?;
        if store.generation != generation {
            return Err(CHANGED.into());
        }
        let Some((model, diarize)) = meeting_speech::upload_model(&store)? else {
            return Ok(false);
        };
        let conn = store.conn.lock().map_err(|_| CHANGED)?;
        let value = meetings::read(&conn, &id)?;
        if value["revision"] != revision
            || value["mobileUpload"]["finished"] != true
            || !value["segments"].as_array().is_some_and(Vec::is_empty)
        {
            return Ok(false);
        }
        (
            Replay {
                workspace: store.workspace_id.clone(),
                meeting: id,
                generation,
                revision,
                request: uuid::Uuid::now_v7().to_string(),
                model,
                cancelled: AtomicBool::new(false),
                preview: Mutex::new(None),
            },
            diarize,
        )
    };
    job.model.check_supported()?;
    let path = meeting_speech::model_path(app, job.model)?;
    // 自动收尾时说话人模型不可用仍须保留文字，手动重转保持原有的严格校验。
    let speaker = if diarize {
        meeting_speech::speaker_model_path(app)
            .and_then(|p| speakers::ReplaySpeakers::load(&p))
            .ok()
    } else {
        None
    };
    let preview = transcribe(&job, &state.store, &path, speaker, |_| {})?;
    let store = state.store.lock().map_err(|_| CHANGED)?;
    job.commit(&store, &preview)?;
    Ok(true)
}

fn dominant_speaker(turns: &[Turn], start: i64, end: i64) -> Option<u32> {
    if end <= start {
        return None;
    }
    let mut totals = HashMap::<u32, i64>::new();
    for turn in turns {
        let overlap = turn.end_ms.min(end) - turn.start_ms.max(start);
        if overlap > 0 {
            *totals.entry(turn.speaker).or_insert(0) += overlap;
        }
    }
    let (&best_id, &best_time) = totals.iter().max_by_key(|(_, time)| *time)?;
    let other_max = totals
        .iter()
        .filter(|(&id, _)| id != best_id)
        .map(|(_, &time)| time)
        .max()
        .unwrap_or(0);
    (best_time >= 300 && best_time * 2 > end - start && other_max * 3 < best_time)
        .then_some(best_id)
}

type BatchDecoder =
    dyn FnMut(&[f32], &[u8], &AtomicBool) -> Result<Vec<(i64, i64, String)>, String>;

fn batch_decoder(model: MeetingSpeechModel, path: &Path) -> Result<Box<BatchDecoder>, String> {
    if model == MeetingSpeechModel::SenseVoice {
        let mut engine = SenseVoice::new(path)?;
        let mut offset = 0;
        return Ok(Box::new(move |samples, _, _| {
            let mut lines = engine.feed(samples, true)?;
            for (start, end, _) in &mut lines {
                *start -= offset;
                *end -= offset;
            }
            offset += (samples.len() / 16) as i64;
            Ok(lines)
        }));
    }
    let mut recognize: Box<WindowDecoder> = if let Some(kind) = model.audio_cpp_model() {
        let decode = r2t2::Stream::batch(kind, path)?;
        Box::new(move |_, pcm, cancelled| decode(pcm, cancelled))
    } else {
        let recognizer = meeting_speech::acquire(model, path)?;
        Box::new(move |samples, _, cancelled| {
            let stream = recognizer.create_stream();
            stream.accept_waveform(SAMPLE_RATE, samples);
            stream.accept_waveform(SAMPLE_RATE, &[0.; 8000]);
            stream.input_finished();
            while recognizer.is_ready(&stream) {
                if cancelled.load(Ordering::Acquire) {
                    return Err(CANCELLED.into());
                }
                recognizer.decode(&stream);
            }
            recognizer
                .get_result(&stream)
                .map(|r| r.text)
                .ok_or_else(|| "无法读取转写结果".into())
        })
    };
    Ok(Box::new(move |samples, pcm, cancelled| {
        if !has_audible_signal(samples) {
            return Ok(vec![]);
        }
        let text = recognize(samples, pcm, cancelled)?;
        let text = text.trim();
        Ok(if text.is_empty() {
            vec![]
        } else {
            vec![(0, (samples.len() / 16) as i64, text.into())]
        })
    }))
}

type WindowDecoder = dyn FnMut(&[f32], &[u8], &AtomicBool) -> Result<String, String>;

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture(pcm: Vec<u8>) -> (tempfile::TempDir, Mutex<Store>, Replay) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open_at(temp.path().join("workspace")).unwrap();
        let job = Replay {
            workspace: store.workspace_id.clone(),
            meeting: "meeting".into(),
            generation: store.generation.clone(),
            revision: 1,
            request: uuid::Uuid::now_v7().to_string(),
            model: MeetingSpeechModel::SenseVoice,
            cancelled: AtomicBool::new(false),
            preview: Mutex::new(None),
        };
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO meetings VALUES ('meeting',1,?1)",
                [
                    json!({"id":"meeting","revision":1,"title":"会议","speakerNames":{}})
                        .to_string(),
                ],
            )
            .unwrap();
            conn.execute("INSERT INTO meeting_audio_chunks (meeting_id,chunk_id,sequence,duration_ms,pcm) VALUES ('meeting','audio',0,?1,?2)", rusqlite::params![pcm.len()/32,pcm]).unwrap();
            meetings::insert_segment(
                &conn,
                "meeting",
                &json!({"id":"old","startMs":0,"endMs":1000,"text":"原稿"}),
                None,
            )
            .unwrap();
        }
        (temp, Mutex::new(store), job)
    }
    #[test]
    fn dominant_speaker_sums_turns_across_breathing_pauses() {
        let turns = vec![
            Turn { start_ms: 0, end_ms: 6_000, speaker: 1 },
            Turn { start_ms: 6_400, end_ms: 13_000, speaker: 1 },
            Turn { start_ms: 13_400, end_ms: 23_000, speaker: 1 },
        ];
        assert_eq!(dominant_speaker(&turns, 0, 24_000), Some(1));
        let mixed = vec![
            Turn { start_ms: 0, end_ms: 11_000, speaker: 1 },
            Turn { start_ms: 11_000, end_ms: 20_000, speaker: 2 },
        ];
        assert_eq!(dominant_speaker(&mixed, 0, 20_000), None);
    }

    #[test]
    fn sensevoice_replacement_is_atomic() {
        let (_temp, store, job) = fixture(vec![0; 64000]);
        let store = store.lock().unwrap();
        let mut preview = Preview {
            speaker_names: HashMap::new(),
            segments: vec![TranscriptEntry {
                id: "new".into(),
                start_ms: 0,
                end_ms: 5000,
                speaker: None,
                speaker_candidate: None,
                text: "新稿".into(),
            }],
        };
        assert!(job.commit(&store, &preview).is_err());
        assert_eq!(
            meetings::read(&store.conn.lock().unwrap(), "meeting").unwrap()["segments"][0]["text"],
            "原稿"
        );
        preview.segments[0].end_ms = 1500;
        job.cancelled.store(true, Ordering::Release);
        assert_eq!(job.commit(&store, &preview).unwrap_err(), CANCELLED);
        job.cancelled.store(false, Ordering::Release);
        let saved = job.commit(&store, &preview).unwrap();
        assert_eq!(saved["segments"][0]["text"], "新稿");
        assert_eq!(saved["audioChunks"], 1);
        assert_eq!(job.commit(&store, &preview).unwrap_err(), CHANGED);
    }
    #[test]
    #[ignore = "需要公开四人录音与本机模型"]
    fn sensevoice_four_speakers() {
        let dir = PathBuf::from(std::env::var_os("PERCH_TEST_SENSE_DIR").unwrap());
        let wave =
            sherpa_onnx::Wave::read(dir.join("0-four-speakers-zh.wav").to_str().unwrap()).unwrap();
        assert_eq!(wave.sample_rate(), 16000);
        let pcm = wave
            .samples()
            .iter()
            .take(wave.samples().len() / 16 * 16)
            .flat_map(|x| ((x * 32767.) as i16).to_le_bytes())
            .collect();
        let (_temp, store, job) = fixture(pcm);
        let preview = transcribe(
            &job,
            &store,
            &dir,
            Some(speakers::ReplaySpeakers::load(&dir).unwrap()),
            |_| {},
        )
        .unwrap();
        let speakers = preview
            .segments
            .iter()
            .filter_map(|s| s.speaker.as_ref())
            .collect::<std::collections::HashSet<_>>();
        eprintln!(
            "{} segments, {} speakers",
            preview.segments.len(),
            speakers.len()
        );
        assert_eq!(speakers.len(), 4);
        assert!(preview
            .segments
            .windows(2)
            .all(|w| w[0].end_ms <= w[1].start_ms));
        job.commit(&store.lock().unwrap(), &preview).unwrap();
    }
}
