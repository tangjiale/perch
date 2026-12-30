use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock};
use tauri::{AppHandle, Emitter, Manager};

pub const RECORDING_HUD_LABEL: &str = "recording-hud";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingNotchState {
    pub active: bool,
    pub elapsed_sec: u64,
    pub level: f32,
    pub mark_count: u32,
    pub realtime_mode: bool,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub subtitle: String,
}

impl Default for MeetingNotchState {
    fn default() -> Self {
        Self {
            active: false,
            elapsed_sec: 0,
            level: 0.0,
            mark_count: 0,
            realtime_mode: true,
            title: "会议录音".into(),
            subtitle: "后台持续录音中".into(),
        }
    }
}

#[derive(Default)]
struct HudRuntime {
    state: MeetingNotchState,
    #[cfg(not(target_os = "macos"))]
    window_visible: bool,
    #[cfg(not(target_os = "macos"))]
    window_minimized: bool,
    #[cfg(not(target_os = "macos"))]
    window_focused: bool,
    #[cfg(not(target_os = "macos"))]
    expanded: bool,
}

static HUD_RUNTIME: OnceLock<Mutex<HudRuntime>> = OnceLock::new();

fn runtime() -> &'static Mutex<HudRuntime> {
    HUD_RUNTIME.get_or_init(|| {
        Mutex::new(HudRuntime {
            state: MeetingNotchState::default(),
            #[cfg(not(target_os = "macos"))]
            window_visible: true,
            #[cfg(not(target_os = "macos"))]
            window_minimized: false,
            #[cfg(not(target_os = "macos"))]
            window_focused: true,
            #[cfg(not(target_os = "macos"))]
            expanded: false,
        })
    })
}

fn normalized_state(state: &MeetingNotchState) -> MeetingNotchState {
    MeetingNotchState {
        active: state.active,
        elapsed_sec: state.elapsed_sec,
        level: if state.level.is_finite() {
            state.level.clamp(0.0, 1.0)
        } else {
            0.0
        },
        mark_count: state.mark_count,
        realtime_mode: state.realtime_mode,
        title: sanitize_hud_text(
            if state.title.trim().is_empty() {
                "会议录音"
            } else {
                &state.title
            },
            40,
        ),
        subtitle: sanitize_hud_text(
            if state.subtitle.trim().is_empty() {
                "后台持续录音中"
            } else {
                &state.subtitle
            },
            80,
        ),
    }
}

#[allow(dead_code)]
pub fn should_show_notch(
    recording_active: bool,
    has_display: bool,
    app_active: bool,
    window_visible: bool,
    window_minimized: bool,
) -> bool {
    if !recording_active || !has_display {
        return false;
    }
    !app_active || !window_visible || window_minimized
}

#[allow(dead_code)]
pub fn sanitize_hud_text(raw: &str, max_chars: usize) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_control() || c == '\n' || c == '\r' || c == '\t' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let chars: Vec<char> = collapsed.chars().collect();
    if chars.len() <= max_chars {
        collapsed
    } else if max_chars > 1 {
        let mut s: String = chars[chars.len() - (max_chars - 1)..].iter().collect();
        s.insert(0, '…');
        s
    } else {
        String::new()
    }
}

fn dispatch_action(app: &AppHandle, action: &str) {
    match action {
        "open" => {
            crate::tray::show_main(app);
            let _ = app.emit("tray-navigate", "/meetings");
        }
        "mark" => {
            let _ = app.emit("mac-notch-recording-action", "mark");
        }
        "stop" => {
            let _ = app.emit("mac-notch-recording-action", "stop");
        }
        _ => {}
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use super::*;
    use std::ffi::CString;
    use std::os::raw::c_char;

    const ACTION_OPEN: i32 = 1;
    const ACTION_MARK: i32 = 2;
    const ACTION_STOP: i32 = 3;

    extern "C" {
        fn perch_notch_init(action_cb: extern "C" fn(i32));
        fn perch_notch_update(
            active: bool,
            elapsed_sec: u64,
            level: f32,
            mark_count: u32,
            realtime_mode: bool,
            title: *const c_char,
            subtitle: *const c_char,
        );
        fn perch_notch_set_window_state(visible: bool, minimized: bool, focused: bool);
        fn perch_notch_shutdown();
    }

    static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();

    extern "C" fn on_notch_action(action: i32) {
        let Some(app) = APP_HANDLE.get() else {
            return;
        };
        match action {
            ACTION_OPEN => dispatch_action(app, "open"),
            ACTION_MARK => dispatch_action(app, "mark"),
            ACTION_STOP => dispatch_action(app, "stop"),
            _ => {}
        }
    }

    pub fn init(app: &AppHandle) {
        let _ = APP_HANDLE.set(app.clone());
        unsafe {
            perch_notch_init(on_notch_action);
        }
        sync_main_window(app);
    }

    pub fn update(state: &MeetingNotchState) {
        let title_c =
            CString::new(state.title.as_str()).unwrap_or_else(|_| CString::new("会议录音").unwrap());
        let subtitle_c = CString::new(state.subtitle.as_str())
            .unwrap_or_else(|_| CString::new("后台持续录音中").unwrap());
        unsafe {
            perch_notch_update(
                state.active,
                state.elapsed_sec,
                state.level,
                state.mark_count,
                state.realtime_mode,
                title_c.as_ptr(),
                subtitle_c.as_ptr(),
            );
        }
    }

    pub fn sync_main_window(app: &AppHandle) {
        if let Some(window) = app.get_webview_window("main") {
            let visible = window.is_visible().unwrap_or(true);
            let minimized = window.is_minimized().unwrap_or(false);
            let focused = window.is_focused().unwrap_or(false);
            unsafe {
                perch_notch_set_window_state(visible, minimized, focused);
            }
        }
    }

    pub fn set_expanded(_app: &AppHandle, _expanded: bool) {}

    pub fn shutdown() {
        unsafe {
            perch_notch_shutdown();
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::*;
    use tauri::{LogicalSize, PhysicalPosition, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

    const COMPACT_W: f64 = 164.0;
    const COMPACT_H: f64 = 38.0;
    const EXPANDED_W: f64 = 364.0;
    const EXPANDED_H: f64 = 140.0;

    fn ensure_hud_window(app: &AppHandle) -> Option<WebviewWindow> {
        if let Some(win) = app.get_webview_window(RECORDING_HUD_LABEL) {
            return Some(win);
        }
        let dev = app.config().build.dev_url.clone();
        let builder = WebviewWindowBuilder::new(
            app,
            RECORDING_HUD_LABEL,
            WebviewUrl::App("recording-hud.html".into()),
        )
        .title("栖点 · 录音状态")
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .shadow(false)
        .focused(false)
        .visible(false)
        .inner_size(COMPACT_W, COMPACT_H)
        .on_navigation(move |url| {
            if cfg!(debug_assertions) {
                dev.as_ref().is_some_and(|d| {
                    url.origin() == d.origin() && url.path() == "/recording-hud.html"
                })
            } else {
                ((url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                    || (matches!(url.scheme(), "https" | "http")
                        && url.host_str() == Some("tauri.localhost")))
                    && url.path() == "/recording-hud.html"
            }
        });

        let win = builder.build().ok()?;
        place_top_center(app, &win, COMPACT_W, COMPACT_H);
        Some(win)
    }

    fn place_top_center(app: &AppHandle, win: &WebviewWindow, width_logical: f64, _h: f64) {
        if let Ok(Some(monitor)) = app.primary_monitor() {
            let scale = monitor.scale_factor();
            let area = monitor.work_area();
            let pw = (width_logical * scale).round() as i32;
            let x = area.position.x + ((area.size.width as i32 - pw) / 2).max(0);
            let y = area.position.y + (10.0 * scale).round() as i32;
            let _ = win.set_position(PhysicalPosition::new(x, y));
        }
    }

    fn push_state(win: &WebviewWindow, state: &MeetingNotchState) {
        if let Ok(json) = serde_json::to_string(state) {
            let script = format!("window.__perchHudUpdate && window.__perchHudUpdate({json});");
            let _ = win.eval(&script);
        }
    }

    fn apply_visibility(app: &AppHandle) {
        let snapshot = runtime().lock().ok().map(|g| {
            (
                g.state.clone(),
                should_show_notch(
                    g.state.active,
                    true,
                    g.window_focused,
                    g.window_visible,
                    g.window_minimized,
                ),
            )
        });
        let Some((state, show)) = snapshot else {
            return;
        };
        if show {
            if let Some(win) = ensure_hud_window(app) {
                push_state(&win, &state);
                let _ = win.show();
            }
        } else if let Some(win) = app.get_webview_window(RECORDING_HUD_LABEL) {
            let _ = win.hide();
        }
    }

    pub fn init(_app: &AppHandle) {}

    pub fn update(app: &AppHandle, state: &MeetingNotchState) {
        if let Some(win) = app.get_webview_window(RECORDING_HUD_LABEL) {
            push_state(&win, state);
        }
        if !state.active {
            set_expanded(app, false);
        }
        apply_visibility(app);
    }

    pub fn sync_main_window(app: &AppHandle) {
        if let Some(window) = app.get_webview_window("main") {
            let visible = window.is_visible().unwrap_or(true);
            let minimized = window.is_minimized().unwrap_or(false);
            let focused = window.is_focused().unwrap_or(false);
            if let Ok(mut g) = runtime().lock() {
                g.window_visible = visible;
                g.window_minimized = minimized;
                g.window_focused = focused;
            }
            apply_visibility(app);
        }
    }

    pub fn set_expanded(app: &AppHandle, expanded: bool) {
        if let Ok(mut g) = runtime().lock() {
            if g.expanded == expanded {
                return;
            }
            g.expanded = expanded;
        }
        let Some(win) = app.get_webview_window(RECORDING_HUD_LABEL) else {
            return;
        };
        let scale = win.scale_factor().unwrap_or(1.0);
        let old_pos = win.outer_position().ok();
        let old_size = win.outer_size().ok();
        let (target_w, target_h) = if expanded {
            (EXPANDED_W, EXPANDED_H)
        } else {
            (COMPACT_W, COMPACT_H)
        };
        let _ = win.set_size(LogicalSize::new(target_w, target_h));
        if let (Some(pos), Some(sz)) = (old_pos, old_size) {
            let new_pw = (target_w * scale).round() as i32;
            let new_ph = (target_h * scale).round() as i32;
            let center_x = pos.x + (sz.width as i32) / 2;
            let mut next_x = center_x - new_pw / 2;
            let mut next_y = pos.y;
            if let Ok(Some(monitor)) = win.current_monitor() {
                let area = monitor.work_area();
                let min_x = area.position.x + 6;
                let max_x = area.position.x + area.size.width as i32 - new_pw - 6;
                let min_y = area.position.y + 6;
                let max_y = area.position.y + area.size.height as i32 - new_ph - 6;
                next_x = next_x.clamp(min_x, max_x.max(min_x));
                next_y = next_y.clamp(min_y, max_y.max(min_y));
            }
            let _ = win.set_position(PhysicalPosition::new(next_x, next_y));
        }
    }

    pub fn shutdown(app: &AppHandle) {
        if let Some(win) = app.get_webview_window(RECORDING_HUD_LABEL) {
            let _ = win.close();
        }
    }
}

pub fn init(app: &AppHandle) {
    imp::init(app);
}

pub fn sync_main_window(app: &AppHandle) {
    imp::sync_main_window(app);
}

pub fn shutdown(app: &AppHandle) {
    crate::tray::sync_recording_indicator(app, false, 0, false);
    #[cfg(target_os = "macos")]
    {
        let _ = app;
        imp::shutdown();
    }
    #[cfg(not(target_os = "macos"))]
    {
        imp::shutdown(app);
    }
}

#[tauri::command]
pub fn meeting_notch_sync(app: AppHandle, state: MeetingNotchState) -> Result<(), String> {
    let norm = normalized_state(&state);
    if let Ok(mut g) = runtime().lock() {
        g.state = norm.clone();
    }
    crate::tray::sync_recording_indicator(&app, norm.active, norm.elapsed_sec, norm.realtime_mode);
    imp::sync_main_window(&app);
    #[cfg(target_os = "macos")]
    imp::update(&norm);
    #[cfg(not(target_os = "macos"))]
    imp::update(&app, &norm);
    Ok(())
}

#[tauri::command]
pub fn recording_hud_state() -> MeetingNotchState {
    runtime()
        .lock()
        .map(|g| g.state.clone())
        .unwrap_or_default()
}

#[tauri::command]
pub fn recording_hud_action(app: AppHandle, action: String) {
    dispatch_action(&app, &action);
}

#[tauri::command]
pub fn recording_hud_set_expanded(app: AppHandle, expanded: bool) {
    imp::set_expanded(&app, expanded);
}

#[tauri::command]
pub fn recording_hud_drag(window: tauri::Window) {
    if window.label() == RECORDING_HUD_LABEL {
        let _ = window.start_dragging();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notch_visibility_rules_match_background_and_hardware_state() {
        assert!(!should_show_notch(false, true, false, false, true));
        assert!(!should_show_notch(true, false, false, false, true));
        assert!(!should_show_notch(true, true, true, true, false));
        assert!(should_show_notch(true, true, true, true, true));
        assert!(should_show_notch(true, true, true, false, false));
        assert!(should_show_notch(true, true, false, true, false));
    }

    #[test]
    fn sanitizes_and_truncates_hud_text_keeping_latest_tail() {
        assert_eq!(sanitize_hud_text("  你好\n世界\t！  ", 20), "你好 世界 ！");
        let long = "这是一段非常非常长的实时字幕内容用于测试尾部保留截断效果";
        let out = sanitize_hud_text(long, 12);
        assert!(out.starts_with('…'));
        assert_eq!(out.chars().count(), 12);
        assert!(out.ends_with("截断效果"));
    }
}
