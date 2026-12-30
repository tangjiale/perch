use crate::{credential_vault, data::text, storage::Store, AppState};
use ring::digest;
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{
    webview::{NewWindowResponse, WebviewBuilder},
    window::WindowBuilder,
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, State, Url, WebviewUrl,
};

const EMBEDDED_APP_PREFIX: &str = "embedded-app-";
const EMBEDDED_TOOLBAR_HEIGHT: f64 = 48.0;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AppCredentials {
    pub account: String,
    pub password: String,
}

impl AppCredentials {
    pub(crate) fn is_empty(&self) -> bool {
        self.account.is_empty() && self.password.is_empty()
    }

    fn purpose(app_id: &str) -> String {
        format!("app:{app_id}:credentials")
    }

    pub(crate) fn read(store: &Store, app_id: &str) -> Result<Self, String> {
        let conn = store.conn.lock().map_err(|error| error.to_string())?;
        let encrypted: Option<String> = conn
            .query_row(
                "SELECT c.encrypted FROM apps a LEFT JOIN app_credentials c ON c.app_id=a.id WHERE a.id=?1",
                [app_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| "无法读取应用账号和密码。")?
            .ok_or("此应用已被删除，请刷新应用列表。")?;
        match encrypted {
            Some(encrypted) => {
                let value = credential_vault::decrypt_json(
                    &store.workspace_id,
                    &Self::purpose(app_id),
                    &encrypted,
                )?;
                serde_json::from_value(value).map_err(|_| "应用凭据格式无效。".into())
            }
            None => Ok(Self::default()),
        }
    }

    pub(crate) fn save(
        &self,
        tx: &Transaction<'_>,
        workspace_id: &str,
        app_id: &str,
    ) -> Result<(), String> {
        if self.account.len() > 128 * 1024 || self.password.len() > 128 * 1024 {
            return Err("应用账号或密码过长。".into());
        }
        if self.is_empty() {
            tx.execute("DELETE FROM app_credentials WHERE app_id=?1", [app_id])
                .map_err(|_| "无法清除应用账号和密码。")?;
        } else {
            let value = serde_json::to_value(self).map_err(|_| "应用凭据格式无效。")?;
            let encrypted =
                credential_vault::encrypt_json(workspace_id, &Self::purpose(app_id), &value)?;
            tx.execute(
                "INSERT INTO app_credentials(app_id,encrypted) VALUES(?1,?2)
                 ON CONFLICT(app_id) DO UPDATE SET encrypted=excluded.encrypted",
                params![app_id, encrypted],
            )
            .map_err(|_| "无法保存应用账号和密码。")?;
        }
        Ok(())
    }
}

#[tauri::command]
pub(crate) fn get_app_credentials(
    state: State<'_, AppState>,
    workspace_id: String,
    app_id: String,
) -> Result<AppCredentials, String> {
    let store = state.store.lock().map_err(|error| error.to_string())?;
    if store.workspace_id != workspace_id {
        return Err("工作空间已切换，请重新打开应用。".into());
    }
    AppCredentials::read(&store, &app_id)
}

#[tauri::command]
pub(crate) fn save_app_details(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    value: Value,
    credentials: AppCredentials,
) -> Result<Value, String> {
    let saved = {
        let store = state.store.lock().map_err(|error| error.to_string())?;
        if store.workspace_id != workspace_id {
            return Err("工作空间已切换，请重新打开应用。".into());
        }
        save_details(&store, value, &credentials)?
    };
    let _ = app.emit(
        "password-vault-updated",
        serde_json::json!({ "workspaceId": workspace_id }),
    );
    Ok(saved)
}

fn save_details(
    store: &Store,
    value: Value,
    credentials: &AppCredentials,
) -> Result<Value, String> {
    let mut conn = store.conn.lock().map_err(|error| error.to_string())?;
    let tx = conn.transaction().map_err(|error| error.to_string())?;
    let existing_id = text(&value, "id").to_string();
    let (previous_url, previous_account) = if !existing_id.is_empty() {
        let prev_data: Option<String> = tx
            .query_row("SELECT data FROM apps WHERE id=?1", [&existing_id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|_| "无法读取原应用信息。")?;
        let prev_url = prev_data
            .as_deref()
            .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            .map(|parsed| text(&parsed, "url").to_string())
            .filter(|u| !u.is_empty());
        let prev_encrypted: Option<String> = tx
            .query_row(
                "SELECT encrypted FROM app_credentials WHERE app_id=?1",
                [&existing_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|_| "无法读取原应用凭据。")?;
        let prev_account = prev_encrypted.and_then(|enc| {
            credential_vault::decrypt_json(
                &store.workspace_id,
                &AppCredentials::purpose(&existing_id),
                &enc,
            )
            .ok()
            .and_then(|v| serde_json::from_value::<AppCredentials>(v).ok())
            .map(|c| c.account)
            .filter(|a| !a.is_empty())
        });
        (prev_url, prev_account)
    } else {
        (None, None)
    };
    let saved = Store::save_in_transaction(&tx, &store.workspace_id, "apps", value, false)?;
    let app_id = text(&saved, "id");
    credentials.save(&tx, &store.workspace_id, app_id)?;
    crate::password_vault::sync_application_credentials(
        &tx,
        &store.workspace_id,
        text(&saved, "name"),
        text(&saved, "url"),
        text(&saved, "description"),
        previous_url.as_deref(),
        previous_account.as_deref(),
        &credentials.account,
        &credentials.password,
    )?;
    tx.commit().map_err(|error| error.to_string())?;
    Ok(saved)
}

fn embedded_window_label(workspace_id: &str, app_id: &str) -> String {
    let mut ctx = digest::Context::new(&digest::SHA256);
    ctx.update(workspace_id.as_bytes());
    ctx.update(b"\0");
    ctx.update(app_id.as_bytes());
    let hex = hex::encode(ctx.finish().as_ref());
    format!("{EMBEDDED_APP_PREFIX}{}", &hex[..16])
}

fn is_allowed_web_url(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https") && url.host_str().is_some()
}

fn is_allowed_embedded_navigation(url: &Url) -> bool {
    is_allowed_web_url(url)
        || matches!(url.as_str(), "about:blank" | "about:srcdoc")
        || url.scheme() == "blob"
}

fn embedded_user_agent() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15"
    }
    #[cfg(not(target_os = "macos"))]
    {
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
    }
}

fn validate_embedded_url(raw: &str, dev_url: Option<&Url>) -> Result<Url, String> {
    let url = Url::parse(raw.trim()).map_err(|_| "应用网址格式无效，无法内嵌打开。")?;
    if !is_allowed_web_url(&url) {
        return Err("仅支持内嵌打开 http 或 https 网址。".into());
    }
    if dev_url.is_some_and(|dev| dev.origin() == url.origin()) {
        return Err("不能在内嵌窗口中打开栖点自身服务地址。".into());
    }
    Ok(url)
}

fn build_autofill_script(target_host: &str, credentials: &AppCredentials) -> String {
    let host_json = serde_json::to_string(target_host).unwrap_or_else(|_| "\"\"".into());
    let account_json =
        serde_json::to_string(&credentials.account).unwrap_or_else(|_| "\"\"".into());
    let password_json =
        serde_json::to_string(&credentials.password).unwrap_or_else(|_| "\"\"".into());
    format!(
        r#"(function() {{
  const TARGET_HOST = {host_json};
  const ACCOUNT = {account_json};
  const PASSWORD = {password_json};
  if (!TARGET_HOST || (!ACCOUNT && !PASSWORD)) return;
  const filled = new WeakSet();
  const ACCOUNT_HINT = /user|account|login|email|mail|phone|mobile|name|uid|账号|帐号|用户|邮箱|手机|登录/i;
  const TEXT_TYPES = new Set(["", "text", "email", "tel", "search"]);

  function isVisibleInput(el) {{
    if (!(el instanceof HTMLInputElement)) return false;
    if (el.disabled || el.readOnly) return false;
    const style = window.getComputedStyle(el);
    if (!style || style.display === "none" || style.visibility === "hidden") return false;
    const rect = el.getBoundingClientRect();
    return rect.width > 0 && rect.height > 0;
  }}

  function setNativeValue(input, value) {{
    const descriptor = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value");
    if (descriptor && descriptor.set) {{
      descriptor.set.call(input, value);
    }} else {{
      input.value = value;
    }}
    input.dispatchEvent(new Event("input", {{ bubbles: true }}));
    input.dispatchEvent(new Event("change", {{ bubbles: true }}));
  }}

  function findAccountInput(passwordInput) {{
    const scope = passwordInput.form || passwordInput.closest("form, [role='dialog'], main, section") || document;
    const candidates = Array.from(scope.querySelectorAll("input")).filter((el) => {{
      if (el === passwordInput || !isVisibleInput(el)) return false;
      const type = (el.getAttribute("type") || "text").toLowerCase();
      return TEXT_TYPES.has(type);
    }});
    if (!candidates.length) return null;
    const before = candidates.filter((el) =>
      (el.compareDocumentPosition(passwordInput) & Node.DOCUMENT_POSITION_FOLLOWING) !== 0
    );
    const pool = before.length ? before : candidates;
    const hinted = pool.find((el) => {{
      const meta = [el.name, el.id, el.autocomplete, el.placeholder, el.getAttribute("aria-label")].filter(Boolean).join(" ");
      return ACCOUNT_HINT.test(meta);
    }});
    return hinted || pool[pool.length - 1] || null;
  }}

  function tryAutofill() {{
    if (window.location.hostname !== TARGET_HOST) return;
    const passwordInputs = Array.from(document.querySelectorAll('input[type="password"]')).filter(isVisibleInput);
    if (!passwordInputs.length) return;
    for (const passwordInput of passwordInputs) {{
      if (ACCOUNT) {{
        const accountInput = findAccountInput(passwordInput);
        if (accountInput && !filled.has(accountInput) && !accountInput.value) {{
          setNativeValue(accountInput, ACCOUNT);
          filled.add(accountInput);
        }}
      }}
      if (PASSWORD && !filled.has(passwordInput) && !passwordInput.value) {{
        setNativeValue(passwordInput, PASSWORD);
        filled.add(passwordInput);
      }}
    }}
  }}

  let timer = 0;
  function schedule() {{
    if (timer) window.clearTimeout(timer);
    timer = window.setTimeout(tryAutofill, 150);
  }}

  if (document.readyState === "loading") {{
    document.addEventListener("DOMContentLoaded", schedule, {{ once: true }});
  }} else {{
    schedule();
  }}
  window.addEventListener("load", schedule);

  const root = document.documentElement || document;
  if (typeof MutationObserver !== "undefined" && root) {{
    const observer = new MutationObserver(schedule);
    observer.observe(root, {{ childList: true, subtree: true }});
  }}
}})();"#
    )
}

#[derive(Default)]
pub(crate) struct EmbeddedManager {
    operation: tokio::sync::Mutex<()>,
    windows: std::sync::Mutex<std::collections::HashMap<String, EmbeddedWindow>>,
}

struct EmbeddedWindow {
    tabs: Vec<EmbeddedTab>,
    active: String,
    script: String,
}

#[derive(Clone, Serialize)]
struct EmbeddedTab {
    id: String,
    title: String,
    url: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EmbeddedTabsState {
    tabs: Vec<EmbeddedTab>,
    active_id: Option<String>,
    maximized: bool,
}

pub(crate) fn is_embedded_shell(app: &AppHandle, label: &str) -> bool {
    app.state::<EmbeddedManager>()
        .windows
        .lock()
        .map(|windows| windows.contains_key(label))
        .unwrap_or(false)
}

pub(crate) fn allow_embedded_invoke(
    window: &str,
    webview: &str,
    command: &str,
    registered: bool,
) -> bool {
    if window == crate::mac_notch::RECORDING_HUD_LABEL {
        return webview == window
            && matches!(
                command,
                "recording_hud_state"
                    | "recording_hud_action"
                    | "recording_hud_set_expanded"
                    | "recording_hud_drag"
            );
    }
    if window.starts_with(EMBEDDED_APP_PREFIX) {
        return registered
            && webview == window
            && matches!(command, "embedded_tabs_state" | "embedded_tab_action");
    }
    !webview.starts_with("embedded-tab-")
        && !webview.starts_with(EMBEDDED_APP_PREFIX)
        && webview != crate::mac_notch::RECORDING_HUD_LABEL
}

fn is_app_resource(url: &Url, dev: Option<&Url>) -> bool {
    if matches!(url.scheme(), "tauri" | "asset")
        || matches!(url.host_str(), Some("tauri.localhost" | "asset.localhost"))
    {
        return true;
    }
    if url.scheme() == "blob" {
        return Url::parse(url.path())
            .map(|inner| is_app_resource(&inner, dev))
            .unwrap_or(true);
    }
    dev.is_some_and(|d| {
        let loopback = |host: Option<&str>| {
            matches!(
                host,
                Some("localhost" | "localhost." | "127.0.0.1" | "::1" | "[::1]")
            )
        };
        d.origin() == url.origin()
            || (loopback(d.host_str())
                && loopback(url.host_str())
                && d.port_or_known_default() == url.port_or_known_default())
    })
}

fn allowed_remote(url: &Url, dev: Option<&Url>) -> bool {
    is_allowed_embedded_navigation(url) && !is_app_resource(url, dev)
}

fn new_tab_id() -> String {
    format!("embedded-tab-{}", uuid::Uuid::now_v7().simple())
}

fn embedded_bounds(window: &tauri::Window) -> Result<(Rect, Rect), String> {
    let size = window.inner_size().map_err(|_| "无法读取窗口尺寸。")?;
    let scale = window
        .scale_factor()
        .map_err(|_| "无法读取窗口缩放比例。")?;
    let size = size.to_logical::<f64>(scale);
    let toolbar_height = EMBEDDED_TOOLBAR_HEIGHT.min(size.height);
    Ok((
        Rect {
            position: LogicalPosition::new(0.0, 0.0).into(),
            size: LogicalSize::new(size.width, toolbar_height).into(),
        },
        Rect {
            position: LogicalPosition::new(0.0, toolbar_height).into(),
            size: LogicalSize::new(size.width, size.height - toolbar_height).into(),
        },
    ))
}

fn create_child(
    app: &AppHandle,
    label: &str,
    tab: &EmbeddedTab,
    script: &str,
) -> Result<(), String> {
    let window = app.get_window(label).ok_or("应用窗口已关闭。")?;
    let (_, bounds) = embedded_bounds(&window)?;
    let url = validate_embedded_url(&tab.url, app.config().build.dev_url.as_ref())?;
    let dev = app.config().build.dev_url.clone();
    let nav_app = app.clone();
    let tab_id = tab.id.clone();
    let title_app = app.clone();
    let window_label = label.to_string();
    let mut builder = WebviewBuilder::new(&tab.id, WebviewUrl::External(url))
        .user_agent(embedded_user_agent())
        .devtools(false)
        .on_navigation(move |url| allowed_remote(url, dev.as_ref()))
        .on_new_window(move |url, _| {
            if allowed_remote(&url, nav_app.config().build.dev_url.as_ref()) {
                if let Some(view) = nav_app.get_webview(&tab_id) {
                    let _ = view.navigate(url);
                }
            }
            NewWindowResponse::Deny
        })
        .on_document_title_changed(move |view, title| {
            if let Ok(mut windows) = title_app.state::<EmbeddedManager>().windows.lock() {
                if let Some(entry) = windows.get_mut(&window_label) {
                    if let Some(tab) = entry.tabs.iter_mut().find(|tab| tab.id == view.label()) {
                        tab.title = title;
                    }
                }
            }
        });
    if !script.is_empty() {
        builder = builder.initialization_script(script.to_string());
    }
    window
        .add_child(builder, bounds.position, bounds.size)
        .map_err(|_| "无法创建标签页。")?;
    Ok(())
}

fn resize_children(window: &tauri::Window) {
    let Ok((toolbar, content)) = embedded_bounds(window) else {
        return;
    };
    for view in window.webviews() {
        let bounds = if view.label() == window.label() {
            toolbar
        } else {
            content
        };
        let _ = view.set_bounds(bounds);
    }
}

pub(crate) fn close_embedded_apps(app: &AppHandle) {
    if let Ok(mut windows) = app.state::<EmbeddedManager>().windows.lock() {
        windows.clear();
    }
    for (label, window) in app.windows() {
        if label.starts_with(EMBEDDED_APP_PREFIX) {
            let _ = window.destroy();
        }
    }
}

#[tauri::command]
pub(crate) async fn embedded_tabs_state(
    app: AppHandle,
    webview: tauri::Webview,
) -> Result<EmbeddedTabsState, String> {
    let manager = app.state::<EmbeddedManager>();
    let (mut tabs, active) = {
        let windows = manager.windows.lock().map_err(|_| "标签页状态不可用。")?;
        let entry = windows.get(webview.label()).ok_or("应用窗口已关闭。")?;
        (entry.tabs.clone(), entry.active.clone())
    };
    for tab in &mut tabs {
        if let Some(view) = app.get_webview(&tab.id) {
            if let Ok(url) = view.url() {
                tab.url = url.to_string();
            }
        }
    }
    Ok(EmbeddedTabsState {
        tabs,
        active_id: Some(active),
        maximized: webview
            .window()
            .is_maximized()
            .map_err(|_| "无法读取窗口最大化状态。")?,
    })
}

#[tauri::command]
pub(crate) async fn embedded_tab_action(
    app: AppHandle,
    webview: tauri::Webview,
    action: String,
    tab_id: Option<String>,
) -> Result<(), String> {
    let manager = app.state::<EmbeddedManager>();
    let _guard = manager.operation.lock().await;
    let label = webview.label().to_string();
    let (target, active, script, count) = {
        let windows = manager.windows.lock().map_err(|_| "标签页状态不可用。")?;
        let entry = windows.get(&label).ok_or("应用窗口已关闭。")?;
        let id = tab_id.as_deref().unwrap_or(&entry.active);
        let tab = entry
            .tabs
            .iter()
            .find(|tab| tab.id == id)
            .ok_or("标签页不存在。")?;
        (
            tab.clone(),
            entry.active.clone(),
            entry.script.clone(),
            entry.tabs.len(),
        )
    };
    let view = app.get_webview(&target.id).ok_or("标签页已关闭。")?;
    match action.as_str() {
        "toggleMaximize" => {
            let window = webview.window();
            let maximized = window
                .is_maximized()
                .map_err(|_| "无法读取窗口最大化状态。")?;
            if maximized {
                window.unmaximize().map_err(|_| "无法还原窗口。".into())
            } else {
                window.maximize().map_err(|_| "无法最大化窗口。".into())
            }
        }
        "refresh" => view.reload().map_err(|_| "无法刷新标签页。".into()),
        "select" => {
            if target.id != active {
                let old = app.get_webview(&active).ok_or("当前标签页已关闭。")?;
                old.hide().map_err(|_| "无法隐藏标签页。")?;
                if view.show().is_err() {
                    let _ = old.show();
                    return Err("无法显示标签页。".into());
                }
                let mut windows = manager.windows.lock().map_err(|_| "标签页状态不可用。")?;
                windows.get_mut(&label).ok_or("应用窗口已关闭。")?.active = target.id;
            }
            Ok(())
        }
        "duplicate" => {
            let url = view.url().map_err(|_| "无法获取当前网址。")?;
            if !allowed_remote(&url, app.config().build.dev_url.as_ref())
                || !is_allowed_web_url(&url)
            {
                return Err("当前网址无法复制。".into());
            }
            let tab = EmbeddedTab {
                id: new_tab_id(),
                title: target.title,
                url: url.to_string(),
            };
            create_child(&app, &label, &tab, &script)?;
            let new_view = app.get_webview(&tab.id).ok_or("无法创建标签页。")?;
            let Some(old) = app.get_webview(&active) else {
                let _ = new_view.close();
                return Err("当前标签页已关闭。".into());
            };
            if old.hide().is_err() {
                let _ = new_view.close();
                return Err("无法切换标签页。".into());
            }
            let mut windows = manager.windows.lock().map_err(|_| "标签页状态不可用。")?;
            if let Some(entry) = windows.get_mut(&label) {
                entry.active = tab.id.clone();
                entry.tabs.push(tab);
                Ok(())
            } else {
                let _ = new_view.close();
                Err("应用窗口已关闭。".into())
            }
        }
        "close" => {
            if count == 1 {
                app.get_window(&label)
                    .ok_or("应用窗口已关闭。")?
                    .destroy()
                    .map_err(|_| "无法关闭应用窗口。")?;
                manager
                    .windows
                    .lock()
                    .map_err(|_| "标签页状态不可用。")?
                    .remove(&label);
                return Ok(());
            }
            let next = {
                let windows = manager.windows.lock().map_err(|_| "标签页状态不可用。")?;
                windows
                    .get(&label)
                    .and_then(|entry| entry.tabs.iter().find(|tab| tab.id != target.id))
                    .map(|tab| tab.id.clone())
                    .ok_or("标签页不存在。")?
            };
            if target.id == active {
                app.get_webview(&next)
                    .ok_or("标签页已关闭。")?
                    .show()
                    .map_err(|_| "无法显示标签页。")?;
            }
            if view.close().is_err() {
                if target.id == active {
                    if let Some(next_view) = app.get_webview(&next) {
                        let _ = next_view.hide();
                    }
                }
                return Err("无法关闭标签页。".into());
            }
            let mut windows = manager.windows.lock().map_err(|_| "标签页状态不可用。")?;
            let entry = windows.get_mut(&label).ok_or("应用窗口已关闭。")?;
            entry.tabs.retain(|tab| tab.id != target.id);
            if target.id == active {
                entry.active = next;
            }
            Ok(())
        }
        _ => Err("不支持的标签页操作。".into()),
    }
}

#[tauri::command]
pub(crate) async fn open_embedded_app(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    app_id: String,
) -> Result<(), String> {
    let manager = app.state::<EmbeddedManager>();
    let _guard = manager.operation.lock().await;
    let (name, raw_url, credentials) = {
        let store = state.store.lock().map_err(|error| error.to_string())?;
        if store.workspace_id != workspace_id {
            return Err("工作空间已切换，请重新打开应用。".into());
        }
        let raw_data: String = {
            let conn = store.conn.lock().map_err(|error| error.to_string())?;
            conn.query_row("SELECT data FROM apps WHERE id=?1", [&app_id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|_| "无法读取应用信息。")?
            .ok_or("此应用已被删除，请刷新应用列表。")?
        };
        let value: Value = serde_json::from_str(&raw_data).map_err(|_| "应用数据格式无效。")?;
        (
            text(&value, "name").trim().to_string(),
            text(&value, "url").trim().to_string(),
            AppCredentials::read(&store, &app_id)?,
        )
    };
    let url = validate_embedded_url(&raw_url, app.config().build.dev_url.as_ref())?;
    if !allowed_remote(&url, app.config().build.dev_url.as_ref()) {
        return Err("不能打开栖点内部地址。".into());
    }
    let label = embedded_window_label(&workspace_id, &app_id);
    if let Some(window) = app.get_window(&label) {
        let _ = window.unminimize();
        return window
            .show()
            .and_then(|_| window.set_focus())
            .map_err(|_| "无法切换到内嵌应用窗口。".into());
    }
    let title = if name.is_empty() {
        "应用窗口 · 栖点".to_string()
    } else {
        format!("{name} · 栖点")
    };
    let script = if credentials.is_empty() {
        String::new()
    } else {
        build_autofill_script(url.host_str().ok_or("网址缺少主机名。")?, &credentials)
    };
    let tab = EmbeddedTab {
        id: new_tab_id(),
        title: name,
        url: url.to_string(),
    };
    // 工具栏和网页都是原生内容视图的子视图，共用同一个坐标系。
    let window = WindowBuilder::new(&app, &label)
        .title(title)
        .inner_size(1180.0, 780.0)
        .min_inner_size(900.0, 520.0)
        .center()
        .visible(false);
    // 默认标题栏在 macOS 使用全尺寸内容视图，WKWebView 会再扣除标题栏高度。
    #[cfg(target_os = "macos")]
    let window = window.title_bar_style(tauri::TitleBarStyle::Transparent);
    let window = window.build().map_err(|_| "无法创建内嵌应用窗口。")?;
    let dev = app.config().build.dev_url.clone();
    let toolbar = WebviewBuilder::new(&label, WebviewUrl::App("embedded-window.html".into()))
        .on_navigation(move |url| {
            if cfg!(debug_assertions) {
                dev.as_ref().is_some_and(|dev| {
                    url.origin() == dev.origin() && url.path() == "/embedded-window.html"
                })
            } else {
                ((url.scheme() == "tauri" && url.host_str() == Some("localhost"))
                    || (matches!(url.scheme(), "https" | "http")
                        && url.host_str() == Some("tauri.localhost")))
                    && url.path() == "/embedded-window.html"
            }
        });
    let cleanup_app = app.clone();
    let cleanup_label = label.clone();
    window.on_window_event(move |event| {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            if let Ok(mut windows) = cleanup_app.state::<EmbeddedManager>().windows.lock() {
                windows.remove(&cleanup_label);
            }
        } else if matches!(
            event,
            tauri::WindowEvent::Resized(_) | tauri::WindowEvent::ScaleFactorChanged { .. }
        ) {
            if let Some(window) = cleanup_app.get_window(&cleanup_label) {
                resize_children(&window);
            }
        }
    });
    manager
        .windows
        .lock()
        .map_err(|_| "标签页状态不可用。")?
        .insert(
            label.clone(),
            EmbeddedWindow {
                tabs: vec![tab.clone()],
                active: tab.id.clone(),
                script: script.clone(),
            },
        );
    let create_views = || {
        let (bounds, _) = embedded_bounds(&window)?;
        window
            .add_child(toolbar, bounds.position, bounds.size)
            .map_err(|_| "无法创建标签工具栏。")?;
        create_child(&app, &label, &tab, &script)
    };
    if let Err(error) = create_views() {
        manager
            .windows
            .lock()
            .map_err(|_| "标签页状态不可用。")?
            .remove(&label);
        let _ = window.destroy();
        return Err(error);
    }
    if state
        .store
        .lock()
        .map_err(|_| "工作空间不可用。")?
        .workspace_id
        != workspace_id
    {
        let _ = window.destroy();
        return Err("工作空间已切换，请重新打开应用。".into());
    }
    resize_children(&window);
    if window.show().and_then(|_| window.set_focus()).is_err() {
        let _ = window.destroy();
        if let Ok(mut windows) = manager.windows.lock() {
            windows.remove(&label);
        }
        return Err("无法显示内嵌应用窗口。".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn embedded_navigation_and_ipc_are_confined() {
        let dev = Url::parse("http://127.0.0.1:1420/").unwrap();
        for raw in [
            "http://127.0.0.1:1420/index.html",
            "http://localhost:1420/embedded-window.html",
            "tauri://localhost/index.html",
            "http://tauri.localhost/index.html",
            "blob:http://localhost:1420/id",
        ] {
            assert!(
                !allowed_remote(&Url::parse(raw).unwrap(), Some(&dev)),
                "{raw}"
            );
        }
        assert!(allowed_remote(
            &Url::parse("http://localhost:8080/").unwrap(),
            Some(&dev)
        ));
        assert!(allow_embedded_invoke(
            "main",
            "main",
            "workspace_snapshot",
            false
        ));
        assert!(allow_embedded_invoke(
            "natapp-console",
            "natapp-console",
            "workspace_snapshot",
            false
        ));
        assert!(allow_embedded_invoke(
            "embedded-app-a",
            "embedded-app-a",
            "embedded_tabs_state",
            true
        ));
        assert!(!allow_embedded_invoke(
            "embedded-app-a",
            "embedded-app-a",
            "workspace_snapshot",
            true
        ));
        assert!(!allow_embedded_invoke(
            "embedded-app-a",
            "embedded-tab-a",
            "embedded_tabs_state",
            true
        ));
        assert!(!allow_embedded_invoke(
            "embedded-app-a",
            "embedded-app-a",
            "embedded_tabs_state",
            false
        ));
        assert!(allow_embedded_invoke(
            "recording-hud",
            "recording-hud",
            "recording_hud_state",
            false
        ));
        assert!(!allow_embedded_invoke(
            "recording-hud",
            "recording-hud",
            "workspace_snapshot",
            false
        ));
        assert!(!allow_embedded_invoke(
            "main",
            "recording-hud",
            "recording_hud_state",
            false
        ));
    }

    #[test]
    fn app_credentials_are_encrypted_and_excluded_from_app_data() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let legacy = store
            .save(
                "app",
                json!({"name":"已有应用","url":"https://example.test"}),
            )
            .unwrap();
        let app_id = text(&legacy, "id");
        assert!(AppCredentials::read(&store, app_id).unwrap().is_empty());

        let credentials = AppCredentials {
            account: "test-account-0021".into(),
            password: " test-password-71 ".into(),
        };
        let saved = save_details(&store, legacy.clone(), &credentials).unwrap();
        let read = AppCredentials::read(&store, app_id).unwrap();
        assert_eq!(read.account, credentials.account);
        assert_eq!(read.password, credentials.password);
        assert_eq!(
            save_details(&store, legacy.clone(), &AppCredentials::default()).unwrap_err(),
            "数据已被修改，请刷新后重试"
        );
        assert_eq!(
            AppCredentials::read(&store, app_id).unwrap().password,
            credentials.password
        );

        let snapshot = store.workspace_snapshot().unwrap();
        assert_eq!(snapshot["apps"][0], saved);
        assert!(!saved.to_string().contains(&credentials.account));
        assert!(!saved.to_string().contains(&credentials.password));
        let encrypted: String = store
            .conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT encrypted FROM app_credentials WHERE app_id=?1",
                [app_id],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!encrypted.contains(&credentials.account));
        assert!(!encrypted.contains(&credentials.password));

        let mut changed = saved.clone();
        changed["favorite"] = json!(true);
        let changed = store.save("app", changed).unwrap();
        assert_eq!(
            AppCredentials::read(&store, app_id).unwrap().account,
            credentials.account
        );
        store
            .delete("app", app_id, changed["revision"].as_i64())
            .unwrap();
        let count: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM app_credentials", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }

    #[test]
    fn app_credentials_can_be_cleared_and_are_bound_to_the_application() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open_at(root.path().to_path_buf()).unwrap();
        let first = save_details(
            &store,
            json!({"name":"一","url":"https://example.test/one"}),
            &AppCredentials {
                account: "0007".into(),
                password: "sample-secret".into(),
            },
        )
        .unwrap();
        let second = store
            .save("app", json!({"name":"二","url":"https://example.test/two"}))
            .unwrap();
        let first_id = text(&first, "id");
        let second_id = text(&second, "id");
        store.conn.lock().unwrap()
            .execute(
                "INSERT INTO app_credentials(app_id, encrypted) SELECT ?1,encrypted FROM app_credentials WHERE app_id=?2",
                [second_id, first_id],
            ).unwrap();
        assert!(AppCredentials::read(&store, second_id).is_err());
        save_details(&store, first.clone(), &AppCredentials::default()).unwrap();
        assert!(AppCredentials::read(&store, first_id).unwrap().is_empty());
    }

    #[test]
    fn embedded_app_url_validation_and_autofill_script_enforce_host_guard() {
        let dev = Url::parse("http://127.0.0.1:1420").unwrap();
        assert!(validate_embedded_url("https://git.example.com/login", Some(&dev)).is_ok());
        assert!(validate_embedded_url("http://192.168.1.10:8080/", Some(&dev)).is_ok());
        assert!(validate_embedded_url("javascript:alert(1)", Some(&dev)).is_err());
        assert!(validate_embedded_url("file:///etc/passwd", Some(&dev)).is_err());
        assert!(validate_embedded_url("http://127.0.0.1:1420/apps", Some(&dev)).is_err());

        let label_a = embedded_window_label("ws-a", "app-1");
        let label_b = embedded_window_label("ws-b", "app-1");
        assert!(label_a.starts_with(EMBEDDED_APP_PREFIX));
        assert_ne!(label_a, label_b);

        let script = build_autofill_script(
            "git.example.com",
            &AppCredentials {
                account: "alice\"dev".into(),
                password: "p@ss\\word\n1".into(),
            },
        );
        assert!(script.contains(r#"const TARGET_HOST = "git.example.com";"#));
        assert!(script.contains("window.location.hostname !== TARGET_HOST"));
        assert!(script.contains(r#""alice\"dev""#));
        assert!(script.contains(r#""p@ss\\word\n1""#));
        assert!(!script.contains(".submit("));
    }

    #[test]
    fn saving_app_details_syncs_and_updates_password_vault_by_host_and_port() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().to_path_buf()).unwrap();
        let zentao = save_details(
            &store,
            json!({
                "name": "禅道",
                "url": "http://8.148.148.54:18080/",
                "description": "项目管理系统"
            }),
            &AppCredentials {
                account: "tangjiale".into(),
                password: "pass-v1".into(),
            },
        )
        .unwrap();
        let dify = save_details(
            &store,
            json!({
                "name": "Dify",
                "url": "http://8.148.148.54:18081/",
                "description": "AI 平台"
            }),
            &AppCredentials {
                account: "admin".into(),
                password: "dify-pass".into(),
            },
        )
        .unwrap();

        let count: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM password_vault", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 2, "同 IP 不同端口应分别同步为两条密码库记录");

        // 修改禅道密码与账号后，应同步更新对应 18080 记录而非新增第三条。
        let mut updated_zentao = zentao.clone();
        updated_zentao["url"] = json!("http://8.148.148.54:18080/zentao/my/");
        save_details(
            &store,
            updated_zentao,
            &AppCredentials {
                account: "tangjiale-new".into(),
                password: "pass-v2".into(),
            },
        )
        .unwrap();
        let count_after: i64 = store
            .conn
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM password_vault", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count_after, 2);

        let matched = crate::password_vault::match_application_entries_for_test(
            &store,
            "http://8.148.148.54:18080/login",
        );
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].0, "tangjiale-new");
        assert_eq!(matched[0].1, "pass-v2");
        assert_eq!(matched[0].2, vec![crate::password_vault::VaultAppType::Web]);

        let dify_matched =
            crate::password_vault::match_application_entries_for_test(&store, &text(&dify, "url"));
        assert_eq!(dify_matched.len(), 1);
        assert_eq!(dify_matched[0].0, "admin");
        assert_eq!(dify_matched[0].1, "dify-pass");
        assert_eq!(
            dify_matched[0].2,
            vec![crate::password_vault::VaultAppType::Web]
        );
    }
}
