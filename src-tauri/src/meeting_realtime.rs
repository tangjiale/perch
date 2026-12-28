//! 本机流式识别只读取已写入 SQLite 的会议音频。推理在阻塞线程上运行。
use crate::{
    meeting_speech::{self, r2t2, MeetingSpeechModel},
    meetings::{
        self,
        speaker_profiles::{self, VoiceProfile},
    },
    storage::Store,
    AppState,
};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use serde_json::{json, Value};
use sherpa_onnx::{OnlineRecognizer, OnlineStream};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use tauri::{ipc::Channel, AppHandle, State};
use tokio::sync::{mpsc, oneshot, Notify};

pub(crate) mod mobile;
pub(crate) mod replay;
mod speakers;
pub(crate) use speakers::exclusive_regions;
use speakers::{speaker_key, Turn, Word, Worker};

const MODEL_ID: &str = "local";
const SAMPLE_RATE: i32 = 16_000;
const PCM_BYTES_PER_MS: usize = 32;
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const TRANSCRIPT_TOO_LARGE: &str = "实时转录文字超过大小限制，已收到的文字已保留";
const MIN_SPEAKER_TURN_MS: i64 = 550;
const SHORT_FRAGMENT_GAP_MS: i64 = 850;
const MAX_LINE_GAP_MS: i64 = 1_600;
const MAX_LINE_DURATION_MS: i64 = 30_000;
const COARSE_SEGMENT_MS: i64 = 8_000;
const AUDIO_LOOKBACK_MS: i64 = 300;
const ORPHAN_SESSION_IDLE: Duration = Duration::from_secs(45);

type Sessions = HashMap<(String, String), Arc<Session>>;
static SESSIONS: OnceLock<Mutex<Sessions>> = OnceLock::new();

fn sessions() -> &'static Mutex<Sessions> {
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn key(workspace: &str, id: &str) -> (String, String) {
    (workspace.into(), id.into())
}

struct Session {
    id: String,
    model: MeetingSpeechModel,
    generation: PathBuf,
    offset: i64,
    first_sequence: i64,
    tx: mpsc::Sender<Command>,
    events: Option<Events>,
    profiles: Arc<Mutex<Arc<[VoiceProfile]>>>,
    result: Arc<Mutex<Transcript>>,
    stopping: AtomicBool,
    cancelled: Arc<AtomicBool>,
    finished: Notify,
    last_activity: Mutex<Instant>,
}

impl Session {
    fn touch(&self) {
        if let Ok(mut ts) = self.last_activity.lock() {
            *ts = Instant::now();
        }
    }

    fn is_orphaned(&self) -> bool {
        let ended = self.result.lock().is_ok_and(|r| r.ended);
        if ended {
            return true;
        }
        self.last_activity
            .lock()
            .is_ok_and(|ts| ts.elapsed() > ORPHAN_SESSION_IDLE)
    }
}

pub(crate) fn shutdown_all() {
    let active: Vec<Arc<Session>> = {
        let Ok(mut all) = sessions().lock() else {
            return;
        };
        all.drain().map(|(_, s)| s).collect()
    };
    for session in active {
        session.cancelled.store(true, Ordering::Release);
        let _ = session.tx.try_send(Command::Stop);
    }
}

struct Segment {
    start_ms: i64,
    end_ms: i64,
    text: String,
    words: Vec<Word>,
}

#[derive(Default)]
struct Transcript {
    segments: Vec<Segment>,
    partial: Option<Segment>,
    turns: Vec<Turn>,
    coarse_timing: bool,
    speaker_settled_ms: Option<i64>,
    speaker_failed: bool,
    recognized_names: HashMap<String, String>,
    manual_speakers: Vec<ManualSpeaker>,
    processed: i64,
    error: Option<String>,
    ended: bool,
}

struct ManualSpeaker {
    key: String,
    name: String,
    start_ms: i64,
    end_ms: i64,
}

enum Command {
    Audio(i64, Vec<u8>, oneshot::Sender<Result<(), String>>),
    Stop,
}

pub(crate) fn ensure_all_idle() -> Result<(), String> {
    if sessions()
        .lock()
        .map_err(|_| "实时转录状态不可用")?
        .is_empty()
    {
        Ok(())
    } else {
        Err("会议正在实时录音，请先停止录音再恢复或迁移工作空间".into())
    }
}

pub(crate) fn ensure_idle(workspace: &str, id: &str) -> Result<(), String> {
    if sessions()
        .lock()
        .map_err(|_| "实时转录状态不可用")?
        .contains_key(&key(workspace, id))
    {
        return Err("会议正在实时转录，请先停止录音再修改或重新转录".into());
    }
    Ok(())
}

fn get(workspace: &str, id: &str, session_id: &str) -> Result<Arc<Session>, String> {
    let all = sessions().lock().map_err(|_| "实时转录状态不可用")?;
    let session = all.get(&key(workspace, id)).ok_or("实时转录会话已结束")?;
    if session.id != session_id {
        return Err("实时转录会话已变化".into());
    }
    Ok(session.clone())
}

pub(crate) fn refresh_speaker_profiles(
    workspace: &str,
    generation: &Path,
    profiles: Arc<[VoiceProfile]>,
) {
    if let Ok(all) = sessions().lock() {
        for ((owner, _), session) in all.iter() {
            if owner == workspace && session.generation == generation {
                if let Ok(mut current) = session.profiles.lock() {
                    *current = profiles.clone();
                }
            }
        }
    }
}

pub(crate) fn mark_live_speaker(
    store: &Store,
    meeting: &str,
    session_id: &str,
    (segment_id, single_segment): (&str, bool),
    (start_ms, end_ms): (i64, i64),
    name: &str,
    saved_names: &serde_json::Map<String, Value>,
) -> Result<(i64, i64), String> {
    let session = get(&store.workspace_id, meeting, session_id)?;
    if session.generation != store.generation {
        return Err("工作空间已恢复或切换，请重新打开会议".into());
    }
    let mut current = session.result.lock().map_err(|_| "实时转录状态不可用")?;
    if current.ended && session.stopping.load(Ordering::Acquire) {
        return Err("实时转录已收尾，请在已保存的转录中标记".into());
    }
    let entries = current.live_entries(session_id, session.offset);
    let entry = entries
        .iter()
        .find(|entry| {
            let shared = overlap(entry, start_ms, end_ms);
            let longest = (entry.end_ms - entry.start_ms).max(end_ms - start_ms);
            entry.id == segment_id
                && (entry.start_ms == start_ms || (shared > 0 && shared * 2 >= longest))
        })
        .ok_or("此转录片段的边界已变化，请重新选择")?;
    let start = entry.start_ms.max(start_ms);
    let end = entry.end_ms.min(end_ms).max(start);
    let speaker = if single_segment {
        entry
            .speaker
            .clone()
            .filter(|id| id.starts_with("single-speaker:"))
            .unwrap_or_else(speaker_profiles::single_key)
    } else {
        entry
            .speaker
            .clone()
            .filter(|id| !id.starts_with("single-speaker:"))
            .unwrap_or_else(speaker_profiles::manual_key)
    };
    session.touch();
    if let Some(mark) = current
        .manual_speakers
        .iter_mut()
        .find(|mark| mark.key == speaker)
    {
        mark.name = name.into();
    } else {
        let new_names = current
            .manual_speakers
            .iter()
            .filter(|mark| !saved_names.contains_key(&mark.key))
            .count();
        if !saved_names.contains_key(&speaker)
            && saved_names.len() + new_names >= meetings::MAX_SPEAKER_NAMES
        {
            return Err("本场会议已达到说话人标记上限".into());
        }
        current.manual_speakers.push(ManualSpeaker {
            key: speaker,
            name: name.into(),
            start_ms: start,
            end_ms: end,
        });
    }
    if let Some(events) = &session.events {
        events.preview(&current);
    }
    Ok((start, end))
}

// 启动失败、收尾出错或调用被取消时均释放会话。阻塞推理会在当前解码步结束后退出。
struct SessionCleanup {
    key: (String, String),
    session: Arc<Session>,
    armed: bool,
}
impl Drop for SessionCleanup {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        self.session.cancelled.store(true, Ordering::Release);
        let _ = self.session.tx.try_send(Command::Stop);
        if let Ok(mut all) = sessions().lock() {
            if all
                .get(&self.key)
                .is_some_and(|item| Arc::ptr_eq(item, &self.session))
            {
                all.remove(&self.key);
            }
        }
    }
}

#[derive(Clone)]
struct Events {
    channel: Channel<Value>,
    workspace: String,
    meeting: String,
    session: String,
    offset: i64,
}

impl Events {
    fn event(&self, kind: &str) -> Value {
        json!({"sessionId":self.session,"workspaceId":self.workspace,"meetingId":self.meeting,"type":kind})
    }

    fn send(&self, kind: &str, message: &str) {
        let mut event = self.event(kind);
        event["message"] = json!(message);
        let _ = self.channel.send(event);
    }

    fn preview(&self, current: &Transcript) {
        let mut event = self.event("delta");
        let entries = current.live_entries(&self.session, self.offset);
        event["text"] = json!(entries
            .iter()
            .map(|entry| entry.text.as_str())
            .collect::<Vec<_>>()
            .join("\n"));
        event["lines"] = json!(entries);
        event["speakerNames"] = json!(current.speaker_names());
        let _ = self.channel.send(event);
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TranscriptEntry {
    id: String,
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    speaker: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    speaker_candidate: Option<String>,
    start_ms: i64,
    end_ms: i64,
}

fn overlap(entry: &TranscriptEntry, start: i64, end: i64) -> i64 {
    (entry.end_ms.min(end) - entry.start_ms.max(start)).max(0)
}

struct Line<'a> {
    text: Cow<'a, str>,
    speaker: Option<u32>,
    start_ms: i64,
    end_ms: i64,
    last_word_ms: i64,
}

fn candidate(turns: &[Turn], start: i64, end: i64) -> Option<String> {
    let first = turns.partition_point(|t| t.end_ms <= start);
    meetings::speakers::attribution(
        start,
        end,
        turns[first..]
            .iter()
            .map(|t| (t.start_ms, t.end_ms, t.speaker)),
    )
    .map(|(id, _)| speaker_key(id))
}

impl Segment {
    // 有道和 Qwen 只提供增量文本。保留每批文字的到达边界，等异步声学结果
    // 稳定后就近断句，不按字数均分时间，也不把增量时间当作逐字时间戳。
    fn coarse_lines(&self, turns: &[Turn]) -> Vec<Line<'_>> {
        let first = turns.partition_point(|t| t.end_ms <= self.start_ms);
        let mut lines = Vec::new();
        let (mut start, mut byte) = (self.start_ms, 0);
        let mut previous: Option<&Turn> = None;
        let line = |start_ms: i64, end_ms: i64, text| {
            let mut speaker = None;
            let mut covered = 0;
            for t in turns[first..].iter().take_while(|t| t.start_ms < end_ms) {
                let overlap = t.end_ms.min(end_ms) - t.start_ms.max(start_ms);
                if overlap < 150 {
                    continue;
                }
                if speaker.is_some_and(|id| id != t.speaker) {
                    speaker = None;
                    break;
                }
                speaker = Some(t.speaker);
                covered += overlap;
            }
            Line {
                text: Cow::Borrowed(text),
                speaker: speaker.filter(|_| {
                    covered >= MIN_SPEAKER_TURN_MS && covered * 5 >= (end_ms - start_ms) * 4
                }),
                start_ms,
                end_ms,
                last_word_ms: end_ms,
            }
        };
        for turn in turns[first..]
            .iter()
            .take_while(|t| t.start_ms < self.end_ms)
        {
            let overlap = turn.end_ms.min(self.end_ms) - turn.start_ms.max(self.start_ms);
            if overlap < 150 {
                continue;
            }
            if let Some(last) = previous.filter(|last| last.speaker != turn.speaker) {
                let boundary = (last.end_ms + turn.start_ms) / 2;
                let cut = self
                    .words
                    .iter()
                    .filter(|w| {
                        w.byte > byte
                            && w.byte < self.text.len()
                            && (w.ms - boundary).abs() <= 1_200
                            && self.text[byte..w.byte].chars().any(char::is_alphanumeric)
                            && self.text[w.byte..].chars().any(char::is_alphanumeric)
                    })
                    .min_by_key(|w| {
                        let punctuated = self.text[..w.byte]
                            .trim_end()
                            .ends_with(['，', '。', '！', '？', ',', '?', '!']);
                        (w.ms - boundary).abs() + if punctuated { 0 } else { 400 }
                    });
                if let Some(cut) = cut.filter(|_| {
                    overlap >= MIN_SPEAKER_TURN_MS
                        && last.end_ms - last.start_ms.max(start) >= MIN_SPEAKER_TURN_MS
                }) {
                    lines.push(line(start, boundary, &self.text[byte..cut.byte]));
                    start = boundary;
                    byte = cut.byte;
                }
            }
            previous = Some(turn);
        }
        lines.push(line(start, self.end_ms, &self.text[byte..]));
        lines
    }

    fn split(&self, turns: &[Turn], coarse_timing: bool) -> Vec<Line<'_>> {
        if coarse_timing {
            return self.coarse_lines(turns);
        }
        let mut lines = Vec::new();
        let mut speaker = None;
        let mut byte = 0;
        let mut start_ms = self.words.first().map_or(self.start_ms, |word| word.ms);
        let mut last_word_ms = start_ms;
        for (index, word) in self.words.iter().enumerate() {
            let next = speakers::turn_at(turns, word.ms)
                .filter(|turn| turn.end_ms - turn.start_ms >= MIN_SPEAKER_TURN_MS)
                .map(|turn| turn.speaker);
            if index == 0 {
                speaker = next;
            } else if speaker != next && word.ms > start_ms {
                lines.push(Line {
                    text: Cow::Borrowed(&self.text[byte..word.byte]),
                    speaker,
                    start_ms,
                    end_ms: word.ms,
                    last_word_ms,
                });
                start_ms = word.ms;
                byte = word.byte;
                speaker = next;
            }
            last_word_ms = word.ms;
        }
        lines.push(Line {
            text: Cow::Borrowed(&self.text[byte..]),
            speaker,
            start_ms,
            end_ms: self.end_ms,
            last_word_ms: self.words.last().map_or(self.end_ms, |word| word.ms),
        });
        lines
    }
}

impl Transcript {
    fn lines(&self) -> Vec<Line<'_>> {
        let lines = self
            .segments
            .iter()
            .chain(self.partial.iter())
            .flat_map(|segment| segment.split(&self.turns, self.coarse_timing))
            .collect();
        combine_lines(lines)
    }

    fn live_entries(&self, session: &str, offset: i64) -> Vec<TranscriptEntry> {
        let mut lines = self.lines();
        if let Some(settled_ms) = self.speaker_settled_ms {
            // 还可能合并短词或修正说话人的部分只更新同一行，确认边界后再分段。
            let lookahead = MAX_LINE_GAP_MS.max(SHORT_FRAGMENT_GAP_MS + MIN_SPEAKER_TURN_MS);
            let cutoff = settled_ms - lookahead;
            let count = lines
                .iter()
                .take_while(|line| line.end_ms <= cutoff)
                .count();
            let mut draft = lines.drain(count..);
            let active = draft.next().map(|mut first| {
                if first.start_ms > cutoff {
                    first.speaker = None;
                }
                for line in draft.by_ref() {
                    first.append(line);
                }
                first
            });
            drop(draft);
            lines.extend(active);
        }
        self.render(lines, session, offset, self.speaker_settled_ms.unwrap_or(0))
    }

    fn entries(&self, session: &str, offset: i64) -> Vec<TranscriptEntry> {
        self.render(self.lines(), session, offset, i64::MAX)
    }

    fn speaker_names(&self) -> HashMap<String, String> {
        let mut names = self.recognized_names.clone();
        names.extend(
            self.manual_speakers
                .iter()
                .map(|mark| (mark.key.clone(), mark.name.clone())),
        );
        names
    }

    fn render(
        &self,
        lines: Vec<Line<'_>>,
        session: &str,
        offset: i64,
        settled_ms: i64,
    ) -> Vec<TranscriptEntry> {
        let mut entries: Vec<_> = lines
            .into_iter()
            .enumerate()
            .map(|(index, line)| TranscriptEntry {
                id: format!("realtime:{session}:{index}"),
                text: line.text.trim().to_owned(),
                speaker: line.speaker.map(speaker_key),
                speaker_candidate: if line.speaker.is_none() && line.end_ms <= settled_ms {
                    candidate(&self.turns, line.start_ms, line.end_ms)
                } else {
                    None
                },
                start_ms: offset + line.start_ms,
                end_ms: offset + line.end_ms,
            })
            .collect();
        // 实时尾段可能重切，按选中时的时间范围落到重叠最多的一段。
        for mark in &self.manual_speakers {
            let anchor = entries
                .iter()
                .enumerate()
                .filter_map(|(index, entry)| {
                    let duration = overlap(entry, mark.start_ms, mark.end_ms);
                    (duration > 0 || entry.start_ms == mark.start_ms).then_some((index, duration))
                })
                .max_by_key(|&(index, duration)| (duration, std::cmp::Reverse(index)));
            if let Some((index, _)) = anchor {
                entries[index].speaker_candidate = None;
                entries[index].speaker = Some(mark.key.clone());
            }
        }
        entries
    }
}

impl Line<'_> {
    fn append(&mut self, line: Line<'_>) {
        let text = self.text.to_mut();
        if text
            .ends_with(|ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '.' | ',' | '?' | '!'))
            && line.text.starts_with(|ch: char| ch.is_ascii_alphanumeric())
        {
            text.push(' ');
        }
        text.push_str(&line.text);
        self.end_ms = self.end_ms.max(line.end_ms);
        self.last_word_ms = self.last_word_ms.max(line.last_word_ms);
    }
}

fn combine_lines(mut lines: Vec<Line<'_>>) -> Vec<Line<'_>> {
    let speakers: Vec<_> = lines.iter().map(|line| line.speaker).collect();
    for index in 0..lines.len() {
        let line = &lines[index];
        if line.speaker.is_some()
            || line.last_word_ms - line.start_ms > SHORT_FRAGMENT_GAP_MS
            || line
                .text
                .chars()
                .filter(|ch| ch.is_alphanumeric())
                .take(3)
                .count()
                > 2
        {
            continue;
        }
        // 说话人边缘的一两个字可能没有落在模型区间内。邻近的两人不同则保留未标记。
        let before = index
            .checked_sub(1)
            .filter(|&before| line.start_ms - lines[before].last_word_ms <= SHORT_FRAGMENT_GAP_MS)
            .and_then(|before| speakers[before]);
        let after = lines
            .get(index + 1)
            .filter(|after| after.start_ms - line.last_word_ms <= SHORT_FRAGMENT_GAP_MS)
            .and_then(|_| speakers[index + 1]);
        if before.is_none() || after.is_none() || before == after {
            lines[index].speaker = before.or(after);
        }
    }
    let mut combined: Vec<Line<'_>> = Vec::new();
    for line in lines {
        let Some(previous) = combined.last_mut().filter(|previous| {
            previous.speaker == line.speaker
                && line.start_ms - previous.last_word_ms <= MAX_LINE_GAP_MS
                && line.end_ms - previous.start_ms
                    <= if line.speaker.is_none() {
                        COARSE_SEGMENT_MS
                    } else {
                        MAX_LINE_DURATION_MS
                    }
        }) else {
            combined.push(line);
            continue;
        };
        previous.append(line);
    }
    combined
}

fn last_speaker_id(meeting: &Value) -> u32 {
    meeting["segments"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|segment| {
            segment["speaker"]
                .as_str()
                .or_else(|| segment["speakerCandidate"].as_str())
        })
        .chain(
            meeting["speakerNames"]
                .as_object()
                .into_iter()
                .flat_map(|names| names.keys().map(String::as_str)),
        )
        .filter_map(|key| key.strip_prefix("local-speaker:")?.parse().ok())
        .max()
        .unwrap_or(0)
}

#[tauri::command]
pub async fn meeting_realtime_start(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    id: String,
    model_id: String,
    session_id: String,
    on_event: Channel<Value>,
) -> Result<(), String> {
    if model_id != MODEL_ID {
        return Err("请选择本机实时转录".into());
    }
    if session_id.is_empty() || session_id.len() > 120 || session_id.chars().any(char::is_control) {
        return Err("实时会话标识无效".into());
    }
    let (tx, rx) = mpsc::channel(2);
    let session_key = key(&workspace_id, &id);
    let (session, path, speaker_setup, profile_error) = {
        // 持有 Store 时登记，防止会议编辑、删除和工作空间迁移越过检查。
        let store = state.store.lock().map_err(|e| e.to_string())?;
        meetings::context(&store, &workspace_id, &store.generation)?;
        let (model, diarization) = meeting_speech::local_selection(&store)?;
        model.check_supported()?;
        let path = meeting_speech::model_path(&app, model)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let value = meetings::read(&conn, &id)?;
        if value["mobileUpload"]["finished"] == false {
            return Err("请先在手机完成录音同步".into());
        }
        let sequence = conn
            .query_row(
                "SELECT COALESCE(MAX(sequence)+1,0) FROM meeting_audio_chunks WHERE meeting_id=?1",
                [&id],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        let (profiles, profile_error): (Arc<[VoiceProfile]>, _) = if diarization {
            match speaker_profiles::recognition_profiles(&conn, &workspace_id) {
                Ok(profiles) => (profiles, None),
                Err(error) => (Arc::from([]), Some(error)),
            }
        } else {
            (Arc::from([]), None)
        };
        let events = Events {
            channel: on_event,
            workspace: workspace_id,
            meeting: id,
            session: session_id.clone(),
            offset: value["durationMs"].as_i64().ok_or("录音时长无效")?,
        };
        let session = Arc::new(Session {
            id: session_id,
            model,
            generation: store.generation.clone(),
            offset: events.offset,
            first_sequence: sequence,
            tx,
            events: Some(events),
            profiles: Arc::new(Mutex::new(profiles)),
            result: Arc::new(Mutex::new(Transcript {
                coarse_timing: model.audio_cpp_model().is_some()
                    || model == MeetingSpeechModel::SenseVoice,
                ..Transcript::default()
            })),
            stopping: AtomicBool::new(false),
            cancelled: Arc::default(),
            finished: Notify::new(),
            last_activity: Mutex::new(Instant::now()),
        });
        let mut all = sessions().lock().map_err(|_| "实时转录状态不可用")?;
        let orphan_keys: Vec<(String, String)> = all
            .iter()
            .filter(|(_, existing)| existing.is_orphaned())
            .map(|(k, _)| k.clone())
            .collect();
        for orphan_key in orphan_keys {
            if let Some(stale) = all.remove(&orphan_key) {
                stale.cancelled.store(true, Ordering::Release);
                let _ = stale.tx.try_send(Command::Stop);
                let _ = commit_result(&store, &orphan_key.0, &orphan_key.1, &stale);
            }
        }
        if !all.is_empty() {
            return Err("请先结束当前实时转录".into());
        }
        all.insert(session_key.clone(), session.clone());
        (
            session,
            path,
            diarization.then(|| {
                (
                    meeting_speech::speaker_model_path(&app),
                    last_speaker_id(&value),
                )
            }),
            profile_error,
        )
    };
    let mut cleanup = SessionCleanup {
        key: session_key,
        session: session.clone(),
        armed: true,
    };
    let (ready, startup) = oneshot::channel();
    tokio::task::spawn_blocking(move || {
        run(&path, session, rx, ready, speaker_setup, profile_error);
    });
    tokio::time::timeout(Duration::from_secs(45), startup)
        .await
        .map_err(|_| "本机语音模型加载超时，请重试")?
        .map_err(|_| "本机语音模型启动已中断")??;
    cleanup.armed = false;
    Ok(())
}

enum RecognitionEngine {
    Sherpa {
        stream: OnlineStream,
        recognizer: Arc<OnlineRecognizer>,
    },
    R2t2(r2t2::Stream),
    SenseVoice(Box<meeting_speech::sensevoice::SenseVoice>),
}

impl RecognitionEngine {
    fn start(model: MeetingSpeechModel, path: &Path) -> Result<Self, String> {
        if model == MeetingSpeechModel::SenseVoice {
            return meeting_speech::sensevoice::SenseVoice::new(path)
                .map(Box::new)
                .map(Self::SenseVoice);
        }
        if let Some(engine_model) = model.audio_cpp_model() {
            return r2t2::Stream::start(engine_model, path).map(Self::R2t2);
        }
        let recognizer = meeting_speech::acquire(model, path)?;
        Ok(Self::Sherpa {
            stream: recognizer.create_stream(),
            recognizer,
        })
    }
}

struct Decoder {
    engine: RecognitionEngine,
    elapsed_ms: i64,
    segment_start_ms: i64,
    last_audible_ms: Option<i64>,
    r2t2_has_partial: bool,
    text_bytes: usize,
    last_partial: String,
    speakers: Option<Worker>,
}

// 桌面 IPC 与手机预览共用解码器，手机只拉取增量，不注册第二个写入会议的会话。
#[derive(Clone, Copy)]
struct DecodeTarget<'a> {
    result: &'a Mutex<Transcript>,
    cancelled: &'a AtomicBool,
    events: Option<&'a Events>,
}

impl<'a> DecodeTarget<'a> {
    fn desktop(session: &'a Session, events: &'a Events) -> Self {
        Self {
            result: &session.result,
            cancelled: &session.cancelled,
            events: Some(events),
        }
    }

    fn preview(self, current: &Transcript) {
        if let Some(events) = self.events {
            events.preview(current);
        }
    }
}

impl Decoder {
    fn new(engine: RecognitionEngine) -> Self {
        Self {
            engine,
            elapsed_ms: 0,
            segment_start_ms: 0,
            last_audible_ms: None,
            r2t2_has_partial: false,
            text_bytes: 0,
            last_partial: String::new(),
            speakers: None,
        }
    }

    fn feed(&mut self, pcm: &[u8], target: DecodeTarget<'_>) -> Result<(), String> {
        if pcm.is_empty() || !pcm.len().is_multiple_of(PCM_BYTES_PER_MS) {
            return Err("实时音频采样格式无效".into());
        }
        for frame in pcm.chunks(100 * PCM_BYTES_PER_MS) {
            if target.cancelled.load(Ordering::Acquire) {
                return Err("实时转录已取消".into());
            }
            let samples: Vec<f32> = frame
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&sample| f32::from(i16::from_le_bytes(sample)) / 32768.0)
                .collect();
            let frame_start_ms = self.elapsed_ms;
            self.elapsed_ms += (frame.len() / PCM_BYTES_PER_MS) as i64;
            if has_audible_signal(&samples) {
                if matches!(self.engine, RecognitionEngine::R2t2(_))
                    && !self.r2t2_has_partial
                    && self.last_audible_ms.is_none_or(|ms| {
                        ms <= self.segment_start_ms || frame_start_ms - ms >= 1_200
                    })
                {
                    self.segment_start_ms = frame_start_ms;
                }
                self.last_audible_ms = Some(self.elapsed_ms);
            }
            if let Some(speakers) = &mut self.speakers {
                speakers.feed(&samples, self.elapsed_ms);
            }
            match &mut self.engine {
                RecognitionEngine::SenseVoice(stream) => {
                    let segments = stream.feed(&samples, false)?;
                    self.append_sensevoice(segments, target)?;
                }
                RecognitionEngine::Sherpa { stream, .. } => {
                    stream.accept_waveform(SAMPLE_RATE, &samples);
                    self.decode_sherpa(false, target)?;
                }
                RecognitionEngine::R2t2(stream) => {
                    let result = stream.feed_pcm(frame);
                    let delta = stream.take_delta();
                    self.append_r2t2(&delta, false, target)?;
                    result?;
                }
            }
        }
        Ok(())
    }

    fn finish(&mut self, target: DecodeTarget<'_>) -> Result<(), String> {
        let result = match &mut self.engine {
            RecognitionEngine::SenseVoice(stream) => stream
                .feed(&[], true)
                .and_then(|segments| self.append_sensevoice(segments, target)),
            RecognitionEngine::Sherpa { stream, .. } => {
                // 末尾补静音满足模型向前看的窗口，时间戳仍以实际录音长度为准。
                stream.accept_waveform(SAMPLE_RATE, &[0.0; 8_000]);
                stream.input_finished();
                self.decode_sherpa(true, target)
            }
            RecognitionEngine::R2t2(stream) => {
                let result = stream.finish();
                let delta = stream.take_delta();
                self.append_r2t2(&delta, true, target)?;
                result
            }
        };
        if let Some(speakers) = self.speakers.take() {
            speakers.finish(self.elapsed_ms);
        }
        result
    }

    fn append_sensevoice(
        &mut self,
        segments: Vec<(i64, i64, String)>,
        target: DecodeTarget<'_>,
    ) -> Result<(), String> {
        if segments.is_empty() {
            return Ok(());
        }
        let mut current = target.result.lock().map_err(|_| "实时转录状态不可用")?;
        for (start_ms, end_ms, text) in segments {
            self.text_bytes += text.len() + 1;
            if self.text_bytes > MAX_TEXT_BYTES {
                return Err(TRANSCRIPT_TOO_LARGE.into());
            }
            current.segments.push(Segment {
                start_ms,
                end_ms,
                text,
                words: Vec::new(),
            });
        }
        target.preview(&current);
        Ok(())
    }

    fn decode_sherpa(&mut self, finish: bool, target: DecodeTarget<'_>) -> Result<(), String> {
        let RecognitionEngine::Sherpa { stream, recognizer } = &self.engine else {
            return Err("本机实时转录引擎不匹配".into());
        };
        let mut decoded = false;
        while recognizer.is_ready(stream) {
            if target.cancelled.load(Ordering::Acquire) {
                return Err("实时转录已取消".into());
            }
            recognizer.decode(stream);
            decoded = true;
        }
        if !decoded && !finish {
            return Ok(());
        }
        let endpoint = finish || recognizer.is_endpoint(stream);
        let result = recognizer
            .get_result(stream)
            .ok_or("本机实时转录结果无法读取")?;
        let text = audible_transcript(&result.text, self.segment_start_ms, self.last_audible_ms);
        if self.text_bytes + text.len() > MAX_TEXT_BYTES {
            return Err(TRANSCRIPT_TOO_LARGE.into());
        }
        let changed = self.last_partial != text;
        if changed || endpoint {
            let mut current = target.result.lock().map_err(|_| "实时转录状态不可用")?;
            current.partial = (!text.is_empty()).then(|| Segment {
                start_ms: self.segment_start_ms,
                end_ms: self.elapsed_ms,
                text: text.into(),
                words: self.speakers.as_ref().map_or_else(Vec::new, |_| {
                    speakers::word_times(text, &result, self.elapsed_ms)
                }),
            });
            if endpoint {
                if let Some(segment) = current.partial.take() {
                    self.text_bytes += segment.text.len() + 1;
                    current.segments.push(segment);
                }
            }
            if changed {
                target.preview(&current);
            }
        }
        if endpoint {
            if !finish {
                recognizer.reset(stream);
            }
            self.segment_start_ms = self.elapsed_ms;
            self.last_partial.clear();
        } else if changed {
            self.last_partial = text.into();
        }
        Ok(())
    }

    fn append_r2t2(
        &mut self,
        delta: &str,
        finish: bool,
        target: DecodeTarget<'_>,
    ) -> Result<(), String> {
        if target.cancelled.load(Ordering::Acquire) {
            return Err("实时转录已取消".into());
        }
        let audible = audible_transcript(delta, self.segment_start_ms, self.last_audible_ms);
        let end_ms = self.last_audible_ms.unwrap_or(self.elapsed_ms);
        let endpoint = finish
            || self.elapsed_ms - end_ms >= 1_200
            || self.elapsed_ms - self.segment_start_ms >= COARSE_SEGMENT_MS
            || audible.ends_with(['。', '！', '？', '!', '?']);
        if audible.is_empty() && !endpoint {
            return Ok(());
        }
        let mut current = target.result.lock().map_err(|_| "实时转录状态不可用")?;
        if !audible.is_empty() {
            let segment = current.partial.get_or_insert_with(|| Segment {
                start_ms: self.segment_start_ms,
                end_ms: self.segment_start_ms,
                text: String::new(),
                words: Vec::new(),
            });
            if self.text_bytes + segment.text.len() + delta.len() > MAX_TEXT_BYTES {
                return Err(TRANSCRIPT_TOO_LARGE.into());
            }
            let delta = if segment.text.is_empty() {
                delta.trim_start()
            } else {
                delta
            };
            let normalized: Cow<'_, str> = if delta.contains('\n') {
                let mut buf = String::with_capacity(delta.len());
                let mut prev = segment.text.chars().last();
                for ch in delta.chars() {
                    if ch == '\n' {
                        if prev.is_some_and(|c| c.is_ascii_alphanumeric()) {
                            buf.push(' ');
                            prev = Some(' ');
                        }
                    } else {
                        buf.push(ch);
                        prev = Some(ch);
                    }
                }
                Cow::Owned(buf)
            } else {
                Cow::Borrowed(delta)
            };
            let delta = normalized.as_ref();
            let continues_word = segment.text.ends_with(|c: char| c.is_ascii_alphanumeric())
                && delta.starts_with(|c: char| c.is_ascii_alphanumeric());
            if !segment.text.is_empty()
                && segment.end_ms < end_ms
                && !delta.trim().is_empty()
                && !continues_word
            {
                segment.words.push(Word {
                    byte: segment.text.len(),
                    ms: segment.end_ms,
                });
            }
            segment.text.push_str(delta);
            segment.end_ms = end_ms.max(segment.start_ms + 1).min(self.elapsed_ms);
            self.r2t2_has_partial = true;
        }
        if let Some(mut segment) = endpoint.then(|| current.partial.take()).flatten() {
            segment.text.truncate(segment.text.trim_end().len());
            self.text_bytes += segment.text.len() + 1;
            self.segment_start_ms = segment.end_ms;
            self.r2t2_has_partial = false;
            current.segments.push(segment);
        }
        if !audible.is_empty() {
            target.preview(&current);
        }
        Ok(())
    }
}

fn has_audible_signal(samples: &[f32]) -> bool {
    // 阈值仅排除近乎静音的底噪。突出的短音节保留给识别器判断。
    const MIN_PEAK: f32 = 0.004;
    const MIN_MEAN_SQUARE: f32 = 0.000_001;
    !samples.is_empty()
        && (samples.iter().any(|sample| sample.abs() >= MIN_PEAK)
            || samples.iter().map(|sample| sample * sample).sum::<f32>()
                >= MIN_MEAN_SQUARE * samples.len() as f32)
}

fn audible_transcript(text: &str, start_ms: i64, last_audible_ms: Option<i64>) -> &str {
    // 解码器可能在音频已送入后才报告端点，给边界附近的真实语音留一点余量。
    if last_audible_ms.is_some_and(|end| end >= start_ms.saturating_sub(AUDIO_LOOKBACK_MS)) {
        text.trim()
    } else {
        ""
    }
}

fn run(
    path: &Path,
    session: Arc<Session>,
    mut rx: mpsc::Receiver<Command>,
    ready: oneshot::Sender<Result<(), String>>,
    speaker_setup: Option<(Result<PathBuf, String>, u32)>,
    profile_error: Option<String>,
) {
    let _model_guard = match meeting_speech::model_read_lock(path) {
        Ok(guard) => guard,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let engine = match RecognitionEngine::start(session.model, path) {
        Ok(engine) => engine,
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let mut decoder = Decoder::new(engine);
    if session.cancelled.load(Ordering::Acquire) || ready.send(Ok(())).is_err() {
        return;
    }
    let Some(events) = session.events.as_ref() else {
        return;
    };
    if let Some(error) = profile_error {
        events.send("speakerError", &format!("无法读取已保存的声纹，{error}"));
    }
    if let Some((path, last_id)) = speaker_setup {
        match path {
            Ok(path) => {
                if let Ok(mut current) = session.result.lock() {
                    current.speaker_settled_ms = Some(0);
                }
                decoder.speakers = Some(Worker::start(
                    path,
                    speakers::SpeakerTarget {
                        profiles: session.profiles.clone(),
                        result: session.result.clone(),
                        cancelled: session.cancelled.clone(),
                        events: Some(events.clone()),
                    },
                    last_id,
                ))
            }
            Err(error) => events.send("speakerError", &error),
        }
    }
    let result = (|| {
        let mut expected = session.first_sequence;
        while let Some(command) = rx.blocking_recv() {
            if session.cancelled.load(Ordering::Acquire) {
                break;
            }
            match command {
                Command::Audio(sequence, pcm, ack) => {
                    if sequence != expected {
                        let _ = ack.send(Err("实时音频片段顺序无效，请停止录音后重新转录".into()));
                        continue;
                    }
                    let result = decoder.feed(&pcm, DecodeTarget::desktop(&session, events));
                    if result.is_ok() {
                        expected += 1;
                        session
                            .result
                            .lock()
                            .map_err(|_| "实时转录状态不可用")?
                            .processed += 1;
                    }
                    let _ = ack.send(result.clone());
                    result?;
                }
                Command::Stop => return decoder.finish(DecodeTarget::desktop(&session, events)),
            }
        }
        Ok(())
    })();
    if let Ok(mut current) = session.result.lock() {
        current.ended = true;
        current.error = result.err();
    }
    session.finished.notify_one();
    if let Ok(current) = session.result.lock() {
        if let Some(error) = &current.error {
            events.send("error", error);
        }
    }
}

#[tauri::command]
pub async fn meeting_realtime_push(
    state: State<'_, AppState>,
    workspace_id: String,
    id: String,
    session_id: String,
    chunk_id: String,
) -> Result<(), String> {
    let session = get(&workspace_id, &id, &session_id)?;
    if session.stopping.load(Ordering::Acquire) {
        return Err("实时转录正在收尾".into());
    }
    session.touch();
    let (sequence, pcm) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        meetings::context(&store, &workspace_id, &session.generation)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let (sequence, pcm): (i64, Vec<u8>) = conn
            .query_row(
                "SELECT sequence,pcm FROM meeting_audio_chunks WHERE meeting_id=?1 AND chunk_id=?2",
                params![id, chunk_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?
            .ok_or("请先保存录音片段")?;
        let current = session.result.lock().map_err(|_| "实时转录状态不可用")?;
        if current.ended {
            return Err(current.error.clone().unwrap_or("实时转录会话已结束".into()));
        }
        if sequence != session.first_sequence + current.processed {
            return Err("实时音频片段顺序无效，请停止录音后重新转录".into());
        }
        if pcm.len() > 640_000 {
            return Err("实时音频片段过大".into());
        }
        (sequence, pcm)
    };
    let (ack, wait) = oneshot::channel();
    session
        .tx
        .try_send(Command::Audio(sequence, pcm, ack))
        .map_err(|_| "实时转录处理积压，已保存音频可重新转录")?;
    tokio::time::timeout(Duration::from_secs(20), wait)
        .await
        .map_err(|_| "本机实时转录响应超时")?
        .map_err(|_| "本机实时转录已中断")?
}

#[tauri::command]
pub async fn meeting_realtime_stop(
    state: State<'_, AppState>,
    workspace_id: String,
    id: String,
    session_id: String,
) -> Result<Value, String> {
    let session = get(&workspace_id, &id, &session_id)?;
    if session.stopping.swap(true, Ordering::AcqRel) {
        return Err("实时转录正在收尾".into());
    }
    let _cleanup = SessionCleanup {
        key: key(&workspace_id, &id),
        session: session.clone(),
        armed: true,
    };
    let ended = session
        .result
        .lock()
        .map_err(|_| "实时转录状态不可用")?
        .ended;
    let timeout = if session.model.audio_cpp_model().is_some() {
        r2t2::DRAIN_TIMEOUT + Duration::from_secs(10)
    } else {
        Duration::from_secs(20)
    };
    let timed_out = !ended
        && tokio::time::timeout(timeout, async {
            let _ = session.tx.send(Command::Stop).await;
            session.finished.notified().await;
        })
        .await
        .is_err();
    if timed_out {
        session.cancelled.store(true, Ordering::Release);
    }
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let saved = commit_result(&store, &workspace_id, &id, &session)?;
    let current = session.result.lock().map_err(|_| "实时转录状态不可用")?;
    if timed_out {
        return Err("本机转录收尾超时，录音和已收到文字已保留".into());
    }
    if let Some(error) = &current.error {
        return Err(error.clone());
    }
    Ok(saved)
}

fn commit_result(
    store: &Store,
    workspace_id: &str,
    id: &str,
    session: &Session,
) -> Result<Value, String> {
    meetings::context(store, workspace_id, &session.generation)?;
    let mut conn = store.conn.lock().map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut value = meetings::read(&tx, id)?;
    let revision = value["revision"].as_i64().ok_or("会议版本无效")?;
    let duration_ms = value["durationMs"].as_i64().unwrap_or(0);
    let current = session.result.lock().map_err(|_| "实时转录状态不可用")?;
    let mut entries = current.entries(&session.id, session.offset);
    if duration_ms > 0 {
        for entry in &mut entries {
            entry.end_ms = entry.end_ms.min(duration_ms);
            entry.start_ms = entry.start_ms.min(entry.end_ms);
        }
    }
    for entry in &entries {
        meetings::insert_segment(&tx, id, &json!(entry), Some(&entry.id))?;
    }
    let names = value["speakerNames"]
        .as_object_mut()
        .ok_or("会议说话人格式无效")?;
    let used: HashSet<_> = entries
        .iter()
        .filter_map(|entry| entry.speaker.as_deref())
        .collect();
    for mark in &current.manual_speakers {
        if used.contains(mark.key.as_str()) {
            names.insert(mark.key.clone(), json!(mark.name));
        }
    }
    for (speaker, name) in &current.recognized_names {
        if names.len() >= meetings::MAX_SPEAKER_NAMES {
            break;
        }
        if used.contains(speaker.as_str()) {
            names.entry(speaker.clone()).or_insert_with(|| json!(name));
        }
    }
    drop(current);
    if !entries.is_empty() {
        value["transcriptionModelId"] = if session.model == MeetingSpeechModel::Transcription {
            json!(MODEL_ID)
        } else {
            json!(session.model)
        };
        meetings::stale_analysis(&mut value);
        meetings::write_metadata(&tx, &mut value, revision)?;
    }
    let saved = meetings::read(&tx, id)?;
    tx.commit().map_err(|e| e.to_string())?;
    Ok(saved)
}

#[cfg(test)]
mod window_tests;
