use crate::{credential_vault, data::text, storage::Store, AppState};
use ring::digest;
use rusqlite::{params, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{
    webview::NewWindowResponse, AppHandle, Emitter, Manager, State, Url, WebviewUrl,
    WebviewWindowBuilder,
};

const EMBEDDED_APP_PREFIX: &str = "embedded-app-";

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
    let account_json = serde_json::to_string(&credentials.account).unwrap_or_else(|_| "\"\"".into());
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

pub(crate) fn close_embedded_apps(app: &AppHandle) {
    for (label, window) in app.webview_windows() {
        if label.starts_with(EMBEDDED_APP_PREFIX) {
            let _ = window.destroy();
        }
    }
}

#[tauri::command]
pub(crate) async fn open_embedded_app(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    app_id: String,
) -> Result<(), String> {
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
        let app_value: Value =
            serde_json::from_str(&raw_data).map_err(|_| "应用数据格式无效。")?;
        let name = text(&app_value, "name").trim().to_string();
        let raw_url = text(&app_value, "url").trim().to_string();
        let credentials = AppCredentials::read(&store, &app_id)?;
        (name, raw_url, credentials)
    };

    let dev_url = app.config().build.dev_url.as_ref();
    let url = validate_embedded_url(&raw_url, dev_url)?;
    let target_host = url
        .host_str()
        .ok_or("应用网址缺少主机名，无法内嵌打开。")?
        .to_string();
    let label = embedded_window_label(&workspace_id, &app_id);

    if let Some(window) = app.get_webview_window(&label) {
        let _ = window.unminimize();
        window
            .show()
            .and_then(|_| window.set_focus())
            .map_err(|_| "无法切换到内嵌应用窗口。".into())
    } else {
        let title = if name.is_empty() {
            "应用窗口 · 栖点".to_string()
        } else {
            format!("{name} · 栖点")
        };
        let nav_app = app.clone();
        let nav_label = label.clone();
        let mut builder = WebviewWindowBuilder::new(&app, label, WebviewUrl::External(url))
            .title(title)
            .inner_size(1180.0, 780.0)
            .min_inner_size(720.0, 520.0)
            .center()
            .user_agent(embedded_user_agent())
            .devtools(false)
            .on_navigation(is_allowed_embedded_navigation)
            .on_new_window(move |next_url, _| {
                if is_allowed_web_url(&next_url) {
                    if let Some(window) = nav_app.get_webview_window(&nav_label) {
                        let _ = window.navigate(next_url);
                    }
                }
                NewWindowResponse::Deny
            });
        if !credentials.is_empty() {
            builder = builder.initialization_script(build_autofill_script(&target_host, &credentials));
        }
        let window = builder.build().map_err(|_| "无法创建内嵌应用窗口。")?;
        window
            .show()
            .and_then(|_| window.set_focus())
            .map_err(|_| "无法显示内嵌应用窗口。".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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

        let dify_matched = crate::password_vault::match_application_entries_for_test(
            &store,
            &text(&dify, "url"),
        );
        assert_eq!(dify_matched.len(), 1);
        assert_eq!(dify_matched[0].0, "admin");
        assert_eq!(dify_matched[0].1, "dify-pass");
        assert_eq!(
            dify_matched[0].2,
            vec![crate::password_vault::VaultAppType::Web]
        );
    }
}
