//! 手机预览只读已落库的连续分片。最终稿仍由上传结束后的全量转写生成，
//! 这样断网、预览失败或客户端退出都不会截断原始录音或覆盖手工编辑。
use super::*;
use std::sync::mpsc::{sync_channel, Receiver, SyncSender, TrySendError};
use std::time::Instant;
use tauri::Manager;
use tokio::sync::Semaphore;

const IDLE: Duration = Duration::from_secs(30);
const PAGE: usize = 64;
const UNAVAILABLE: &str = "手机实时转录暂不可用";
static SLOTS: Semaphore = Semaphore::const_new(2);

#[derive(Default)]
struct Output {
    result: Arc<Mutex<Transcript>>,
    cancelled: Arc<AtomicBool>,
    ready: AtomicBool,
}

pub(crate) struct Preview {
    pub(crate) meeting: String,
    model: MeetingSpeechModel,
    diarize: bool,
    stream: String,
    base_ms: i64,
    started: Instant,
    output: Arc<Output>,
    wake: SyncSender<()>,
}

impl Drop for Preview {
    fn drop(&mut self) {
        self.output.cancelled.store(true, Ordering::Release);
    }
}

impl Preview {
    fn response(&self, request: &Value) -> Result<Value, String> {
        let current = self.output.result.lock().map_err(|_| UNAVAILABLE)?;
        if current.error.is_some() {
            return Ok(json!({"id":self.meeting,"status":"unavailable"}));
        }
        let from = request["after"]
            .as_u64()
            .filter(|n| request["stream"] == self.stream && *n <= current.segments.len() as u64)
            .unwrap_or_default() as usize;
        let end = (from + PAGE).min(current.segments.len());
        let more = end < current.segments.len();
        let mut next = from;
        let mut stable_lines = 0;
        let mut lines = Vec::new();
        let mut partial = None;
        let settled = current.speaker_settled_ms.unwrap_or(i64::MAX);
        let speaker_status = if !self.diarize {
            "disabled"
        } else if current.speaker_failed {
            "unavailable"
        } else {
            "identifying"
        };
        // 文字和说话人分别到达。游标按原始音频段推进，只有声学边界也稳定的
        // 行才固定。尾段可随新结果从一行重切为多行，手机原位替换。
        for (index, segment) in current.segments[from..end]
            .iter()
            .chain(current.partial.iter().filter(|_| !more))
            .enumerate()
        {
            let draft = from + index == current.segments.len();
            let stable = !draft && segment.end_ms <= settled;
            let split = combine_lines(segment.split(&current.turns, current.coarse_timing));
            let mut entries = current
                .render(split, &self.stream, self.base_ms, settled)
                .into_iter()
                .filter(|e| !e.text.is_empty())
                .peekable();
            while let Some(entry) = entries.next() {
                let state = if entry.speaker.is_some() {
                    "identified"
                } else if entry.speaker_candidate.is_some() {
                    "candidate"
                } else if speaker_status == "identifying" && entry.end_ms - self.base_ms <= settled
                {
                    "unknown"
                } else {
                    speaker_status
                };
                let mut line = json!({"startMs":entry.start_ms, "text":entry.text, "speakerStatus":state,
                    "speaker":entry.speaker,"speakerCandidate":entry.speaker_candidate});
                if draft && entries.peek().is_none() {
                    partial = Some(line);
                } else {
                    if draft {
                        line["partial"] = json!(true);
                    }
                    lines.push(line);
                }
            }
            if stable && next == from + index {
                next += 1;
                stable_lines = lines.len();
            }
        }
        let status = if self.output.ready.load(Ordering::Acquire) {
            "listening"
        } else {
            "loading"
        };
        Ok(
            json!({"id":self.meeting, "stream":self.stream, "status":status,
            "baseMs":self.base_ms,"from":from,"next":next,"stableLines":stable_lines,
            "speakerStatus":speaker_status,"speakerNames":current.recognized_names,"lines":lines,"partial":partial,"more":more}),
        )
    }
}

// 只在首次请求和断线重建时取最近的短窗口，避免长会恢复时等待数小时的历史重放。
fn open_upload(store: &Store, id: &str) -> Result<(i64, i64), String> {
    let conn = store.conn.lock().map_err(|_| UNAVAILABLE)?;
    conn.query_row(
        "SELECT json_extract(data,'$.mobileUpload.nextSeq'), json_extract(data,'$.mobileUpload.durationMs')
         FROM meetings WHERE id=?1 AND json_extract(data,'$.mobileUpload.finished')=0",
        [id], |row| Ok((row.get(0)?,row.get(1)?))
    ).map_err(|_| UNAVAILABLE.into())
}

pub(crate) fn poll<R: tauri::Runtime>(
    app: &AppHandle<R>,
    store: &Store,
    slot: &mut Option<Preview>,
    body: &Value,
) -> Result<Value, String> {
    let id = meetings::upload::key(body)?;
    let (count, duration) = open_upload(store, id)?;
    let Some((model, diarize)) = meeting_speech::upload_model(store)? else {
        *slot = None;
        return Ok(json!({"id":id,"status":"notConfigured"}));
    };
    let diarize = diarize && body["speakers"] == true;
    if let Some(live) = slot
        .as_ref()
        .filter(|s| s.meeting == id && s.model == model && s.diarize == diarize)
    {
        match live.wake.try_send(()) {
            Ok(()) | Err(TrySendError::Full(_)) => return live.response(body),
            Err(TrySendError::Disconnected(_)) if live.started.elapsed() < IDLE => {
                return Ok(json!({"id":id,"status":"unavailable"}));
            }
            _ => {}
        }
    }
    *slot = None;
    let permit = SLOTS.try_acquire().map_err(|_| UNAVAILABLE)?;
    let start = (count - 8).max(0);
    let base_ms = if start == 0 {
        0
    } else {
        let tail: i64 = store.conn.lock().map_err(|_| UNAVAILABLE)?.query_row(
            "SELECT SUM(duration_ms) FROM meeting_audio_chunks WHERE meeting_id=?1 AND sequence>=?2",
            params![id,start], |r| r.get(0)).map_err(|_| UNAVAILABLE)?;
        duration - tail
    };
    let output = Arc::new(Output::default());
    let (wake, rx) = sync_channel(1);
    wake.try_send(()).map_err(|_| UNAVAILABLE)?;
    let live = Preview {
        meeting: id.to_owned(),
        model,
        diarize,
        started: Instant::now(),
        stream: uuid::Uuid::now_v7().to_string(),
        base_ms,
        output: output.clone(),
        wake,
    };
    let response = live.response(body)?;
    *slot = Some(live);
    let (app, generation, meeting) = (app.clone(), store.generation.clone(), id.to_owned());
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let work = || -> Result<(), String> {
            model.check_supported()?;
            let path = meeting_speech::model_path(&app, model)?;
            let _guard = meeting_speech::model_read_lock(&path)?;
            let mut decoder = Decoder::new(RecognitionEngine::start(model, &path)?);
            let state = app.state::<AppState>();
            if diarize {
                let mut current = output.result.lock().map_err(|_| UNAVAILABLE)?;
                current.coarse_timing =
                    model.audio_cpp_model().is_some() || model == MeetingSpeechModel::SenseVoice;
                current.speaker_settled_ms = Some(0);
                drop(current);
                if let Ok(path) = meeting_speech::speaker_model_path(&app) {
                    let profiles = {
                        let store = state.store.lock().map_err(|_| UNAVAILABLE)?;
                        if store.generation != generation {
                            return Err(UNAVAILABLE.into());
                        }
                        let conn = store.conn.lock().map_err(|_| UNAVAILABLE)?;
                        speaker_profiles::recognition_profiles(&conn, &store.workspace_id)
                            .unwrap_or_default()
                    };
                    decoder.speakers = Some(Worker::start(
                        path,
                        speakers::SpeakerTarget {
                            profiles: Arc::new(Mutex::new(profiles)),
                            result: output.result.clone(),
                            cancelled: output.cancelled.clone(),
                            events: None,
                        },
                        0,
                    ));
                } else {
                    let mut current = output.result.lock().map_err(|_| UNAVAILABLE)?;
                    current.speaker_failed = true;
                    current.speaker_settled_ms = None;
                }
            }
            consume(&output, rx, start, &mut decoder, |seq| {
                let store = state.store.lock().map_err(|_| UNAVAILABLE)?;
                if store.generation != generation {
                    return Err(UNAVAILABLE.into());
                }
                let conn = store.conn.lock().map_err(|_| UNAVAILABLE)?;
                conn.query_row(
                    "SELECT pcm FROM meeting_audio_chunks WHERE meeting_id=?1 AND sequence=?2 AND chunk_id=?3",
                    params![meeting,seq,format!("mobile:{seq}")], |row| row.get(0))
                    .optional().map_err(|_| UNAVAILABLE.into())
            })
        };
        if work().is_err() {
            if let Ok(mut current) = output.result.lock() {
                current.error = Some(UNAVAILABLE.into());
            }
        }
    });
    Ok(response)
}

fn consume(
    output: &Output,
    rx: Receiver<()>,
    mut seq: i64,
    decoder: &mut Decoder,
    mut read: impl FnMut(i64) -> Result<Option<Vec<u8>>, String>,
) -> Result<(), String> {
    let target = DecodeTarget {
        result: &output.result,
        cancelled: &output.cancelled,
        events: None,
    };
    output.ready.store(true, Ordering::Release);
    // 信号只负责唤醒，不在通道内堆积 PCM。读库后先释放锁，再运行模型。
    while rx.recv_timeout(IDLE).is_ok() {
        while !output.cancelled.load(Ordering::Acquire) {
            let Some(pcm) = read(seq)? else { break };
            decoder.feed(&pcm, target)?;
            seq += 1;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_speaker_update_replaces_unsettled_lines_and_splits_turns() {
        let (wake, _rx) = sync_channel(1);
        let output = Arc::new(Output::default());
        let preview = Preview {
            meeting: "fixture".into(),
            model: MeetingSpeechModel::Transcription,
            diarize: true,
            stream: "current".into(),
            base_ms: 5000,
            started: Instant::now(),
            output: output.clone(),
            wake,
        };
        let request = json!({"stream":"current","after":0});
        {
            let mut current = output.result.lock().unwrap();
            current.speaker_settled_ms = Some(0);
            current.segments.push(Segment {
                start_ms: 0,
                end_ms: 4000,
                text: "我来整理。好的，辛苦了。".into(),
                words: vec![Word { byte: 0, ms: 100 }, Word { byte: 15, ms: 2100 }],
            });
        }
        let response = preview.response(&request).unwrap();
        assert_eq!(response["next"], 0);
        assert_eq!(response["stableLines"], 0);
        assert_eq!(response["lines"][0]["speakerStatus"], "identifying");
        {
            let mut current = output.result.lock().unwrap();
            current.speaker_settled_ms = Some(4100);
            current.turns = vec![
                Turn {
                    speaker: 1,
                    start_ms: 0,
                    end_ms: 1900,
                },
                Turn {
                    speaker: 2,
                    start_ms: 2000,
                    end_ms: 4000,
                },
            ];
            current
                .recognized_names
                .insert(speaker_key(2), "小林".into());
        }
        let updated = preview.response(&request).unwrap();
        assert_eq!(updated["next"], 1);
        assert_eq!(updated["stableLines"], 2);
        assert_eq!(updated["lines"][0]["speaker"], "local-speaker:1");
        assert_eq!(updated["lines"][0]["text"], "我来整理。");
        assert_eq!(updated["lines"][1]["speaker"], "local-speaker:2");
        assert_eq!(updated["lines"][1]["startMs"], 7100);
        assert_eq!(updated["speakerNames"]["local-speaker:2"], "小林");
        let delta = preview
            .response(&json!({"stream":"current","after":1}))
            .unwrap();
        assert_eq!(delta["lines"], json!([]));
    }

    #[test]
    fn preview_only_sends_new_finals_and_latest_partial_for_the_same_stream() {
        let (wake, _rx) = sync_channel(1);
        let output = Arc::new(Output::default());
        let preview = Preview {
            meeting: "fixture".into(),
            model: MeetingSpeechModel::Transcription,
            diarize: false,
            stream: "current".into(),
            base_ms: 12_000,
            started: Instant::now(),
            output: output.clone(),
            wake,
        };
        let line = |i: i64| Segment {
            start_ms: i * 1000,
            end_ms: i * 1000 + 999,
            text: format!("第{i}句"),
            words: vec![],
        };
        let empty = preview.response(&json!({})).unwrap();
        assert_eq!(empty["status"], "loading");
        output.ready.store(true, Ordering::Release);
        {
            let mut result = output.result.lock().unwrap();
            result.segments = (0..65).map(line).collect();
            result.partial = Some(line(65));
        }
        let first = preview
            .response(&json!({"stream":"old","after":12}))
            .unwrap();
        assert_eq!(first["from"], 0);
        assert_eq!(first["lines"][0]["speakerStatus"], "disabled");
        assert_eq!(first["lines"][0]["startMs"], 12000);
        assert_eq!(first["lines"].as_array().unwrap().len(), 64);
        assert_eq!(first["more"], true);
        assert!(first["partial"].is_null());
        let second = preview
            .response(&json!({"stream":"current","after":64}))
            .unwrap();
        assert_eq!(second["lines"].as_array().unwrap().len(), 1);
        assert_eq!(second["partial"]["startMs"], 77000);
        assert_eq!(second["status"], "listening");
        drop(preview);
        assert!(output.cancelled.load(Ordering::Acquire));
    }
}
