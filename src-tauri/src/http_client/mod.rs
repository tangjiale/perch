pub mod runner;
pub mod store;
pub mod types;

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use tauri::State;
use tokio_util::sync::CancellationToken;

use crate::AppState;
use types::*;

#[derive(Default)]
pub struct HttpClientManager {
    active: Mutex<HashMap<String, CancellationToken>>,
}

impl HttpClientManager {
    fn register(&self, request_id: &str) -> CancellationToken {
        let token = CancellationToken::new();
        if let Ok(mut map) = self.active.lock() {
            if let Some(prev) = map.insert(request_id.to_string(), token.clone()) {
                prev.cancel();
            }
        }
        token
    }

    fn finish(&self, request_id: &str) {
        if let Ok(mut map) = self.active.lock() {
            map.remove(request_id);
        }
    }

    pub fn cancel(&self, request_id: &str) -> bool {
        if let Ok(map) = self.active.lock() {
            if let Some(token) = map.get(request_id) {
                token.cancel();
                return true;
            }
        }
        false
    }

    pub fn shutdown(&self) {
        if let Ok(mut map) = self.active.lock() {
            for (_, token) in map.drain() {
                token.cancel();
            }
        }
    }
}

#[tauri::command]
pub fn http_client_load(state: State<'_, AppState>) -> Result<HttpWorkspaceState, String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::load_workspace_state(&s)
}

#[tauri::command]
pub async fn http_client_send(
    app_state: State<'_, AppState>,
    manager: State<'_, HttpClientManager>,
    input: HttpSendInput,
) -> Result<HttpSendResult, String> {
    let (vars, inherited_auth, inherited_headers) = {
        let s = app_state.store.lock().map_err(|e| e.to_string())?;
        let vars = store::resolve_env_map(&s, input.environment_id.as_deref())?;
        let (auth, headers) =
            store::resolve_collection_chain(&s, input.collection_id.as_deref())?;
        (vars, auth, headers)
    };

    let token = manager.register(&input.request_id);
    let mut result = runner::execute_request(
        &input,
        inherited_auth.as_ref(),
        &inherited_headers,
        &vars,
        token,
    )
    .await;
    manager.finish(&input.request_id);

    if result.ok && !result.extracted_vars.is_empty() {
        let s = app_state.store.lock().map_err(|e| e.to_string())?;
        if let Ok(envs) = store::apply_extracted_vars(
            &s,
            input.environment_id.as_deref(),
            &mut result.extracted_vars,
        ) {
            if !envs.is_empty() {
                result.updated_environments = Some(envs);
            }
        }
    }

    if input.record_history && !result.cancelled {
        let snapshot = HttpRequestSnapshot {
            name: input.name.clone(),
            method: input.method.clone(),
            url: input.url.clone(),
            params: input.params.clone(),
            headers: input.headers.clone(),
            auth: input.auth.redacted(),
            body: input.body.clone(),
            tests: input.tests.clone(),
            extracts: input.extracts.clone(),
            options: input.options.clone(),
        };
        let preview = if result.ok {
            result.body_text.as_str()
        } else {
            result.error.as_deref().unwrap_or("")
        };
        let s = app_state.store.lock().map_err(|e| e.to_string())?;
        if let Ok(item) = store::insert_history(
            &s,
            &snapshot,
            result.status,
            if result.status_text.is_empty() {
                None
            } else {
                Some(result.status_text.as_str())
            },
            result.duration_ms,
            result.size_bytes,
            preview,
        ) {
            result.history_item = Some(item);
        }
    }

    Ok(result)
}

#[tauri::command]
pub fn http_client_cancel(manager: State<'_, HttpClientManager>, request_id: String) -> bool {
    manager.cancel(&request_id)
}

#[tauri::command]
pub fn http_client_save_collection(
    state: State<'_, AppState>,
    input: HttpCollectionInput,
) -> Result<HttpCollection, String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::save_collection(&s, input)
}

#[tauri::command]
pub fn http_client_delete_collection(
    state: State<'_, AppState>,
    id: String,
    revision: i64,
) -> Result<(), String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::delete_collection(&s, &id, revision)
}

#[tauri::command]
pub fn http_client_save_request(
    state: State<'_, AppState>,
    input: HttpSavedRequestInput,
) -> Result<HttpSavedRequest, String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::save_request(&s, input)
}

#[tauri::command]
pub fn http_client_delete_request(
    state: State<'_, AppState>,
    id: String,
    revision: i64,
) -> Result<(), String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::delete_request(&s, &id, revision)
}

#[tauri::command]
pub fn http_client_save_environment(
    state: State<'_, AppState>,
    input: HttpEnvironmentInput,
) -> Result<HttpEnvironment, String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::save_environment(&s, input)
}

#[tauri::command]
pub fn http_client_delete_environment(
    state: State<'_, AppState>,
    id: String,
    revision: i64,
) -> Result<(), String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::delete_environment(&s, &id, revision)
}

#[tauri::command]
pub fn http_client_toggle_history_star(
    state: State<'_, AppState>,
    id: String,
) -> Result<bool, String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::toggle_history_star(&s, &id)
}

#[tauri::command]
pub fn http_client_delete_history(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::delete_history(&s, &id)
}

#[tauri::command]
pub fn http_client_clear_history(
    state: State<'_, AppState>,
    include_starred: bool,
) -> Result<(), String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::clear_history(&s, include_starred)
}

#[tauri::command]
pub fn http_client_import_collections(
    state: State<'_, AppState>,
    payload: HttpImportPayload,
) -> Result<HttpWorkspaceState, String> {
    let s = state.store.lock().map_err(|e| e.to_string())?;
    store::import_collections_batch(&s, payload)
}

#[tauri::command]
pub fn http_client_save_response_file(path: String, content: String) -> Result<(), String> {
    let target = Path::new(&path);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建目录：{e}"))?;
    }
    std::fs::write(target, content.as_bytes()).map_err(|e| format!("保存响应文件失败：{e}"))
}
