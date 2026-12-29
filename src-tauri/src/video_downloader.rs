use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};
use tokio::io::AsyncWriteExt;
use url::Url;

use crate::agent_hub::path_probe::{build_child_path, discover_search_paths};

const PROGRESS_EVENT: &str = "video-downloader-progress";
const ALLOWED_COOKIE_BROWSERS: &[&str] = &["chrome", "edge", "safari", "firefox", "arc", "brave"];
const MAX_THUMBNAIL_BYTES: usize = 512 * 1024;
const DIRECT_MEDIA_EXTS: &[&str] = &[
    "mp4", "webm", "mov", "m4v", "mkv", "m4a", "mp3", "wav", "flac", "aac", "ogg",
];

#[cfg(unix)]
fn configure_process_group(cmd: &mut Command) {
    use std::os::unix::process::CommandExt;
    cmd.process_group(0);
}

#[cfg(windows)]
fn configure_process_group(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(any(unix, windows)))]
fn configure_process_group(_cmd: &mut Command) {}

#[cfg(unix)]
fn kill_process_group(pid: u32) {
    if pid == 0 {
        return;
    }
    unsafe {
        libc::kill(-(pid as i32), libc::SIGKILL);
        libc::kill(pid as i32, libc::SIGKILL);
    }
}

#[cfg(windows)]
fn kill_process_group(pid: u32) {
    if pid == 0 {
        return;
    }
    let _ = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(not(any(unix, windows)))]
fn kill_process_group(_pid: u32) {}

#[derive(Clone)]
struct ActiveDownload {
    cancelled: Arc<AtomicBool>,
    pid: Arc<AtomicU32>,
}

#[derive(Default)]
pub struct VideoDownloaderManager {
    tasks: Mutex<HashMap<String, ActiveDownload>>,
}

impl VideoDownloaderManager {
    fn register(&self, task_id: &str) -> ActiveDownload {
        let handle = ActiveDownload {
            cancelled: Arc::new(AtomicBool::new(false)),
            pid: Arc::new(AtomicU32::new(0)),
        };
        if let Ok(mut map) = self.tasks.lock() {
            if let Some(prev) = map.insert(task_id.to_string(), handle.clone()) {
                prev.cancelled.store(true, Ordering::SeqCst);
                kill_process_group(prev.pid.load(Ordering::SeqCst));
            }
        }
        handle
    }

    fn finish(&self, task_id: &str) {
        if let Ok(mut map) = self.tasks.lock() {
            map.remove(task_id);
        }
    }

    pub fn cancel(&self, task_id: &str) -> bool {
        if let Ok(map) = self.tasks.lock() {
            if let Some(handle) = map.get(task_id) {
                handle.cancelled.store(true, Ordering::SeqCst);
                kill_process_group(handle.pid.load(Ordering::SeqCst));
                return true;
            }
        }
        false
    }

    pub fn shutdown(&self) {
        let handles: Vec<ActiveDownload> = self
            .tasks
            .lock()
            .map(|mut map| map.drain().map(|(_, v)| v).collect())
            .unwrap_or_default();
        for h in handles {
            h.cancelled.store(true, Ordering::SeqCst);
            kill_process_group(h.pid.load(Ordering::SeqCst));
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDownloaderEnv {
    pub yt_dlp_path: Option<String>,
    pub yt_dlp_version: Option<String>,
    pub managed_yt_dlp: bool,
    pub ffmpeg_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub default_save_dir: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoFormatOption {
    pub id: String,
    pub label: String,
    pub detail: String,
    pub ext: String,
    pub height: Option<u64>,
    pub filesize: Option<u64>,
    pub audio_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoParseResult {
    pub url: String,
    pub canonical_url: String,
    pub platform: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration_sec: Option<f64>,
    pub thumbnail_data_url: Option<String>,
    pub formats: Vec<VideoFormatOption>,
    pub engine: String,
    pub direct_download_url: Option<String>,
}

fn default_delogo_mode() -> String {
    "smart".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDelogoConfig {
    pub enabled: bool,
    pub preset: String,
    #[serde(default = "default_delogo_mode")]
    pub mode: String,
    pub x_pct: f64,
    pub y_pct: f64,
    pub w_pct: f64,
    pub h_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDownloadRequest {
    pub task_id: String,
    pub url: String,
    pub title: Option<String>,
    pub format_id: String,
    pub save_dir: String,
    pub cookies_browser: Option<String>,
    #[serde(default)]
    pub download_cover: bool,
    pub direct_download_url: Option<String>,
    #[serde(default)]
    pub delogo: Option<VideoDelogoConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDownloadProgress {
    pub task_id: String,
    /// starting | downloading | merging | completed | cancelled | failed
    pub status: String,
    pub percent: Option<f64>,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub file_path: Option<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPreviewFrameRequest {
    pub local_path: Option<String>,
    pub direct_url: Option<String>,
    pub url: Option<String>,
    pub cookies_browser: Option<String>,
    #[serde(default)]
    pub timestamp_sec: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPreviewFrameResult {
    pub data_url: String,
    pub timestamp_sec: f64,
}

fn emit_progress<R: tauri::Runtime>(app: &AppHandle<R>, payload: VideoDownloadProgress) {
    let _ = app.emit(PROGRESS_EVENT, payload);
}

fn managed_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".perch")
        .join("tools")
        .join("video-downloader")
}

fn managed_yt_dlp_path() -> PathBuf {
    let name = if cfg!(target_os = "windows") {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    managed_dir().join(name)
}

pub fn default_save_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Downloads")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Perch")
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.is_file()
        && std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn find_system_bin(names: &[&str]) -> Option<PathBuf> {
    for dir in discover_search_paths() {
        for name in names {
            let candidate = dir.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn resolve_yt_dlp() -> Option<(PathBuf, bool)> {
    let managed = managed_yt_dlp_path();
    if is_executable(&managed) {
        return Some((managed, true));
    }
    let names: &[&str] = if cfg!(target_os = "windows") {
        &["yt-dlp.exe", "yt-dlp.cmd", "yt-dlp"]
    } else {
        &["yt-dlp"]
    };
    find_system_bin(names).map(|p| (p, false))
}

fn resolve_ffmpeg() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(target_os = "windows") {
        &["ffmpeg.exe", "ffmpeg"]
    } else {
        &["ffmpeg"]
    };
    find_system_bin(names)
}

fn resolve_ffprobe(ffmpeg_bin: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(target_os = "windows") {
        &["ffprobe.exe", "ffprobe"]
    } else {
        &["ffprobe"]
    };
    if let Some(parent) = ffmpeg_bin.parent() {
        for name in names {
            let candidate = parent.join(name);
            if is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    find_system_bin(names)
}

fn is_audio_only_download(format_id: &str, path: Option<&Path>) -> bool {
    if matches!(format_id, "audio_mp3" | "audio_best" | "direct_mp3") {
        return true;
    }
    if let Some(p) = path {
        if let Some(ext) = p
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
        {
            return matches!(ext.as_str(), "mp3" | "m4a" | "wav" | "flac" | "aac" | "ogg");
        }
    }
    false
}

/// 将百分比配置转换为 FFmpeg `delogo` 安全像素区域（严格满足 x,y,w,h >= 2 且 x+w <= W-2, y+h <= H-2）。
pub fn compute_delogo_rect(
    video_w: u32,
    video_h: u32,
    cfg: &VideoDelogoConfig,
) -> Result<(u32, u32, u32, u32), String> {
    if video_w < 8 || video_h < 8 {
        return Err(format!("视频分辨率过小（{video_w}×{video_h}），无法执行去角标水印"));
    }
    let clamp_pct = |v: f64, lo: f64, hi: f64| -> f64 {
        if v.is_finite() {
            v.clamp(lo, hi)
        } else {
            lo
        }
    };
    let max_x = video_w - 4;
    let max_y = video_h - 4;

    let x_pct = clamp_pct(cfg.x_pct, 0.0, 99.0);
    let y_pct = clamp_pct(cfg.y_pct, 0.0, 99.0);
    let w_pct = clamp_pct(cfg.w_pct, 1.0, 100.0);
    let h_pct = clamp_pct(cfg.h_pct, 1.0, 100.0);

    let mut x = ((video_w as f64) * x_pct / 100.0).round() as i64;
    let mut y = ((video_h as f64) * y_pct / 100.0).round() as i64;
    let mut w = ((video_w as f64) * w_pct / 100.0).round() as i64;
    let mut h = ((video_h as f64) * h_pct / 100.0).round() as i64;

    x = x.clamp(2, max_x as i64);
    y = y.clamp(2, max_y as i64);
    w = w.clamp(2, (video_w - 2) as i64 - x);
    h = h.clamp(2, (video_h - 2) as i64 - y);

    Ok((x as u32, y as u32, w as u32, h as u32))
}

fn parse_wxh_from_ffmpeg_stderr(stderr: &str) -> Option<(u32, u32)> {
    for line in stderr.lines() {
        if !line.contains("Video:") {
            continue;
        }
        for token in line.split(|c: char| c.is_whitespace() || c == ',' || c == '[' || c == ']') {
            let Some((ws, hs)) = token.split_once('x') else {
                continue;
            };
            if ws.is_empty() || hs.is_empty() {
                continue;
            }
            if !ws.chars().all(|c| c.is_ascii_digit()) || !hs.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let (Ok(w), Ok(h)) = (ws.parse::<u32>(), hs.parse::<u32>()) {
                if w >= 8 && h >= 8 {
                    return Some((w, h));
                }
            }
        }
    }
    None
}

fn parse_duration_from_ffmpeg_stderr(stderr: &str) -> Option<f64> {
    let idx = stderr.find("Duration:")?;
    let rest = stderr[idx + "Duration:".len()..].trim_start();
    let time_str = rest.split(',').next()?.trim();
    let parts: Vec<&str> = time_str.split(':').collect();
    if parts.len() != 3 {
        return None;
    }
    let h: f64 = parts[0].parse().ok()?;
    let m: f64 = parts[1].parse().ok()?;
    let s: f64 = parts[2].parse().ok()?;
    let total = h * 3600.0 + m * 60.0 + s;
    (total.is_finite() && total > 0.0).then_some(total)
}

fn probe_video_geometry(
    ffmpeg_bin: &Path,
    input: &Path,
) -> Result<(u32, u32, Option<f64>), String> {
    if let Some(ffprobe_bin) = resolve_ffprobe(ffmpeg_bin) {
        let mut cmd = Command::new(&ffprobe_bin);
        cmd.args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,duration:format=duration:stream_side_data=rotation:stream_tags=rotate",
            "-of",
            "json",
        ])
        .arg(input)
        .env("PATH", build_child_path(&ffprobe_bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
        configure_process_group(&mut cmd);
        if let Ok(output) = cmd.output() {
            if output.status.success() {
                if let Ok(json) = serde_json::from_slice::<Value>(&output.stdout) {
                    if let Some(stream) = json.pointer("/streams/0") {
                        let raw_w = stream.get("width").and_then(Value::as_u64).unwrap_or(0) as u32;
                        let raw_h = stream.get("height").and_then(Value::as_u64).unwrap_or(0) as u32;
                        if raw_w >= 8 && raw_h >= 8 {
                            let rotation = stream
                                .get("side_data_list")
                                .and_then(Value::as_array)
                                .and_then(|arr| {
                                    arr.iter()
                                        .find_map(|item| item.get("rotation").and_then(Value::as_f64))
                                })
                                .or_else(|| {
                                    stream
                                        .pointer("/tags/rotate")
                                        .and_then(|v| {
                                            v.as_f64()
                                                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                                        })
                                })
                                .unwrap_or(0.0);
                            let (w, h) = if (rotation.round() as i32).abs() % 180 == 90 {
                                (raw_h, raw_w)
                            } else {
                                (raw_w, raw_h)
                            };
                            let duration = stream
                                .get("duration")
                                .and_then(|v| {
                                    v.as_f64()
                                        .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                                })
                                .or_else(|| {
                                    json.pointer("/format/duration").and_then(|v| {
                                        v.as_f64()
                                            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
                                    })
                                })
                                .filter(|d| d.is_finite() && *d > 0.0);
                            return Ok((w, h, duration));
                        }
                    }
                }
            }
        }
    }

    let mut cmd = Command::new(ffmpeg_bin);
    cmd.arg("-i")
        .arg(input)
        .env("PATH", build_child_path(ffmpeg_bin))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);
    let output = cmd
        .output()
        .map_err(|e| format!("无法探测视频尺寸：{e}"))?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (w, h) = parse_wxh_from_ffmpeg_stderr(&stderr)
        .ok_or_else(|| "无法读取视频分辨率，已中止去角标水印".to_string())?;
    let duration = parse_duration_from_ffmpeg_stderr(&stderr);
    Ok((w, h, duration))
}

enum DelogoOutcome {
    Completed,
    Cancelled,
}

fn align_even_rect(
    video_w: u32,
    video_h: u32,
    mut x: u32,
    mut y: u32,
    mut w: u32,
    mut h: u32,
) -> (u32, u32, u32, u32) {
    let max_x = video_w.saturating_sub(2);
    let max_y = video_h.saturating_sub(2);
    if w > max_x.saturating_sub(2) {
        w = max_x.saturating_sub(2);
    }
    if h > max_y.saturating_sub(2) {
        h = max_y.saturating_sub(2);
    }
    if w % 2 == 1 {
        w = w.saturating_sub(1);
    }
    if h % 2 == 1 {
        h = h.saturating_sub(1);
    }
    w = w.max(4).min(max_x.saturating_sub(2));
    h = h.max(4).min(max_y.saturating_sub(2));
    x = x.clamp(2, max_x.saturating_sub(w).max(2));
    y = y.clamp(2, max_y.saturating_sub(h).max(2));
    (x, y, w, h)
}

/// 积分图快速均值模糊（O(W*H)），用于估计局部背景亮度。
fn box_blur_gray(src: &[u8], w: usize, h: usize, radius: usize) -> Vec<u8> {
    let stride = w + 1;
    let mut sat = vec![0u64; stride * (h + 1)];
    for y in 0..h {
        let mut row_sum = 0u64;
        for x in 0..w {
            row_sum += u64::from(src[y * w + x]);
            sat[(y + 1) * stride + (x + 1)] = sat[y * stride + (x + 1)] + row_sum;
        }
    }
    let mut out = vec![0u8; w * h];
    for y in 0..h {
        let y0 = y.saturating_sub(radius);
        let y1 = (y + radius + 1).min(h);
        for x in 0..w {
            let x0 = x.saturating_sub(radius);
            let x1 = (x + radius + 1).min(w);
            let sum = sat[y1 * stride + x1] + sat[y0 * stride + x0]
                - sat[y0 * stride + x1]
                - sat[y1 * stride + x0];
            let area = ((x1 - x0) * (y1 - y0)) as u64;
            out[y * w + x] = (sum / area.max(1)) as u8;
        }
    }
    out
}

/// 基于多帧时序静止高频笔触提取 ROI 水印掩码；动态背景会自然抵消。
fn build_smart_roi_mask(frames: &[Vec<u8>], rw: usize, rh: usize) -> Option<Vec<u8>> {
    let total = rw.checked_mul(rh)?;
    if frames.len() < 3 || rw < 8 || rh < 8 {
        return None;
    }
    let valid_frames: Vec<&[u8]> = frames
        .iter()
        .filter(|f| f.len() == total)
        .map(Vec::as_slice)
        .collect();
    let n = valid_frames.len();
    if n < 3 {
        return None;
    }

    let residuals: Vec<Vec<i16>> = valid_frames
        .iter()
        .map(|f| {
            let bg = box_blur_gray(f, rw, rh, 10);
            f.iter()
                .zip(bg.iter())
                .map(|(&p, &b)| i16::from(p) - i16::from(b))
                .collect()
        })
        .collect();

    let p30_idx = (n * 3) / 10;
    let p70_idx = ((n * 7) / 10).min(n - 1);
    let mut vals = vec![0i16; n];
    let mut raw_mask = vec![0u8; total];

    for i in 0..total {
        for (fi, res) in residuals.iter().enumerate() {
            vals[fi] = res[i];
        }
        vals.sort_unstable();
        if vals[p30_idx] >= 14 || vals[p70_idx] <= -26 {
            raw_mask[i] = 255;
        }
    }

    // 8 邻域连通域过滤，剔除面积 < 8 像素的孤立噪点
    let mut visited = vec![false; total];
    let mut clean_mask = vec![0u8; total];
    let mut stack = Vec::new();
    let mut comp = Vec::new();

    for start in 0..total {
        if raw_mask[start] == 0 || visited[start] {
            continue;
        }
        stack.clear();
        comp.clear();
        visited[start] = true;
        stack.push(start);
        while let Some(idx) = stack.pop() {
            comp.push(idx);
            let x = idx % rw;
            let y = idx / rw;
            let y_min = y.saturating_sub(1);
            let y_max = (y + 1).min(rh - 1);
            let x_min = x.saturating_sub(1);
            let x_max = (x + 1).min(rw - 1);
            for ny in y_min..=y_max {
                for nx in x_min..=x_max {
                    let ni = ny * rw + nx;
                    if raw_mask[ni] > 0 && !visited[ni] {
                        visited[ni] = true;
                        stack.push(ni);
                    }
                }
            }
        }
        if comp.len() >= 8 {
            for &idx in &comp {
                clean_mask[idx] = 255;
            }
        }
    }

    // 半径 3px 的圆形膨胀，覆盖文字抗锯齿边缘及轻微投影
    let mut dilated = vec![0u8; total];
    let mut hit_count = 0usize;
    let offsets: Vec<(isize, isize)> = (-3isize..=3)
        .flat_map(|dy| (-3isize..=3).map(move |dx| (dx, dy)))
        .filter(|(dx, dy)| dx * dx + dy * dy <= 9)
        .collect();

    for y in 0..rh {
        for x in 0..rw {
            if clean_mask[y * rw + x] == 0 {
                continue;
            }
            for &(dx, dy) in &offsets {
                let nx = x as isize + dx;
                let ny = y as isize + dy;
                if nx >= 0 && ny >= 0 && (nx as usize) < rw && (ny as usize) < rh {
                    let ni = ny as usize * rw + nx as usize;
                    if dilated[ni] == 0 {
                        dilated[ni] = 255;
                        hit_count += 1;
                    }
                }
            }
        }
    }

    let ratio = hit_count as f64 / total as f64;
    if !(0.002..=0.75).contains(&ratio) {
        return None;
    }
    Some(dilated)
}

/// 生成带圆角的平滑区域掩码（用于「区域柔化」模式或智能检测无命中时的回退）。
fn build_soft_roi_mask(rw: usize, rh: usize) -> Vec<u8> {
    let mut mask = vec![0u8; rw * rh];
    let r = (rw.min(rh) / 6).max(2) as f64;
    for y in 0..rh {
        for x in 0..rw {
            let fx = x as f64;
            let fy = y as f64;
            let dx = if fx < r {
                r - fx
            } else if fx > (rw - 1) as f64 - r {
                fx - ((rw - 1) as f64 - r)
            } else {
                0.0
            };
            let dy = if fy < r {
                r - fy
            } else if fy > (rh - 1) as f64 - r {
                fy - ((rh - 1) as f64 - r)
            } else {
                0.0
            };
            if dx * dx + dy * dy <= r * r {
                mask[y * rw + x] = 255;
            }
        }
    }
    mask
}

fn sample_roi_gray_frames(
    ffmpeg_bin: &Path,
    input: &Path,
    rx: u32,
    ry: u32,
    rw: u32,
    rh: u32,
    duration_sec: Option<f64>,
) -> Vec<Vec<u8>> {
    const TARGET_FRAMES: usize = 10;
    let frame_bytes = (rw as usize).saturating_mul(rh as usize);
    if frame_bytes == 0 {
        return Vec::new();
    }
    let dur = duration_sec.unwrap_or(8.0).max(1.0);
    let start = dur * 0.16;
    let span = (dur * 0.76).max(0.5);
    let fps = (TARGET_FRAMES as f64 / span).clamp(0.1, 10.0);
    let vf = format!("fps={fps:.3},crop={rw}:{rh}:{rx}:{ry},format=gray");
    let max_bytes = frame_bytes.saturating_mul(TARGET_FRAMES);

    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(["-v", "error", "-ss", &format!("{start:.2}"), "-i"])
        .arg(input)
        .args([
            "-vf",
            &vf,
            "-frames:v",
            &TARGET_FRAMES.to_string(),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "gray",
            "pipe:1",
        ])
        .env("PATH", build_child_path(ffmpeg_bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut cmd);

    let Ok(mut child) = cmd.spawn() else {
        return Vec::new();
    };
    let pid = child.id();
    let stdout = child.stdout.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(s) = stdout {
            use std::io::Read;
            let _ = s.take(max_bytes as u64).read_to_end(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        if Instant::now() >= deadline {
            kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let raw = out_handle.join().unwrap_or_default();
    raw.chunks_exact(frame_bytes).map(|c| c.to_vec()).collect()
}

fn write_full_frame_mask_png(
    frame: (u32, u32),
    roi: (u32, u32, u32, u32),
    roi_mask: &[u8],
    out_path: &Path,
) -> Result<(), String> {
    let (video_w, video_h) = frame;
    let (rx, ry, rw, rh) = roi;
    let mut img = image::GrayImage::new(video_w, video_h);
    let rw_u = rw as usize;
    for y in 0..rh {
        let gy = ry + y;
        if gy < 2 || gy >= video_h.saturating_sub(2) {
            continue;
        }
        for x in 0..rw {
            let gx = rx + x;
            if gx < 2 || gx >= video_w.saturating_sub(2) {
                continue;
            }
            let val = roi_mask[y as usize * rw_u + x as usize];
            if val > 0 {
                img.put_pixel(gx, gy, image::Luma([val]));
            }
        }
    }
    img.save(out_path)
        .map_err(|e| format!("生成去水印掩码文件失败：{e}"))
}

fn escape_ffmpeg_filter_path(path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let mut out = String::with_capacity(normalized.len() + 8);
    for ch in normalized.chars() {
        match ch {
            ':' | '\'' | '[' | ']' | ',' | ';' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out
}

fn run_ffmpeg_delogo(
    app: &AppHandle,
    task_id: &str,
    input: &Path,
    output: &Path,
    cfg: &VideoDelogoConfig,
    handle: &ActiveDownload,
) -> Result<DelogoOutcome, String> {
    if handle.cancelled.load(Ordering::SeqCst) {
        return Ok(DelogoOutcome::Cancelled);
    }
    let ffmpeg_bin =
        resolve_ffmpeg().ok_or_else(|| "未检测到 ffmpeg，无法执行去角标水印后处理".to_string())?;
    let (video_w, video_h, duration_sec) = probe_video_geometry(&ffmpeg_bin, input)?;
    let (raw_x, raw_y, raw_w, raw_h) = compute_delogo_rect(video_w, video_h, cfg)?;
    let (x, y, rw, rh) = align_even_rect(video_w, video_h, raw_x, raw_y, raw_w, raw_h);

    let want_smart = cfg.mode.trim() != "soft";
    let (roi_mask, used_smart) = if want_smart {
        emit_progress(
            app,
            VideoDownloadProgress {
                task_id: task_id.to_string(),
                status: "merging".into(),
                percent: Some(0.0),
                speed: None,
                eta: None,
                downloaded_bytes: None,
                total_bytes: None,
                file_path: None,
                message: Some("正在分析静止水印笔触…".into()),
            },
        );
        let frames = sample_roi_gray_frames(&ffmpeg_bin, input, x, y, rw, rh, duration_sec);
        if handle.cancelled.load(Ordering::SeqCst) {
            return Ok(DelogoOutcome::Cancelled);
        }
        match build_smart_roi_mask(&frames, rw as usize, rh as usize) {
            Some(mask) => (mask, true),
            None => (build_soft_roi_mask(rw as usize, rh as usize), false),
        }
    } else {
        (build_soft_roi_mask(rw as usize, rh as usize), false)
    };

    let mask_path =
        std::env::temp_dir().join(format!("perch-removelogo-{}.png", uuid::Uuid::new_v4()));
    write_full_frame_mask_png((video_w, video_h), (x, y, rw, rh), &roi_mask, &mask_path)?;

    let status_prefix = if used_smart {
        "正在智能修复角标水印"
    } else {
        "正在柔和修复角标水印"
    };
    emit_progress(
        app,
        VideoDownloadProgress {
            task_id: task_id.to_string(),
            status: "merging".into(),
            percent: Some(2.0),
            speed: None,
            eta: None,
            downloaded_bytes: None,
            total_bytes: None,
            file_path: None,
            message: Some(format!("{status_prefix}（{rw}×{rh}）…")),
        },
    );

    let ext_lower = input
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    let copy_audio = matches!(ext_lower.as_str(), "mp4" | "mov" | "m4v");
    let filter = format!("removelogo=filename='{}'", escape_ffmpeg_filter_path(&mask_path));

    let mut cmd = Command::new(&ffmpeg_bin);
    cmd.arg("-y")
        .arg("-i")
        .arg(input)
        .args([
            "-vf",
            &filter,
            "-c:v",
            "libx264",
            "-preset",
            "fast",
            "-crf",
            "21",
            "-pix_fmt",
            "yuv420p",
        ]);
    if copy_audio {
        cmd.args(["-c:a", "copy"]);
    } else {
        cmd.args(["-c:a", "aac", "-b:a", "192k"]);
    }
    cmd.args(["-movflags", "+faststart", "-progress", "pipe:1", "-nostats"])
        .arg(output)
        .env("PATH", build_child_path(&ffmpeg_bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let _ = std::fs::remove_file(&mask_path);
            return Err(format!("无法启动 ffmpeg 去角标水印：{e}"));
        }
    };
    handle.pid.store(child.id(), Ordering::SeqCst);

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let last_err = Arc::new(Mutex::new(String::new()));

    let err_slot = last_err.clone();
    let err_thread = std::thread::spawn(move || {
        let Some(err) = stderr else { return };
        for line in BufReader::new(err).lines().map_while(Result::ok) {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                if let Ok(mut slot) = err_slot.lock() {
                    *slot = trimmed.to_string();
                }
            }
        }
    });

    let app_prog = app.clone();
    let tid_prog = task_id.to_string();
    let out_thread = std::thread::spawn(move || {
        let Some(out) = stdout else { return };
        let mut last_emit = Instant::now() - Duration::from_secs(1);
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Some(raw_us) = line.trim().strip_prefix("out_time_us=") {
                if let (Ok(us), Some(dur)) = (raw_us.trim().parse::<f64>(), duration_sec) {
                    if dur > 0.0 && last_emit.elapsed() >= Duration::from_millis(120) {
                        last_emit = Instant::now();
                        let pct = ((us / 1_000_000.0) / dur * 100.0).clamp(0.0, 99.0);
                        emit_progress(
                            &app_prog,
                            VideoDownloadProgress {
                                task_id: tid_prog.clone(),
                                status: "merging".into(),
                                percent: Some(pct),
                                speed: None,
                                eta: None,
                                downloaded_bytes: None,
                                total_bytes: None,
                                file_path: None,
                                message: Some(format!("{status_prefix}（{rw}×{rh} · {pct:.0}%）…")),
                            },
                        );
                    }
                }
            }
        }
    });

    let exit_status = child.wait();
    let _ = out_thread.join();
    let _ = err_thread.join();
    let _ = std::fs::remove_file(&mask_path);

    if handle.cancelled.load(Ordering::SeqCst) {
        let _ = std::fs::remove_file(output);
        return Ok(DelogoOutcome::Cancelled);
    }
    if !exit_status.is_ok_and(|s| s.success()) {
        let _ = std::fs::remove_file(output);
        let detail = last_err
            .lock()
            .ok()
            .map(|s| s.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "ffmpeg 处理失败".into());
        return Err(format!("去角标水印失败：{detail}"));
    }
    Ok(DelogoOutcome::Completed)
}

fn replace_file(src: &Path, dst: &Path) -> Result<(), String> {
    if cfg!(target_os = "windows") && dst.exists() {
        let _ = std::fs::remove_file(dst);
    }
    std::fs::rename(src, dst).map_err(|e| format!("保存处理后文件失败：{e}"))
}

fn delogo_target_paths(target: &Path) -> (PathBuf, PathBuf) {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let final_target = target.with_extension("mp4");
    let tmp_out = parent.join(format!(".{stem}.delogo.mp4"));
    (final_target, tmp_out)
}

fn read_cmd_first_line(bin: &Path, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .env("PATH", build_child_path(bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    configure_process_group(&mut cmd);
    let mut child = cmd.spawn().ok()?;
    let pid = child.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            if !status.success() {
                return None;
            }
            let out = child.wait_with_output().ok()?;
            return String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(|l| l.chars().take(120).collect());
        }
        if Instant::now() >= deadline {
            kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

fn collect_env() -> VideoDownloaderEnv {
    let yt = resolve_yt_dlp();
    let (yt_dlp_path, yt_dlp_version, managed_yt_dlp) = match yt {
        Some((p, managed)) => {
            let ver = read_cmd_first_line(&p, &["--version"]);
            (Some(p.to_string_lossy().to_string()), ver, managed)
        }
        None => (None, None, false),
    };
    let ff = resolve_ffmpeg();
    let (ffmpeg_path, ffmpeg_version) = match ff {
        Some(p) => {
            let ver = read_cmd_first_line(&p, &["-version"])
                .map(|line| line.split_whitespace().take(3).collect::<Vec<_>>().join(" "));
            (Some(p.to_string_lossy().to_string()), ver)
        }
        None => (None, None),
    };
    VideoDownloaderEnv {
        yt_dlp_path,
        yt_dlp_version,
        managed_yt_dlp,
        ffmpeg_path,
        ffmpeg_version,
        default_save_dir: default_save_dir().to_string_lossy().to_string(),
    }
}

pub fn validate_http_url(raw: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    let url = Url::parse(trimmed).map_err(|_| "链接格式无效，请检查后重试".to_string())?;
    match url.scheme() {
        "http" | "https" if url.host_str().is_some() => Ok(url),
        _ => Err("仅支持 http:// 或 https:// 链接".to_string()),
    }
}

fn sanitize_cookie_browser(raw: Option<&str>) -> Result<Option<String>, String> {
    let Some(val) = raw.map(str::trim).filter(|s| !s.is_empty() && *s != "none") else {
        return Ok(None);
    };
    let lower = val.to_lowercase();
    if ALLOWED_COOKIE_BROWSERS.contains(&lower.as_str()) {
        Ok(Some(lower))
    } else {
        Err(format!("不支持的浏览器 Cookie 来源：{val}"))
    }
}

pub fn detect_platform(raw_url: &str) -> String {
    let host = Url::parse(raw_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_lowercase()))
        .unwrap_or_default();
    if host.contains("douyin.com") || host.contains("iesdouyin.com") {
        "抖音".into()
    } else if host.contains("bilibili.com") || host.contains("b23.tv") {
        "B站".into()
    } else if host.contains("xiaohongshu.com") || host.contains("xhslink.com") {
        "小红书".into()
    } else if host.contains("kuaishou.com") || host.contains("chenzhongtech.com") {
        "快手".into()
    } else if host.contains("youtube.com") || host.contains("youtu.be") {
        "YouTube".into()
    } else if host.contains("tiktok.com") {
        "TikTok".into()
    } else if host == "x.com" || host.ends_with(".x.com") || host.contains("twitter.com") {
        "X".into()
    } else if host.contains("instagram.com") {
        "Instagram".into()
    } else if host.contains("weibo.com") || host.contains("weibo.cn") {
        "微博".into()
    } else if host.contains("vimeo.com") {
        "Vimeo".into()
    } else if !host.is_empty() {
        host.strip_prefix("www.").unwrap_or(&host).to_string()
    } else {
        "网页视频".into()
    }
}

fn direct_media_ext(url: &Url) -> Option<String> {
    let ext = Path::new(url.path())
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())?;
    DIRECT_MEDIA_EXTS.contains(&ext.as_str()).then_some(ext)
}

pub fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => ' ',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    let truncated: String = trimmed.chars().take(120).collect();
    if truncated.is_empty() {
        "video".into()
    } else {
        truncated
    }
}

fn format_bytes_short(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

pub fn parse_yt_dlp_json(raw_url: &str, json: &Value) -> VideoParseResult {
    let canonical_url = json
        .get("webpage_url")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(raw_url)
        .to_string();
    let platform = json
        .get("extractor_key")
        .and_then(Value::as_str)
        .map(|k| match k.to_lowercase().as_str() {
            "douyin" => "抖音".to_string(),
            "bilibili" => "B站".to_string(),
            "youtube" => "YouTube".to_string(),
            "tiktok" => "TikTok".to_string(),
            "twitter" => "X".to_string(),
            "xiaohongshu" => "小红书".to_string(),
            "kuaishou" => "快手".to_string(),
            "instagram" => "Instagram".to_string(),
            "weibo" => "微博".to_string(),
            "vimeo" => "Vimeo".to_string(),
            _ => detect_platform(&canonical_url),
        })
        .unwrap_or_else(|| detect_platform(&canonical_url));

    let title = json
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("未命名视频")
        .to_string();
    let uploader = json
        .get("uploader")
        .or_else(|| json.get("channel"))
        .or_else(|| json.get("creator"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let duration_sec = json.get("duration").and_then(Value::as_f64);

    let mut best_audio_size: Option<u64> = None;
    let mut heights: BTreeMap<u64, Option<u64>> = BTreeMap::new();
    let mut max_height: Option<u64> = None;

    if let Some(raw_formats) = json.get("formats").and_then(Value::as_array) {
        for f in raw_formats {
            let vcodec = f.get("vcodec").and_then(Value::as_str).unwrap_or("none");
            let acodec = f.get("acodec").and_then(Value::as_str).unwrap_or("none");
            let size = f
                .get("filesize")
                .or_else(|| f.get("filesize_approx"))
                .and_then(Value::as_u64);
            if vcodec == "none" && acodec != "none" {
                if let Some(sz) = size {
                    best_audio_size = Some(best_audio_size.map_or(sz, |cur| cur.max(sz)));
                }
                continue;
            }
            if vcodec == "none" {
                continue;
            }
            if let Some(h) = f.get("height").and_then(Value::as_u64).filter(|&h| h >= 144) {
                max_height = Some(max_height.map_or(h, |cur| cur.max(h)));
                let entry = heights.entry(h).or_insert(None);
                let combined_size = match (size, acodec != "none") {
                    (Some(sz), true) => Some(sz),
                    (Some(sz), false) => Some(sz + best_audio_size.unwrap_or(0)),
                    (None, _) => None,
                };
                if let Some(cs) = combined_size {
                    *entry = Some(entry.map_or(cs, |cur| cur.max(cs)));
                }
            }
        }
    }

    let mut formats = Vec::new();
    let best_detail = match max_height {
        Some(h) => format!("最高 {h}p · 自动合并音视频"),
        None => "自动选择最高画质并合并音视频".to_string(),
    };
    formats.push(VideoFormatOption {
        id: "best".into(),
        label: "最佳画质 (MP4)".into(),
        detail: best_detail,
        ext: "mp4".into(),
        height: max_height,
        filesize: max_height.and_then(|h| heights.get(&h).copied().flatten()),
        audio_only: false,
    });

    for (h, sz) in heights.into_iter().rev().take(6) {
        let label = if h >= 2160 {
            format!("4K ({h}p)")
        } else if h >= 1440 {
            format!("2K ({h}p)")
        } else {
            format!("{h}p MP4")
        };
        let detail = sz
            .map(|b| format!("约 {}", format_bytes_short(b)))
            .unwrap_or_else(|| "按该分辨率优先 MP4".into());
        formats.push(VideoFormatOption {
            id: format!("bestvideo[height<={h}]+bestaudio/best[height<={h}]/best"),
            label,
            detail,
            ext: "mp4".into(),
            height: Some(h),
            filesize: sz,
            audio_only: false,
        });
    }

    formats.push(VideoFormatOption {
        id: "audio_mp3".into(),
        label: "仅提取音频 (MP3)".into(),
        detail: "高质量 MP3 音频轨".into(),
        ext: "mp3".into(),
        height: None,
        filesize: best_audio_size,
        audio_only: true,
    });
    formats.push(VideoFormatOption {
        id: "audio_best".into(),
        label: "仅提取原声 (M4A)".into(),
        detail: "保留原始音频编码".into(),
        ext: "m4a".into(),
        height: None,
        filesize: best_audio_size,
        audio_only: true,
    });

    VideoParseResult {
        url: raw_url.to_string(),
        canonical_url,
        platform,
        title,
        uploader,
        duration_sec,
        thumbnail_data_url: None,
        formats,
        engine: "yt-dlp".into(),
        direct_download_url: None,
    }
}

pub struct ParsedProgress {
    pub percent: Option<f64>,
    pub downloaded: Option<u64>,
    pub total: Option<u64>,
    pub speed: Option<String>,
    pub eta: Option<String>,
}

pub fn parse_progress_line(line: &str) -> Option<ParsedProgress> {
    let rest = line.trim().strip_prefix("PERCH_PROG|")?;
    let parts: Vec<&str> = rest.split('|').collect();
    if parts.len() < 6 {
        return None;
    }
    let clean_opt = |s: &str| -> Option<String> {
        let t = s.trim();
        if t.is_empty() || t.eq_ignore_ascii_case("na") || t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("unknown") {
            None
        } else {
            Some(t.to_string())
        }
    };
    let downloaded = clean_opt(parts[0]).and_then(|s| s.parse::<u64>().ok());
    let total = clean_opt(parts[1])
        .and_then(|s| s.parse::<u64>().ok())
        .or_else(|| clean_opt(parts[2]).and_then(|s| s.parse::<u64>().ok()));
    let percent = clean_opt(parts[3])
        .and_then(|s| s.trim_end_matches('%').trim().parse::<f64>().ok())
        .or_else(|| match (downloaded, total) {
            (Some(d), Some(t)) if t > 0 => Some((d as f64 / t as f64 * 100.0).min(100.0)),
            _ => None,
        });
    let speed = clean_opt(parts[4]);
    let eta = clean_opt(parts[5]);
    Some(ParsedProgress {
        percent,
        downloaded,
        total,
        speed,
        eta,
    })
}

pub fn parse_output_file_line(line: &str) -> Option<String> {
    let path = line.trim().strip_prefix("PERCH_FILE|")?.trim();
    (!path.is_empty() && path != "NA").then(|| path.to_string())
}

fn sniff_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else {
        None
    }
}

async fn fetch_thumbnail_data_url(thumb_url: &str, referer: &str) -> Option<String> {
    let parsed = validate_http_url(thumb_url).ok()?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .ok()?;
    let resp = client
        .get(parsed)
        .header("Referer", referer)
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if resp.content_length().is_some_and(|len| len as usize > MAX_THUMBNAIL_BYTES) {
        return None;
    }
    let bytes = resp.bytes().await.ok()?;
    if bytes.len() > MAX_THUMBNAIL_BYTES {
        return None;
    }
    let mime = sniff_image_mime(&bytes)?;
    Some(format!("data:{mime};base64,{}", BASE64.encode(&bytes)))
}

fn extract_douyin_video_id(raw_url: &str) -> Option<String> {
    let bytes = raw_url.as_bytes();
    for marker in ["/video/", "/note/", "modal_id="] {
        if let Some(pos) = raw_url.find(marker) {
            let start = pos + marker.len();
            let id: String = bytes[start..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .map(|&b| b as char)
                .collect();
            if id.len() >= 10 {
                return Some(id);
            }
        }
    }
    None
}

fn is_douyin_url(url: &Url) -> bool {
    url.host_str()
        .map(|h| h.to_lowercase())
        .is_some_and(|h| h.contains("douyin.com") || h.contains("iesdouyin.com"))
}

/// 从抖音分享页 HTML 提取 `window._ROUTER_DATA` JSON，并兼容含 `/` 的键名（如 `video_(id)/page`）。
pub fn extract_douyin_router_item(html: &str) -> Option<Value> {
    let marker_idx = html.find("_ROUTER_DATA")?;
    let json_start = html[marker_idx..].find('{')? + marker_idx;
    let json_end = html[json_start..].find("</script>")? + json_start;
    let json_text = html[json_start..json_end].trim().trim_end_matches(';');
    let data: Value = serde_json::from_str(json_text).ok()?;
    let loader_data = data.get("loaderData")?.as_object()?;
    for val in loader_data.values() {
        if let Some(item) = val.pointer("/videoInfoRes/item_list/0") {
            return Some(item.clone());
        }
    }
    None
}

async fn parse_douyin_fallback(raw_url: &str) -> Option<VideoParseResult> {
    let parsed = Url::parse(raw_url).ok()?;
    if !is_douyin_url(&parsed) {
        return None;
    }
    let mobile_ua = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(12))
        .user_agent(mobile_ua)
        .build()
        .ok()?;
    let resp = client.get(raw_url).send().await.ok()?;
    let final_url = resp.url().to_string();
    let video_id = extract_douyin_video_id(&final_url).or_else(|| extract_douyin_video_id(raw_url))?;
    let share_url = format!("https://www.iesdouyin.com/share/video/{video_id}/");
    let html = client.get(&share_url).send().await.ok()?.text().await.ok()?;
    let item = extract_douyin_router_item(&html)?;
    let raw_play_url = item
        .pointer("/video/play_addr/url_list/0")
        .and_then(Value::as_str);
    let uri_vid = item
        .pointer("/video/play_addr/uri")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_string)
        .or_else(|| {
            raw_play_url
                .and_then(|u| Url::parse(u).ok())
                .and_then(|u| {
                    u.query_pairs()
                        .find(|(k, _)| k == "video_id")
                        .map(|(_, v)| v.to_string())
                })
        });
    let (hd_play_url, has_clean_ratios) = if let Some(vid) = uri_vid {
        (
            format!("https://aweme.snssdk.com/aweme/v1/play/?video_id={vid}&ratio=1080p&line=0"),
            true,
        )
    } else if let Some(raw) = raw_play_url {
        let cleaned = raw.replace("playwm", "play");
        if cleaned.contains("ratio=720p") {
            (cleaned.replace("ratio=720p", "ratio=1080p"), true)
        } else {
            (cleaned, false)
        }
    } else {
        return None;
    };
    let title = item
        .get("desc")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("抖音视频")
        .to_string();
    let uploader = item
        .pointer("/author/nickname")
        .and_then(Value::as_str)
        .map(str::to_string);
    let duration_sec = item
        .pointer("/video/duration")
        .and_then(Value::as_f64)
        .map(|ms| if ms > 1000.0 { ms / 1000.0 } else { ms });
    let thumb = item
        .pointer("/video/cover/url_list/0")
        .and_then(Value::as_str);
    let thumbnail_data_url = match thumb {
        Some(t) => fetch_thumbnail_data_url(t, "https://www.douyin.com/").await,
        None => None,
    };

    let mut formats = Vec::new();
    if has_clean_ratios {
        formats.push(VideoFormatOption {
            id: "direct".into(),
            label: "1080p 去水印 (MP4)".into(),
            detail: "抖音公开分享高清直链".into(),
            ext: "mp4".into(),
            height: Some(1080),
            filesize: None,
            audio_only: false,
        });
        formats.push(VideoFormatOption {
            id: "direct_default".into(),
            label: "原画无水印（原始画质）".into(),
            detail: "拉取未二次压缩源片（最高 4K HEVC）".into(),
            ext: "mp4".into(),
            height: None,
            filesize: None,
            audio_only: false,
        });
        formats.push(VideoFormatOption {
            id: "direct_720p".into(),
            label: "720p 去水印 (MP4)".into(),
            detail: "抖音公开分享标清直链".into(),
            ext: "mp4".into(),
            height: Some(720),
            filesize: None,
            audio_only: false,
        });
    } else {
        formats.push(VideoFormatOption {
            id: "direct".into(),
            label: "去水印原画 (MP4)".into(),
            detail: "抖音公开分享直链".into(),
            ext: "mp4".into(),
            height: None,
            filesize: None,
            audio_only: false,
        });
    }
    if resolve_ffmpeg().is_some() {
        formats.push(VideoFormatOption {
            id: "direct_mp3".into(),
            label: "仅提取音频 (MP3)".into(),
            detail: "通过本机 ffmpeg 提取音频".into(),
            ext: "mp3".into(),
            height: None,
            filesize: None,
            audio_only: true,
        });
    }

    Some(VideoParseResult {
        url: raw_url.to_string(),
        canonical_url: final_url,
        platform: "抖音".into(),
        title,
        uploader,
        duration_sec,
        thumbnail_data_url,
        formats,
        engine: "douyin_fallback".into(),
        direct_download_url: Some(hd_play_url),
    })
}

fn run_yt_dlp_json(
    bin: &Path,
    url: &str,
    cookie_browser: Option<&str>,
) -> Result<Value, String> {
    let mut cmd = Command::new(bin);
    cmd.args(["-J", "--no-playlist", "--no-warnings"]);
    if let Some(browser) = cookie_browser {
        cmd.args(["--cookies-from-browser", browser]);
    }
    cmd.args(["--", url])
        .env("PATH", build_child_path(bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| format!("无法启动 yt-dlp：{e}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut s) = stdout {
            use std::io::Read;
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut s) = stderr {
            use std::io::Read;
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(45);
    let status = loop {
        if let Ok(Some(st)) = child.try_wait() {
            break st;
        }
        if Instant::now() >= deadline {
            kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            return Err("解析超时，请检查网络连接或稍后重试".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    let out_text = out_handle.join().unwrap_or_default();
    let err_text = err_handle.join().unwrap_or_default();
    if !status.success() {
        let clean_err = err_text
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("解析失败");
        let hint = if clean_err.to_lowercase().contains("cookie")
            || clean_err.to_lowercase().contains("sign in")
            || clean_err.to_lowercase().contains("login")
            || clean_err.to_lowercase().contains("fresh cookies")
        {
            "（可尝试在上方选择已登录该网站的浏览器 Cookie）"
        } else {
            ""
        };
        return Err(format!("{clean_err}{hint}"));
    }
    serde_json::from_str::<Value>(&out_text).map_err(|e| format!("解析返回 JSON 无效：{e}"))
}

#[tauri::command]
pub async fn video_downloader_env() -> Result<VideoDownloaderEnv, String> {
    tokio::task::spawn_blocking(collect_env)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn video_downloader_install_engine(app: AppHandle) -> Result<VideoDownloaderEnv, String> {
    let download_url = if cfg!(target_os = "macos") {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"
    } else if cfg!(target_os = "windows") {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp"
    };
    let target = managed_yt_dlp_path();
    let dir = managed_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建内核目录：{e}"))?;
    let tmp = target.with_extension("part");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(180))
        .user_agent("Perch-VideoDownloader/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client
        .get(download_url)
        .send()
        .await
        .map_err(|e| format!("下载 yt-dlp 内核失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载 yt-dlp 内核失败：HTTP {}", resp.status()));
    }
    let total = resp.content_length();
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .map_err(|e| format!("创建临时文件失败：{e}"))?;
    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;
    let mut last_emit = Instant::now();

    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("下载内核中断：{e}")
        })?;
        file.write_all(&bytes).await.map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("写入内核失败：{e}")
        })?;
        downloaded += bytes.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            last_emit = Instant::now();
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: "__engine__".into(),
                    status: "downloading".into(),
                    percent: total.map(|t| (downloaded as f64 / t as f64 * 100.0).min(100.0)),
                    speed: None,
                    eta: None,
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total,
                    file_path: None,
                    message: Some("正在下载 yt-dlp 内核…".into()),
                },
            );
        }
    }
    file.flush().await.map_err(|e| e.to_string())?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&tmp).map_err(|e| e.to_string())?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&tmp, perms).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, &target).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("保存 yt-dlp 内核失败：{e}")
    })?;
    emit_progress(
        &app,
        VideoDownloadProgress {
            task_id: "__engine__".into(),
            status: "completed".into(),
            percent: Some(100.0),
            speed: None,
            eta: None,
            downloaded_bytes: Some(downloaded),
            total_bytes: total,
            file_path: Some(target.to_string_lossy().to_string()),
            message: Some("yt-dlp 内核已就绪".into()),
        },
    );
    tokio::task::spawn_blocking(collect_env)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn video_downloader_parse(
    url: String,
    cookies_browser: Option<String>,
) -> Result<VideoParseResult, String> {
    let parsed_url = validate_http_url(&url)?;
    let url_str = parsed_url.to_string();
    let cookie = sanitize_cookie_browser(cookies_browser.as_deref())?;

    if let Some(ext) = direct_media_ext(&parsed_url) {
        let fname = Path::new(parsed_url.path())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("媒体文件");
        let audio_only = matches!(ext.as_str(), "mp3" | "m4a" | "wav" | "flac" | "aac" | "ogg");
        return Ok(VideoParseResult {
            url: url_str.clone(),
            canonical_url: url_str.clone(),
            platform: detect_platform(&url_str),
            title: sanitize_filename(fname),
            uploader: None,
            duration_sec: None,
            thumbnail_data_url: None,
            formats: vec![VideoFormatOption {
                id: "direct".into(),
                label: format!("原始文件 ({})", ext.to_uppercase()),
                detail: "媒体直链流式下载".into(),
                ext,
                height: None,
                filesize: None,
                audio_only,
            }],
            engine: "direct".into(),
            direct_download_url: Some(url_str),
        });
    }

    // 抖音无 Cookie 时优先走公开分享页去水印解析，避免 yt-dlp 长时间等待后报 Cookie 错误。
    if is_douyin_url(&parsed_url) && cookie.is_none() {
        if let Some(fallback) = parse_douyin_fallback(&url_str).await {
            return Ok(fallback);
        }
    }

    if let Some((bin, _)) = resolve_yt_dlp() {
        let u = url_str.clone();
        let c = cookie.clone();
        let yt_result = tokio::task::spawn_blocking(move || run_yt_dlp_json(&bin, &u, c.as_deref()))
            .await
            .map_err(|e| e.to_string())?;
        match yt_result {
            Ok(json) => {
                let mut parsed = parse_yt_dlp_json(&url_str, &json);
                if let Some(thumb) = json.get("thumbnail").and_then(Value::as_str) {
                    parsed.thumbnail_data_url =
                        fetch_thumbnail_data_url(thumb, &parsed.canonical_url).await;
                }
                return Ok(parsed);
            }
            Err(err) => {
                if let Some(fallback) = parse_douyin_fallback(&url_str).await {
                    return Ok(fallback);
                }
                return Err(err);
            }
        }
    }

    if let Some(fallback) = parse_douyin_fallback(&url_str).await {
        return Ok(fallback);
    }

    Err("未检测到 yt-dlp 解析内核，请先点击上方「一键安装内核」".into())
}

async fn run_direct_download(
    app: AppHandle,
    req: VideoDownloadRequest,
    direct_url: String,
    handle: ActiveDownload,
) {
    let effective_url = match req.format_id.as_str() {
        "direct_720p" => direct_url.replace("ratio=1080p", "ratio=720p"),
        "direct_default" => direct_url.replace("ratio=1080p", "ratio=default"),
        _ => direct_url,
    };
    let parsed_url = match validate_http_url(&effective_url) {
        Ok(u) => u,
        Err(e) => {
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: None,
                    message: Some(e),
                },
            );
            return;
        }
    };
    let save_dir = PathBuf::from(&req.save_dir);
    if let Err(e) = std::fs::create_dir_all(&save_dir) {
        emit_progress(
            &app,
            VideoDownloadProgress {
                task_id: req.task_id,
                status: "failed".into(),
                percent: None,
                speed: None,
                eta: None,
                downloaded_bytes: None,
                total_bytes: None,
                file_path: None,
                message: Some(format!("无法创建保存目录：{e}")),
            },
        );
        return;
    }
    let want_mp3 = req.format_id == "direct_mp3";
    let delogo_cfg = req.delogo.clone().filter(|d| d.enabled);
    let src_ext = direct_media_ext(&parsed_url).unwrap_or_else(|| "mp4".into());
    let final_ext = if want_mp3 { "mp3".to_string() } else { src_ext.clone() };
    let base = sanitize_filename(req.title.as_deref().unwrap_or("video"));
    let mut target = save_dir.join(format!("{base}.{final_ext}"));
    let mut idx = 1usize;
    while target.exists() && idx < 1000 {
        target = save_dir.join(format!("{base} ({idx}).{final_ext}"));
        idx += 1;
    }
    let want_delogo =
        !want_mp3 && delogo_cfg.is_some() && !is_audio_only_download(&req.format_id, Some(&target));
    let tmp = if want_mp3 || want_delogo {
        target.with_extension(format!("{src_ext}.part"))
    } else {
        target.with_extension(format!("{final_ext}.part"))
    };

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(600))
        .user_agent("Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: None,
                    message: Some(e.to_string()),
                },
            );
            return;
        }
    };
    let resp = match client.get(parsed_url).send().await {
        Ok(r) if r.status().is_success() => r,
        Ok(r) => {
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: None,
                    message: Some(format!("下载失败：HTTP {}", r.status())),
                },
            );
            return;
        }
        Err(e) => {
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: None,
                    message: Some(format!("下载失败：{e}")),
                },
            );
            return;
        }
    };
    let total = resp.content_length();
    let mut file = match tokio::fs::File::create(&tmp).await {
        Ok(f) => f,
        Err(e) => {
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: total,
                    file_path: None,
                    message: Some(format!("无法创建文件：{e}")),
                },
            );
            return;
        }
    };

    let mut stream = resp.bytes_stream();
    let mut downloaded = 0u64;
    let started = Instant::now();
    let mut last_emit = Instant::now();

    while let Some(chunk) = stream.next().await {
        if handle.cancelled.load(Ordering::SeqCst) {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "cancelled".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total,
                    file_path: None,
                    message: Some("已取消下载".into()),
                },
            );
            return;
        }
        let bytes = match chunk {
            Ok(b) => b,
            Err(e) => {
                drop(file);
                let _ = std::fs::remove_file(&tmp);
                emit_progress(
                    &app,
                    VideoDownloadProgress {
                        task_id: req.task_id,
                        status: "failed".into(),
                        percent: None,
                        speed: None,
                        eta: None,
                        downloaded_bytes: Some(downloaded),
                        total_bytes: total,
                        file_path: None,
                        message: Some(format!("下载中断：{e}")),
                    },
                );
                return;
            }
        };
        if let Err(e) = file.write_all(&bytes).await {
            drop(file);
            let _ = std::fs::remove_file(&tmp);
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total,
                    file_path: None,
                    message: Some(format!("写入文件失败：{e}")),
                },
            );
            return;
        }
        downloaded += bytes.len() as u64;
        if last_emit.elapsed() >= Duration::from_millis(120) {
            last_emit = Instant::now();
            let elapsed = started.elapsed().as_secs_f64().max(0.05);
            let bps = downloaded as f64 / elapsed;
            let eta = total.and_then(|t| {
                if t > downloaded && bps > 1.0 {
                    Some(format!("{}s", ((t - downloaded) as f64 / bps).ceil() as u64))
                } else {
                    None
                }
            });
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id.clone(),
                    status: "downloading".into(),
                    percent: total.map(|t| (downloaded as f64 / t as f64 * 100.0).min(100.0)),
                    speed: Some(format!("{}/s", format_bytes_short(bps as u64))),
                    eta,
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total,
                    file_path: None,
                    message: None,
                },
            );
        }
    }
    let _ = file.flush().await;
    drop(file);
    if want_mp3 {
        let Some(ffmpeg_bin) = resolve_ffmpeg() else {
            let _ = std::fs::remove_file(&tmp);
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total,
                    file_path: None,
                    message: Some("未检测到 ffmpeg，无法转换为 MP3".into()),
                },
            );
            return;
        };
        emit_progress(
            &app,
            VideoDownloadProgress {
                task_id: req.task_id.clone(),
                status: "merging".into(),
                percent: Some(99.0),
                speed: None,
                eta: None,
                downloaded_bytes: Some(downloaded),
                total_bytes: total.or(Some(downloaded)),
                file_path: None,
                message: Some("正在提取 MP3 音频…".into()),
            },
        );
        let mut cmd = Command::new(&ffmpeg_bin);
        cmd.args([
            "-y",
            "-i",
            &tmp.to_string_lossy(),
            "-vn",
            "-acodec",
            "libmp3lame",
            "-q:a",
            "0",
            &target.to_string_lossy(),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        configure_process_group(&mut cmd);
        let status = cmd.status();
        let _ = std::fs::remove_file(&tmp);
        if !status.is_ok_and(|s| s.success()) {
            let _ = std::fs::remove_file(&target);
            emit_progress(
                &app,
                VideoDownloadProgress {
                    task_id: req.task_id,
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: Some(downloaded),
                    total_bytes: total,
                    file_path: None,
                    message: Some("ffmpeg 提取音频失败".into()),
                },
            );
            return;
        }
    } else if want_delogo {
        let cfg = delogo_cfg.expect("checked above");
        let (final_target, delogo_tmp) = delogo_target_paths(&target);
        let app_d = app.clone();
        let tid_d = req.task_id.clone();
        let in_path = tmp.clone();
        let out_path = delogo_tmp.clone();
        let handle_d = handle.clone();
        let res = tokio::task::spawn_blocking(move || {
            run_ffmpeg_delogo(&app_d, &tid_d, &in_path, &out_path, &cfg, &handle_d)
        })
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r);
        let _ = std::fs::remove_file(&tmp);
        match res {
            Ok(DelogoOutcome::Cancelled) => {
                let _ = std::fs::remove_file(&delogo_tmp);
                emit_progress(
                    &app,
                    VideoDownloadProgress {
                        task_id: req.task_id,
                        status: "cancelled".into(),
                        percent: None,
                        speed: None,
                        eta: None,
                        downloaded_bytes: Some(downloaded),
                        total_bytes: total,
                        file_path: None,
                        message: Some("已取消下载".into()),
                    },
                );
                return;
            }
            Ok(DelogoOutcome::Completed) => {
                if let Err(e) = replace_file(&delogo_tmp, &final_target) {
                    let _ = std::fs::remove_file(&delogo_tmp);
                    emit_progress(
                        &app,
                        VideoDownloadProgress {
                            task_id: req.task_id,
                            status: "failed".into(),
                            percent: None,
                            speed: None,
                            eta: None,
                            downloaded_bytes: Some(downloaded),
                            total_bytes: total,
                            file_path: None,
                            message: Some(e),
                        },
                    );
                    return;
                }
                target = final_target;
            }
            Err(e) => {
                let _ = std::fs::remove_file(&delogo_tmp);
                emit_progress(
                    &app,
                    VideoDownloadProgress {
                        task_id: req.task_id,
                        status: "failed".into(),
                        percent: None,
                        speed: None,
                        eta: None,
                        downloaded_bytes: Some(downloaded),
                        total_bytes: total,
                        file_path: None,
                        message: Some(e),
                    },
                );
                return;
            }
        }
    } else if let Err(e) = std::fs::rename(&tmp, &target) {
        let _ = std::fs::remove_file(&tmp);
        emit_progress(
            &app,
            VideoDownloadProgress {
                task_id: req.task_id,
                status: "failed".into(),
                percent: None,
                speed: None,
                eta: None,
                downloaded_bytes: Some(downloaded),
                total_bytes: total,
                file_path: None,
                message: Some(format!("保存文件失败：{e}")),
            },
        );
        return;
    }
    emit_progress(
        &app,
        VideoDownloadProgress {
            task_id: req.task_id,
            status: "completed".into(),
            percent: Some(100.0),
            speed: None,
            eta: None,
            downloaded_bytes: Some(downloaded),
            total_bytes: total.or(Some(downloaded)),
            file_path: Some(target.to_string_lossy().to_string()),
            message: Some("下载完成".into()),
        },
    );
}

#[tauri::command]
pub async fn video_downloader_start(
    app: AppHandle,
    state: State<'_, VideoDownloaderManager>,
    request: VideoDownloadRequest,
) -> Result<(), String> {
    let parsed_url = validate_http_url(&request.url)?;
    let cookie = sanitize_cookie_browser(request.cookies_browser.as_deref())?;
    let save_dir = if request.save_dir.trim().is_empty() {
        default_save_dir()
    } else {
        PathBuf::from(request.save_dir.trim())
    };
    std::fs::create_dir_all(&save_dir).map_err(|e| format!("无法创建保存目录：{e}"))?;

    let mut req = request;
    req.url = parsed_url.to_string();
    req.save_dir = save_dir.to_string_lossy().to_string();

    if req.delogo.as_ref().is_some_and(|d| d.enabled)
        && !is_audio_only_download(&req.format_id, None)
        && resolve_ffmpeg().is_none()
    {
        return Err("未检测到 ffmpeg，无法执行去角标水印后处理".into());
    }

    let handle = state.register(&req.task_id);
    emit_progress(
        &app,
        VideoDownloadProgress {
            task_id: req.task_id.clone(),
            status: "starting".into(),
            percent: Some(0.0),
            speed: None,
            eta: None,
            downloaded_bytes: None,
            total_bytes: None,
            file_path: None,
            message: Some("正在准备下载…".into()),
        },
    );

    if let Some(direct_url) = req.direct_download_url.clone().filter(|s| !s.is_empty()) {
        if req.format_id.starts_with("direct") || resolve_yt_dlp().is_none() {
            let app_bg = app.clone();
            let tid = req.task_id.clone();
            tauri::async_runtime::spawn(async move {
                run_direct_download(app_bg.clone(), req, direct_url, handle).await;
                use tauri::Manager;
                app_bg.state::<VideoDownloaderManager>().finish(&tid);
            });
            return Ok(());
        }
    }

    let (yt_bin, _) = resolve_yt_dlp()
        .ok_or_else(|| "未检测到 yt-dlp 解析内核，请先点击「一键安装内核」".to_string())?;
    let ffmpeg = resolve_ffmpeg();
    let app_bg = app.clone();
    let tid = req.task_id.clone();

    std::thread::spawn(move || {
        use tauri::Manager;
        let mut cmd = Command::new(&yt_bin);
        cmd.args([
            "--no-playlist",
            "--newline",
            "--no-colors",
            "--no-warnings",
            "--progress-template",
            "download:PERCH_PROG|%(progress.downloaded_bytes)s|%(progress.total_bytes)s|%(progress.total_bytes_estimate)s|%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s",
            "--print",
            "after_move:PERCH_FILE|%(filepath)s",
            "-P",
            &req.save_dir,
            "-o",
            "%(title).120B [%(id)s].%(ext)s",
        ]);
        if let Some(ff) = &ffmpeg {
            if let Some(parent) = ff.parent() {
                cmd.arg("--ffmpeg-location").arg(parent);
            }
        }
        if let Some(browser) = &cookie {
            cmd.args(["--cookies-from-browser", browser]);
        }
        if req.download_cover {
            cmd.args(["--write-thumbnail", "--convert-thumbnails", "jpg"]);
        }
        match req.format_id.as_str() {
            "audio_mp3" => {
                cmd.args(["-x", "--audio-format", "mp3", "--audio-quality", "0"]);
            }
            "audio_best" => {
                cmd.args(["-f", "bestaudio/best", "-x", "--audio-format", "m4a"]);
            }
            "best" | "" => {
                if ffmpeg.is_some() {
                    cmd.args([
                        "-f",
                        "bestvideo+bestaudio/best",
                        "--merge-output-format",
                        "mp4",
                    ]);
                } else {
                    cmd.args(["-f", "best[ext=mp4]/best"]);
                }
            }
            selector => {
                cmd.args(["-f", selector]);
                if ffmpeg.is_some() {
                    cmd.args(["--merge-output-format", "mp4"]);
                }
            }
        }
        cmd.args(["--", &req.url])
            .env("PATH", build_child_path(&yt_bin))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_process_group(&mut cmd);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                emit_progress(
                    &app_bg,
                    VideoDownloadProgress {
                        task_id: tid.clone(),
                        status: "failed".into(),
                        percent: None,
                        speed: None,
                        eta: None,
                        downloaded_bytes: None,
                        total_bytes: None,
                        file_path: None,
                        message: Some(format!("无法启动下载：{e}")),
                    },
                );
                app_bg.state::<VideoDownloaderManager>().finish(&tid);
                return;
            }
        };
        let pid = child.id();
        handle.pid.store(pid, Ordering::SeqCst);

        let final_path = Arc::new(Mutex::new(None::<String>));
        let last_err = Arc::new(Mutex::new(String::new()));

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let fp_out = final_path.clone();
        let app_out = app_bg.clone();
        let tid_out = tid.clone();
        let out_thread = std::thread::spawn(move || {
            let Some(out) = stdout else { return };
            let mut last_emit = Instant::now() - Duration::from_secs(1);
            for line in BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(fp) = parse_output_file_line(&line) {
                    if let Ok(mut slot) = fp_out.lock() {
                        *slot = Some(fp);
                    }
                    continue;
                }
                if let Some(prog) = parse_progress_line(&line) {
                    if last_emit.elapsed() >= Duration::from_millis(100)
                        || prog.percent.is_some_and(|p| p >= 100.0)
                    {
                        last_emit = Instant::now();
                        emit_progress(
                            &app_out,
                            VideoDownloadProgress {
                                task_id: tid_out.clone(),
                                status: "downloading".into(),
                                percent: prog.percent,
                                speed: prog.speed,
                                eta: prog.eta,
                                downloaded_bytes: prog.downloaded,
                                total_bytes: prog.total,
                                file_path: None,
                                message: None,
                            },
                        );
                    }
                    continue;
                }
                if line.contains("[Merger]")
                    || line.contains("[ExtractAudio]")
                    || line.contains("[VideoConvertor]")
                    || line.contains("[ThumbnailsConvertor]")
                {
                    emit_progress(
                        &app_out,
                        VideoDownloadProgress {
                            task_id: tid_out.clone(),
                            status: "merging".into(),
                            percent: Some(99.0),
                            speed: None,
                            eta: None,
                            downloaded_bytes: None,
                            total_bytes: None,
                            file_path: None,
                            message: Some("正在合并音视频 / 处理文件…".into()),
                        },
                    );
                }
            }
        });

        let err_slot = last_err.clone();
        let err_thread = std::thread::spawn(move || {
            let Some(err) = stderr else { return };
            for line in BufReader::new(err).lines().map_while(Result::ok) {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    if let Ok(mut slot) = err_slot.lock() {
                        *slot = trimmed.to_string();
                    }
                }
            }
        });

        let exit_status = child.wait();
        let _ = out_thread.join();
        let _ = err_thread.join();

        if handle.cancelled.load(Ordering::SeqCst) {
            emit_progress(
                &app_bg,
                VideoDownloadProgress {
                    task_id: tid.clone(),
                    status: "cancelled".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: None,
                    message: Some("已取消下载".into()),
                },
            );
        } else if exit_status.is_ok_and(|s| s.success()) {
            let mut fp = final_path.lock().ok().and_then(|s| s.clone());
            if let (Some(src_str), Some(cfg)) =
                (fp.clone(), req.delogo.clone().filter(|d| d.enabled))
            {
                let src_path = PathBuf::from(&src_str);
                if src_path.is_file() && !is_audio_only_download(&req.format_id, Some(&src_path)) {
                    let (final_target, delogo_tmp) = delogo_target_paths(&src_path);
                    match run_ffmpeg_delogo(
                        &app_bg,
                        &tid,
                        &src_path,
                        &delogo_tmp,
                        &cfg,
                        &handle,
                    ) {
                        Ok(DelogoOutcome::Cancelled) => {
                            let _ = std::fs::remove_file(&delogo_tmp);
                            emit_progress(
                                &app_bg,
                                VideoDownloadProgress {
                                    task_id: tid.clone(),
                                    status: "cancelled".into(),
                                    percent: None,
                                    speed: None,
                                    eta: None,
                                    downloaded_bytes: None,
                                    total_bytes: None,
                                    file_path: None,
                                    message: Some("已取消下载".into()),
                                },
                            );
                            app_bg.state::<VideoDownloaderManager>().finish(&tid);
                            return;
                        }
                        Ok(DelogoOutcome::Completed) => {
                            if let Err(e) = replace_file(&delogo_tmp, &final_target) {
                                let _ = std::fs::remove_file(&delogo_tmp);
                                emit_progress(
                                    &app_bg,
                                    VideoDownloadProgress {
                                        task_id: tid.clone(),
                                        status: "failed".into(),
                                        percent: None,
                                        speed: None,
                                        eta: None,
                                        downloaded_bytes: None,
                                        total_bytes: None,
                                        file_path: None,
                                        message: Some(e),
                                    },
                                );
                                app_bg.state::<VideoDownloaderManager>().finish(&tid);
                                return;
                            }
                            if final_target != src_path {
                                let _ = std::fs::remove_file(&src_path);
                            }
                            fp = Some(final_target.to_string_lossy().to_string());
                        }
                        Err(e) => {
                            let _ = std::fs::remove_file(&delogo_tmp);
                            emit_progress(
                                &app_bg,
                                VideoDownloadProgress {
                                    task_id: tid.clone(),
                                    status: "failed".into(),
                                    percent: None,
                                    speed: None,
                                    eta: None,
                                    downloaded_bytes: None,
                                    total_bytes: None,
                                    file_path: None,
                                    message: Some(e),
                                },
                            );
                            app_bg.state::<VideoDownloaderManager>().finish(&tid);
                            return;
                        }
                    }
                }
            }
            emit_progress(
                &app_bg,
                VideoDownloadProgress {
                    task_id: tid.clone(),
                    status: "completed".into(),
                    percent: Some(100.0),
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: fp,
                    message: Some("下载完成".into()),
                },
            );
        } else {
            let err_msg = last_err
                .lock()
                .ok()
                .map(|s| s.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "下载失败，请检查链接或重试".into());
            emit_progress(
                &app_bg,
                VideoDownloadProgress {
                    task_id: tid.clone(),
                    status: "failed".into(),
                    percent: None,
                    speed: None,
                    eta: None,
                    downloaded_bytes: None,
                    total_bytes: None,
                    file_path: None,
                    message: Some(err_msg),
                },
            );
        }
        app_bg.state::<VideoDownloaderManager>().finish(&tid);
    });

    Ok(())
}

#[tauri::command]
pub fn video_downloader_cancel(
    state: State<'_, VideoDownloaderManager>,
    task_id: String,
) -> bool {
    state.cancel(&task_id)
}

fn resolve_preview_stream_url(
    url: &str,
    cookie_browser: Option<&str>,
) -> Result<String, String> {
    let (yt_bin, _) = resolve_yt_dlp()
        .ok_or_else(|| "未检测到 yt-dlp 内核，无法读取在线预览帧".to_string())?;
    let mut cmd = Command::new(&yt_bin);
    cmd.args([
        "-g",
        "--no-playlist",
        "--no-warnings",
        "-f",
        "best[ext=mp4]/bestvideo[ext=mp4]/best",
    ]);
    if let Some(browser) = cookie_browser {
        cmd.args(["--cookies-from-browser", browser]);
    }
    cmd.args(["--", url])
        .env("PATH", build_child_path(&yt_bin))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 yt-dlp 获取预览流：{e}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut s) = stdout {
            use std::io::Read;
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut s) = stderr {
            use std::io::Read;
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(12);
    let status = loop {
        if let Ok(Some(st)) = child.try_wait() {
            break st;
        }
        if Instant::now() >= deadline {
            kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            return Err("获取视频预览流超时，请稍后重试".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };

    let out_text = out_handle.join().unwrap_or_default();
    let err_text = err_handle.join().unwrap_or_default();
    if !status.success() {
        let msg = err_text
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("无法获取视频预览流");
        return Err(msg.to_string());
    }
    let first_url = out_text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| "未返回可用的预览流地址".to_string())?;
    let parsed = validate_http_url(first_url)?;
    Ok(parsed.to_string())
}

const MAX_PREVIEW_FRAME_BYTES: usize = 2 * 1024 * 1024;
const DOUYIN_MOBILE_UA: &str =
    "Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.5 Mobile/15E148 Safari/604.1";

fn capture_ffmpeg_frame(
    ffmpeg_bin: &Path,
    input_arg: &str,
    user_agent: Option<&str>,
    ts_sec: f64,
) -> Result<Vec<u8>, String> {
    let ts_arg = format!("{:.2}", ts_sec.max(0.0));
    let mut cmd = Command::new(ffmpeg_bin);
    cmd.args(["-v", "error", "-ss", &ts_arg]);
    if let Some(ua) = user_agent {
        cmd.args(["-user_agent", ua]);
    }
    cmd.args([
        "-i",
        input_arg,
        "-frames:v",
        "1",
        "-vf",
        "scale='min(1280,iw)':-2",
        "-q:v",
        "4",
        "-f",
        "image2pipe",
        "-vcodec",
        "mjpeg",
        "pipe:1",
    ])
    .env("PATH", build_child_path(ffmpeg_bin))
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    configure_process_group(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|e| format!("无法启动 ffmpeg 截取预览帧：{e}"))?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_handle = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(s) = stdout {
            use std::io::Read;
            let _ = s
                .take((MAX_PREVIEW_FRAME_BYTES + 1) as u64)
                .read_to_end(&mut buf);
        }
        buf
    });
    let err_handle = std::thread::spawn(move || {
        let mut buf = String::new();
        if let Some(mut s) = stderr {
            use std::io::Read;
            let _ = s.read_to_string(&mut buf);
        }
        buf
    });

    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Ok(Some(st)) = child.try_wait() {
            break st;
        }
        if Instant::now() >= deadline {
            kill_process_group(pid);
            let _ = child.kill();
            let _ = child.wait();
            return Err("截取视频预览帧超时".into());
        }
        std::thread::sleep(Duration::from_millis(40));
    };

    let bytes = out_handle.join().unwrap_or_default();
    let err_text = err_handle.join().unwrap_or_default();
    if !status.success() {
        let msg = err_text
            .lines()
            .rev()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("ffmpeg 截取预览帧失败");
        return Err(msg.to_string());
    }
    if bytes.is_empty() {
        return Err("未能从该时间点截取到画面帧".into());
    }
    if bytes.len() > MAX_PREVIEW_FRAME_BYTES {
        return Err("预览帧体积超出限制".into());
    }
    if !bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Err("预览帧格式无效".into());
    }
    Ok(bytes)
}

#[tauri::command]
pub async fn video_downloader_preview_frame(
    request: VideoPreviewFrameRequest,
) -> Result<VideoPreviewFrameResult, String> {
    tokio::task::spawn_blocking(move || {
        let ffmpeg_bin =
            resolve_ffmpeg().ok_or_else(|| "未检测到 ffmpeg，无法截取视频画面帧".to_string())?;
        let ts = if request.timestamp_sec.is_finite() && request.timestamp_sec >= 0.0 {
            request.timestamp_sec
        } else {
            0.0
        };
        let cookie = sanitize_cookie_browser(request.cookies_browser.as_deref())?;

        let (input_arg, user_agent): (String, Option<&'static str>) = if let Some(lp) =
            request.local_path.as_deref().map(str::trim).filter(|s| !s.is_empty())
        {
            if Path::new(lp).is_file() {
                (lp.to_string(), None)
            } else if let Some(du) = request
                .direct_url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let parsed = validate_http_url(du)?;
                let ua = is_douyin_url(&parsed).then_some(DOUYIN_MOBILE_UA);
                (parsed.to_string(), ua)
            } else if let Some(u) = request
                .url
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                let stream_url = resolve_preview_stream_url(u, cookie.as_deref())?;
                let parsed = validate_http_url(&stream_url)?;
                let ua = is_douyin_url(&parsed).then_some(DOUYIN_MOBILE_UA);
                (parsed.to_string(), ua)
            } else {
                return Err("缺少可用的视频来源，请重新解析链接".into());
            }
        } else if let Some(du) = request
            .direct_url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let parsed = validate_http_url(du)?;
            let ua = is_douyin_url(&parsed).then_some(DOUYIN_MOBILE_UA);
            (parsed.to_string(), ua)
        } else if let Some(u) = request
            .url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let stream_url = resolve_preview_stream_url(u, cookie.as_deref())?;
            let parsed = validate_http_url(&stream_url)?;
            let ua = is_douyin_url(&parsed).then_some(DOUYIN_MOBILE_UA);
            (parsed.to_string(), ua)
        } else {
            return Err("缺少可用的视频来源，请重新解析链接".into());
        };

        let (bytes, used_ts) = match capture_ffmpeg_frame(&ffmpeg_bin, &input_arg, user_agent, ts) {
            Ok(b) => (b, ts),
            Err(_) if ts > 0.0 => {
                let b = capture_ffmpeg_frame(&ffmpeg_bin, &input_arg, user_agent, 0.0)?;
                (b, 0.0)
            }
            Err(e) => return Err(e),
        };

        Ok(VideoPreviewFrameResult {
            data_url: format!("data:image/jpeg;base64,{}", BASE64.encode(&bytes)),
            timestamp_sec: used_ts,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub fn video_downloader_open_path(path: String, reveal: bool) -> Result<(), String> {
    let target = Path::new(&path);
    if !target.exists() {
        return Err("文件或目录不存在，可能已被移动或删除".into());
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        if reveal && target.is_file() {
            cmd.arg("-R");
        }
        cmd.arg(target)
            .spawn()
            .map_err(|e| format!("无法打开：{e}"))?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        if reveal && target.is_file() {
            Command::new("explorer")
                .arg(format!("/select,{}", target.display()))
                .spawn()
                .map_err(|e| format!("无法打开：{e}"))?;
        } else {
            Command::new("explorer")
                .arg(target)
                .spawn()
                .map_err(|e| format!("无法打开：{e}"))?;
        }
        Ok(())
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let open_target = if reveal && target.is_file() {
            target.parent().unwrap_or(target)
        } else {
            target
        };
        Command::new("xdg-open")
            .arg(open_target)
            .spawn()
            .map_err(|e| format!("无法打开：{e}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_http_url_and_detects_platforms() {
        assert!(validate_http_url("https://v.douyin.com/abc/").is_ok());
        assert!(validate_http_url("http://example.com/a.mp4").is_ok());
        assert!(validate_http_url("file:///etc/passwd").is_err());
        assert!(validate_http_url("javascript:alert(1)").is_err());

        assert_eq!(detect_platform("https://v.douyin.com/i123/"), "抖音");
        assert_eq!(detect_platform("https://www.bilibili.com/video/BV1xx"), "B站");
        assert_eq!(detect_platform("https://b23.tv/abc"), "B站");
        assert_eq!(detect_platform("https://xhslink.com/abc"), "小红书");
        assert_eq!(detect_platform("https://youtu.be/dQw4w9WgXcQ"), "YouTube");
        assert_eq!(detect_platform("https://x.com/user/status/1"), "X");
    }

    #[test]
    fn parses_yt_dlp_json_formats_and_progress_lines() {
        let sample = json!({
            "title": "示例视频标题",
            "uploader": "测试作者",
            "duration": 125.4,
            "extractor_key": "BiliBili",
            "webpage_url": "https://www.bilibili.com/video/BV1xx",
            "formats": [
                { "format_id": "a1", "vcodec": "none", "acodec": "mp4a", "filesize": 2_000_000 },
                { "format_id": "v720", "vcodec": "avc1", "acodec": "none", "height": 720, "filesize": 12_000_000 },
                { "format_id": "v1080", "vcodec": "avc1", "acodec": "none", "height": 1080, "filesize": 30_000_000 }
            ]
        });
        let parsed = parse_yt_dlp_json("https://b23.tv/xyz", &sample);
        assert_eq!(parsed.platform, "B站");
        assert_eq!(parsed.title, "示例视频标题");
        assert_eq!(parsed.uploader.as_deref(), Some("测试作者"));
        assert_eq!(parsed.formats[0].id, "best");
        assert!(parsed.formats.iter().any(|f| f.height == Some(1080)));
        assert!(parsed.formats.iter().any(|f| f.height == Some(720)));
        assert!(parsed.formats.iter().any(|f| f.id == "audio_mp3" && f.audio_only));

        let prog = parse_progress_line("PERCH_PROG|524288|1048576|NA| 50.0%|2.1MiB/s|00:01").unwrap();
        assert_eq!(prog.percent, Some(50.0));
        assert_eq!(prog.downloaded, Some(524288));
        assert_eq!(prog.total, Some(1048576));
        assert_eq!(prog.speed.as_deref(), Some("2.1MiB/s"));
        assert_eq!(prog.eta.as_deref(), Some("00:01"));

        assert_eq!(
            parse_output_file_line("PERCH_FILE|/Users/demo/Downloads/Perch/a.mp4").as_deref(),
            Some("/Users/demo/Downloads/Perch/a.mp4")
        );
        assert_eq!(sanitize_filename("a/b:c*d?"), "a_b_c_d_");
    }

    #[test]
    fn extracts_douyin_item_when_loader_key_contains_slash() {
        let html = r#"<script>window._ROUTER_DATA = {"loaderData":{"video_layout":{},"video_(id)/page":{"videoInfoRes":{"item_list":[{"desc":"陵水分界洲","author":{"nickname":"日落邮递员"},"video":{"play_addr":{"url_list":["https://aweme.snssdk.com/aweme/v1/playwm/?ratio=720p&video_id=123"]}}}]}}}}</script>"#;
        let item = extract_douyin_router_item(html).expect("douyin item");
        assert_eq!(item.get("desc").and_then(Value::as_str), Some("陵水分界洲"));
        assert_eq!(
            item.pointer("/author/nickname").and_then(Value::as_str),
            Some("日落邮递员")
        );
    }

    #[test]
    fn computes_clamped_delogo_rect_safely() {
        let default_br = VideoDelogoConfig {
            enabled: true,
            preset: "bottom_right".into(),
            mode: "smart".into(),
            x_pct: 82.0,
            y_pct: 84.0,
            w_pct: 16.0,
            h_pct: 14.0,
        };
        let (x, y, w, h) = compute_delogo_rect(1920, 1080, &default_br).expect("1080p rect");
        assert_eq!((x, y, w, h), (1574, 907, 307, 151));
        assert!(x + w <= 1918 && y + h <= 1078);
        // 实测 @日落邮递员 区域在 1920x1080 约为 x=1728..1851, y=927..949
        assert!(x <= 1728 && x + w >= 1851 && y <= 927 && y + h >= 949);

        let (px, py, pw, ph) = compute_delogo_rect(1080, 1920, &default_br).expect("portrait rect");
        assert!(px >= 2 && py >= 2 && px + pw <= 1078 && py + ph <= 1918);

        let extreme = VideoDelogoConfig {
            enabled: true,
            preset: "custom".into(),
            mode: "soft".into(),
            x_pct: -10.0,
            y_pct: 99.5,
            w_pct: 120.0,
            h_pct: 0.1,
        };
        let (ex, ey, ew, eh) = compute_delogo_rect(1280, 720, &extreme).expect("clamped rect");
        assert!(ex >= 2 && ey >= 2 && ew >= 2 && eh >= 2);
        assert!(ex + ew <= 1278 && ey + eh <= 718);

        assert!(compute_delogo_rect(6, 6, &default_br).is_err());
        assert_eq!(
            parse_wxh_from_ffmpeg_stderr("  Stream #0:0: Video: h264, yuv420p, 1920x1080 [SAR 1:1], 30 fps"),
            Some((1920, 1080))
        );
        assert!(is_audio_only_download("direct_mp3", None));
        assert!(is_audio_only_download("best", Some(Path::new("a.m4a"))));
        assert!(!is_audio_only_download("direct", Some(Path::new("a.mp4"))));
    }

    #[test]
    fn builds_smart_stroke_mask_and_rejects_moving_background() {
        let rw = 80usize;
        let rh = 40usize;
        let mut frames = Vec::new();
        for fi in 0..8usize {
            let mut img = vec![100u8; rw * rh];
            // 移动背景条纹
            let stripe_x = (fi * 10) % rw;
            for y in 0..rh {
                for dx in 0..4 {
                    img[y * rw + (stripe_x + dx) % rw] = 160;
                }
            }
            // 静止亮色文字条（面积 >= 8）
            for y in 16..20 {
                for x in 30..48 {
                    img[y * rw + x] = 235;
                }
            }
            // 孤立 1px 噪点
            img[5 * rw + 5] = 250;
            frames.push(img);
        }
        let mask = build_smart_roi_mask(&frames, rw, rh).expect("smart mask");
        assert_eq!(mask[18 * rw + 38], 255); // 命中静止文字
        assert_eq!(mask[5 * rw + 5], 0); // 过滤孤立噪点
        let hit_ratio = mask.iter().filter(|&&v| v > 0).count() as f64 / (rw * rh) as f64;
        assert!(hit_ratio < 0.20, "unexpected hit_ratio={hit_ratio}");

        // 圆角柔化掩码应剔除四个最外角
        let soft = build_soft_roi_mask(60, 40);
        assert_eq!(soft[0], 0);
        assert_eq!(soft[20 * 60 + 30], 255);

        // FFmpeg 路径转义
        assert_eq!(
            escape_ffmpeg_filter_path(Path::new(r"C:\tmp\a:b'c[1].png")),
            r"C\:/tmp/a\:b\'c\[1\].png"
        );
    }
}
