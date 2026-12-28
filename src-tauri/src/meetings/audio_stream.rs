//! 会议录音只读流式协议（perch-audio://）与原生流式 WAV 导出。
//! 按需从 SQLite 分片按字节 Range 切片读取，避免长会议整段 Base64 驻留内存。
use super::{read, speakers, workspace};
use crate::{data::text, AppState};
use rusqlite::Connection;
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::{
    http::{header, Method, Request, Response, StatusCode},
    Manager, UriSchemeContext, UriSchemeResponder,
};
use tauri_plugin_dialog::DialogExt;

const WAV_HEADER_LEN: u64 = 44;
const PCM_BYTES_PER_MS: u64 = 32;
const MAX_WAV_PCM_BYTES: u64 = (u32::MAX - 36) as u64;
const MAX_STREAM_CHUNK: u64 = 2 * 1024 * 1024;
const EXPORT_WINDOW_MS: i64 = 60_000;
const GRANT_TTL: Duration = Duration::from_secs(6 * 60 * 60);
const MAX_GRANTS: usize = 64;

#[derive(Clone)]
struct StreamGrant {
    workspace_id: String,
    generation: PathBuf,
    meeting_id: String,
    start_ms: i64,
    end_ms: i64,
    pcm_bytes: u64,
    created_at: Instant,
}

static STREAM_GRANTS: OnceLock<Mutex<HashMap<String, StreamGrant>>> = OnceLock::new();

fn grants() -> &'static Mutex<HashMap<String, StreamGrant>> {
    STREAM_GRANTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn register_grant(grant: StreamGrant) -> Result<String, String> {
    let token = uuid::Uuid::now_v7().to_string();
    let mut map = grants().lock().map_err(|_| "音频流注册表不可用")?;
    map.retain(|_, existing| existing.created_at.elapsed() < GRANT_TTL);
    while map.len() >= MAX_GRANTS {
        let oldest = map
            .iter()
            .min_by_key(|(_, g)| g.created_at)
            .map(|(k, _)| k.clone());
        match oldest {
            Some(key) => {
                map.remove(&key);
            }
            None => break,
        }
    }
    map.insert(token.clone(), grant);
    Ok(token)
}

fn wav_header(pcm_bytes: u64) -> Result<[u8; 44], String> {
    if pcm_bytes > MAX_WAV_PCM_BYTES {
        return Err("录音长度超出标准 WAV 格式上限".into());
    }
    let pcm_len = pcm_bytes as u32;
    let mut out = [0u8; 44];
    out[0..4].copy_from_slice(b"RIFF");
    out[4..8].copy_from_slice(&(pcm_len + 36).to_le_bytes());
    out[8..16].copy_from_slice(b"WAVEfmt ");
    out[16..20].copy_from_slice(&16u32.to_le_bytes());
    out[20..22].copy_from_slice(&1u16.to_le_bytes());
    out[22..24].copy_from_slice(&1u16.to_le_bytes());
    out[24..28].copy_from_slice(&16_000u32.to_le_bytes());
    out[28..32].copy_from_slice(&32_000u32.to_le_bytes());
    out[32..34].copy_from_slice(&2u16.to_le_bytes());
    out[34..36].copy_from_slice(&16u16.to_le_bytes());
    out[36..40].copy_from_slice(b"data");
    out[40..44].copy_from_slice(&pcm_len.to_le_bytes());
    Ok(out)
}

fn parse_range(header_value: &str, total: u64) -> Result<(u64, u64), ()> {
    if total == 0 {
        return Err(());
    }
    let spec = header_value.trim().strip_prefix("bytes=").ok_or(())?;
    if spec.contains(',') {
        return Err(());
    }
    let (start_str, end_str) = spec.split_once('-').ok_or(())?;
    if start_str.is_empty() {
        let suffix: u64 = end_str.trim().parse().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        let start = total.saturating_sub(suffix);
        return Ok((start, total - 1));
    }
    let start: u64 = start_str.trim().parse().map_err(|_| ())?;
    if start >= total {
        return Err(());
    }
    let end = if end_str.trim().is_empty() {
        total - 1
    } else {
        let parsed: u64 = end_str.trim().parse().map_err(|_| ())?;
        if parsed < start {
            return Err(());
        }
        parsed.min(total - 1)
    };
    Ok((start, end))
}

fn read_wav_range(
    conn: &Connection,
    grant: &StreamGrant,
    byte_start: u64,
    byte_end: u64,
) -> Result<Vec<u8>, String> {
    let total = WAV_HEADER_LEN + grant.pcm_bytes;
    if byte_start > byte_end || byte_end >= total {
        return Err("音频字节范围无效".into());
    }
    let slice_len = (byte_end - byte_start + 1) as usize;
    let mut out = Vec::with_capacity(slice_len);
    if byte_start < WAV_HEADER_LEN {
        let header = wav_header(grant.pcm_bytes)?;
        let header_end = (byte_end + 1).min(WAV_HEADER_LEN) as usize;
        out.extend_from_slice(&header[byte_start as usize..header_end]);
    }
    if byte_end >= WAV_HEADER_LEN {
        let pcm_start = byte_start.saturating_sub(WAV_HEADER_LEN);
        let pcm_end = byte_end - WAV_HEADER_LEN + 1;
        let ms_start = grant.start_ms + (pcm_start / PCM_BYTES_PER_MS) as i64;
        let ms_end = (grant.start_ms + pcm_end.div_ceil(PCM_BYTES_PER_MS) as i64).min(grant.end_ms);
        let pcm = speakers::read_interval(conn, &grant.meeting_id, ms_start..ms_end)?;
        let lead = (pcm_start % PCM_BYTES_PER_MS) as usize;
        let want = (pcm_end - pcm_start) as usize;
        if lead + want > pcm.len() {
            return Err("录音分片长度不足".into());
        }
        out.extend_from_slice(&pcm[lead..lead + want]);
    }
    Ok(out)
}

fn empty_response(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .body(Vec::new())
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

fn build_response<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
    request: &Request<Vec<u8>>,
) -> Response<Vec<u8>> {
    let method = request.method();
    if method != Method::GET && method != Method::HEAD {
        return empty_response(StatusCode::METHOD_NOT_ALLOWED);
    }
    let raw_path = request.uri().path().trim_start_matches('/');
    let token = raw_path.strip_suffix(".wav").unwrap_or(raw_path);
    if token.is_empty() || token.contains('/') {
        return empty_response(StatusCode::NOT_FOUND);
    }
    let grant = {
        let Ok(map) = grants().lock() else {
            return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
        };
        match map.get(token) {
            Some(g) if g.created_at.elapsed() < GRANT_TTL => g.clone(),
            _ => return empty_response(StatusCode::NOT_FOUND),
        }
    };
    let state = app.state::<AppState>();
    let Ok(store) = state.store.lock() else {
        return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
    };
    if store.workspace_id != grant.workspace_id || store.generation != grant.generation {
        return empty_response(StatusCode::FORBIDDEN);
    }
    let total = WAV_HEADER_LEN + grant.pcm_bytes;
    let range_header = request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok());
    let (status, start, end) = if let Some(raw_range) = range_header {
        let Ok((start, mut end)) = parse_range(raw_range, total) else {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{total}"))
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CACHE_CONTROL, "no-store")
                .body(Vec::new())
                .unwrap_or_else(|_| empty_response(StatusCode::RANGE_NOT_SATISFIABLE));
        };
        if end - start + 1 > MAX_STREAM_CHUNK {
            end = start + MAX_STREAM_CHUNK - 1;
        }
        (StatusCode::PARTIAL_CONTENT, start, end)
    } else {
        (StatusCode::OK, 0, total - 1)
    };
    let content_len = end - start + 1;
    let body = if method == Method::HEAD {
        Vec::new()
    } else {
        let Ok(conn) = store.conn.lock() else {
            return empty_response(StatusCode::INTERNAL_SERVER_ERROR);
        };
        match read_wav_range(&conn, &grant, start, end) {
            Ok(bytes) => bytes,
            Err(_) => return empty_response(StatusCode::NOT_FOUND),
        }
    };
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, content_len.to_string())
        .header(header::CACHE_CONTROL, "no-store");
    if status == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{total}"));
    }
    builder
        .body(body)
        .unwrap_or_else(|_| empty_response(StatusCode::INTERNAL_SERVER_ERROR))
}

pub(crate) fn handle_protocol<R: tauri::Runtime>(
    ctx: UriSchemeContext<'_, R>,
    request: Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    let app = ctx.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let response = build_response(&app, &request);
        responder.respond(response);
    });
}

fn resolve_bounds(
    conn: &Connection,
    id: &str,
    segment_id: Option<&str>,
) -> Result<(String, i64, i64), String> {
    let meeting = read(conn, id)?;
    let title = text(&meeting, "title").to_owned();
    let duration = meeting["durationMs"].as_i64().ok_or("录音时长无效")?;
    if duration <= 0 {
        return Err("会议尚无录音".into());
    }
    if let Some(seg_id) = segment_id {
        let segment = meeting["segments"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| text(row, "id") == seg_id))
            .ok_or("找不到该转录片段")?;
        let start = segment["startMs"].as_i64().ok_or("片段开始时间无效")?;
        let end = segment["endMs"]
            .as_i64()
            .ok_or("片段结束时间无效")?
            .min(duration);
        if start < 0 || end <= start {
            return Err("片段录音范围无效".into());
        }
        return Ok((title, start, end));
    }
    Ok((title, 0, duration))
}

fn stream_url(token: &str) -> String {
    #[cfg(target_os = "windows")]
    {
        format!("http://perch-audio.localhost/{token}.wav")
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!("perch-audio://localhost/{token}.wav")
    }
}

#[tauri::command]
pub async fn meeting_audio_stream(
    app: tauri::AppHandle,
    workspace_id: String,
    id: String,
    segment_id: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let store = state.store.lock().map_err(|e| e.to_string())?;
        workspace(&store, &workspace_id)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        let (_, start_ms, end_ms) = resolve_bounds(&conn, &id, segment_id.as_deref())?;
        let pcm_bytes = ((end_ms - start_ms) as u64)
            .checked_mul(PCM_BYTES_PER_MS)
            .ok_or("录音大小超出范围")?;
        wav_header(pcm_bytes)?;
        let token = register_grant(StreamGrant {
            workspace_id,
            generation: store.generation.clone(),
            meeting_id: id,
            start_ms,
            end_ms,
            pcm_bytes,
            created_at: Instant::now(),
        })?;
        Ok(json!({
            "url": stream_url(&token),
            "durationMs": end_ms - start_ms,
        }))
    })
    .await
    .map_err(|_| "准备音频流任务异常中断".to_string())?
}

fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if matches!(c, '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "会议录音.wav".into()
    } else if trimmed.to_ascii_lowercase().ends_with(".wav") {
        trimmed.into()
    } else {
        format!("{trimmed}.wav")
    }
}

fn export_wav_to_file(
    conn: &Connection,
    meeting_id: &str,
    start_ms: i64,
    end_ms: i64,
    path: &Path,
) -> Result<(), String> {
    let pcm_bytes = ((end_ms - start_ms) as u64)
        .checked_mul(PCM_BYTES_PER_MS)
        .ok_or("录音大小超出范围")?;
    let header = wav_header(pcm_bytes)?;
    let file = File::create(path).map_err(|_| "无法创建导出音频文件")?;
    let mut writer = BufWriter::new(file);
    writer
        .write_all(&header)
        .map_err(|_| "写入音频文件头失败")?;
    let mut cursor = start_ms;
    while cursor < end_ms {
        let next = (cursor + EXPORT_WINDOW_MS).min(end_ms);
        let pcm = speakers::read_interval(conn, meeting_id, cursor..next)?;
        writer.write_all(&pcm).map_err(|_| "写入音频数据失败")?;
        cursor = next;
    }
    writer.flush().map_err(|_| "保存音频文件失败".to_string())
}

#[tauri::command]
pub async fn meeting_audio_export(
    app: tauri::AppHandle,
    workspace_id: String,
    id: String,
    segment_id: Option<String>,
    filename: Option<String>,
) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (default_name, start_ms, end_ms) = {
            let state = app.state::<AppState>();
            let store = state.store.lock().map_err(|e| e.to_string())?;
            workspace(&store, &workspace_id)?;
            let conn = store.conn.lock().map_err(|e| e.to_string())?;
            let (title, start_ms, end_ms) = resolve_bounds(&conn, &id, segment_id.as_deref())?;
            let raw_name = filename.unwrap_or_else(|| {
                if segment_id.is_some() {
                    format!("{title}-{start_ms}-{end_ms}.wav")
                } else {
                    format!("{title}.wav")
                }
            });
            (sanitize_filename(&raw_name), start_ms, end_ms)
        };
        let selected = app
            .dialog()
            .file()
            .set_title("导出会议录音")
            .set_file_name(default_name)
            .add_filter("WAV 音频", &["wav"])
            .blocking_save_file();
        let Some(selected) = selected else {
            return Ok(false);
        };
        let path = selected
            .into_path()
            .map_err(|_| "请选择本地文件保存位置")?;
        let state = app.state::<AppState>();
        let store = state.store.lock().map_err(|e| e.to_string())?;
        workspace(&store, &workspace_id)?;
        let conn = store.conn.lock().map_err(|e| e.to_string())?;
        export_wav_to_file(&conn, &id, start_ms, end_ms, &path)?;
        Ok(true)
    })
    .await
    .map_err(|_| "导出录音任务异常中断".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::Store;
    use rusqlite::params;

    #[test]
    fn parse_range_handles_open_closed_suffix_and_invalid_ranges() {
        assert_eq!(parse_range("bytes=0-1", 1000), Ok((0, 1)));
        assert_eq!(parse_range("bytes=100-", 1000), Ok((100, 999)));
        assert_eq!(parse_range("bytes=100-5000", 1000), Ok((100, 999)));
        assert_eq!(parse_range("bytes=-50", 1000), Ok((950, 999)));
        assert_eq!(parse_range("bytes=-5000", 1000), Ok((0, 999)));
        assert!(parse_range("bytes=1000-", 1000).is_err());
        assert!(parse_range("bytes=200-100", 1000).is_err());
        assert!(parse_range("bytes=0-1, 2-3", 1000).is_err());
        assert!(parse_range("bytes=-0", 1000).is_err());
        assert!(parse_range("items=0-1", 1000).is_err());
    }

    #[test]
    fn read_wav_range_and_export_match_full_wav_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("ws")).unwrap();
        let pcm1: Vec<u8> = (0..3200u32).map(|i| (i % 251) as u8).collect();
        let pcm2: Vec<u8> = (0..6400u32).map(|i| ((i * 7) % 251) as u8).collect();
        let mut full_pcm = Vec::new();
        full_pcm.extend_from_slice(&pcm1);
        full_pcm.extend_from_slice(&pcm2);
        let expected_wav = super::super::wav(&full_pcm);
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "INSERT INTO meetings VALUES ('m1', 1, ?1)",
                [json!({"id":"m1","revision":1,"title":"测试/会议","speakerNames":{}}).to_string()],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO meeting_audio_chunks (meeting_id,chunk_id,sequence,duration_ms,pcm) VALUES ('m1','c1',0,100,?1)",
                params![pcm1],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO meeting_audio_chunks (meeting_id,chunk_id,sequence,duration_ms,pcm) VALUES ('m1','c2',1,200,?1)",
                params![pcm2],
            )
            .unwrap();
            let grant = StreamGrant {
                workspace_id: store.workspace_id.clone(),
                generation: store.generation.clone(),
                meeting_id: "m1".into(),
                start_ms: 0,
                end_ms: 300,
                pcm_bytes: full_pcm.len() as u64,
                created_at: Instant::now(),
            };
            // 跨 WAV 头与 PCM 边界（含非 32 字节对齐起点）
            let head_and_pcm = read_wav_range(&conn, &grant, 20, 77).unwrap();
            assert_eq!(head_and_pcm, expected_wav[20..=77]);
            // 跨两个 SQLite 分片边界
            let cross_chunks = read_wav_range(&conn, &grant, 44 + 3180, 44 + 3250).unwrap();
            assert_eq!(cross_chunks, expected_wav[44 + 3180..=44 + 3250]);
            // 完整流式导出文件与内存 WAV 逐字节一致
            let out_path = dir.path().join("out.wav");
            export_wav_to_file(&conn, "m1", 0, 300, &out_path).unwrap();
            assert_eq!(std::fs::read(&out_path).unwrap(), expected_wav);
        }
    }
}
