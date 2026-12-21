pub(crate) mod install;
mod tools;

use crate::{storage::Store, AppState};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{params, OptionalExtension};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{Manager, State};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

const CONFIG_KEY: &str = "mcp.server.config";
const DEFAULT_PORT: u16 = 19480;
const MAX_HEADER_BYTES: usize = 32 * 1024;
const MAX_BODY_BYTES: usize = 1024 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(30);

static IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct InFlightGuard;

impl InFlightGuard {
    pub(crate) fn enter() -> Self {
        IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn ensure_idle() -> Result<(), String> {
    if IN_FLIGHT.load(Ordering::SeqCst) == 0 {
        Ok(())
    } else {
        Err("栖点 MCP 服务正在执行工具请求，请等待完成后重试".into())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct McpServerConfig {
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default)]
    pub auto_start: bool,
    #[serde(default = "default_true")]
    pub require_auth: bool,
}

fn default_port() -> u16 {
    DEFAULT_PORT
}

fn default_true() -> bool {
    true
}

impl Default for McpServerConfig {
    fn default() -> Self {
        Self {
            port: DEFAULT_PORT,
            auto_start: false,
            require_auth: true,
        }
    }
}

fn validate_port(port: u16) -> Result<u16, String> {
    if port < 1024 {
        return Err("监听端口需在 1024–65535 之间".into());
    }
    Ok(port)
}

fn load_config(store: &Store) -> Result<McpServerConfig, String> {
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    let raw: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key=?1", [CONFIG_KEY], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|e| e.to_string())?;
    let Some(raw) = raw else {
        return Ok(McpServerConfig::default());
    };
    let mut cfg: McpServerConfig = serde_json::from_str(&raw).unwrap_or_default();
    if cfg.port < 1024 {
        cfg.port = DEFAULT_PORT;
    }
    Ok(cfg)
}

fn save_config(store: &Store, config: &McpServerConfig) -> Result<(), String> {
    validate_port(config.port)?;
    let encoded = serde_json::to_string(config).map_err(|e| e.to_string())?;
    let conn = store.conn.lock().map_err(|e| e.to_string())?;
    conn.execute(
        "INSERT INTO settings(key,value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![CONFIG_KEY, encoded],
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

fn token_entry(store: &Store) -> Result<crate::credential_vault::Entry, String> {
    crate::credential_vault::entry(&store.workspace_id, "com.self.workbench", "mcp_server:token")
        .map_err(|e| e.to_string())
}

fn generate_token() -> Result<String, String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "无法生成安全随机令牌".to_string())?;
    Ok(format!("perch_mcp_{}", hex::encode(bytes)))
}

fn read_token(store: &Store) -> Result<Option<String>, String> {
    match token_entry(store)?.get_password() {
        Ok(value) if !value.trim().is_empty() => Ok(Some(value)),
        Ok(_) => Ok(None),
        Err(crate::credential_vault::Error::NoEntry) => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

fn ensure_token(store: &Store) -> Result<String, String> {
    if let Some(existing) = read_token(store)? {
        return Ok(existing);
    }
    regenerate_token(store)
}

fn regenerate_token(store: &Store) -> Result<String, String> {
    let token = generate_token()?;
    token_entry(store)?
        .set_password(&token)
        .map_err(|_| "无法保存 MCP 访问令牌到加密凭据库".to_string())?;
    Ok(token)
}

fn token_preview(token: &str) -> String {
    let chars: Vec<char> = token.chars().collect();
    if chars.len() <= 14 {
        return "••••••••".into();
    }
    let prefix: String = chars[..14].iter().collect();
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}••••{suffix}")
}

fn endpoint_for(port: u16) -> String {
    format!("http://127.0.0.1:{port}/mcp")
}

#[derive(Default)]
struct RuntimeState {
    running: bool,
    port: Option<u16>,
    started_at: Option<String>,
    last_error: Option<String>,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

#[derive(Default)]
pub struct McpServerManager {
    runtime: Mutex<RuntimeState>,
}

impl McpServerManager {
    pub fn start(&self, app: &tauri::AppHandle) -> Result<(), String> {
        let port = {
            let state = app.state::<AppState>();
            let store = state.store.lock().map_err(|e| e.to_string())?;
            let config = load_config(&store)?;
            if config.require_auth {
                let _ = ensure_token(&store)?;
            }
            validate_port(config.port)?
        };
        let mut rt = self.runtime.lock().map_err(|e| e.to_string())?;
        if rt.running {
            if rt.port == Some(port) {
                return Ok(());
            }
            if let Some(tx) = rt.shutdown_tx.take() {
                let _ = tx.send(());
            }
            rt.running = false;
            rt.port = None;
            rt.started_at = None;
        }
        let std_listener = std::net::TcpListener::bind(("127.0.0.1", port)).map_err(|e| {
            let msg = format!("无法监听 127.0.0.1:{port}：{e}");
            rt.last_error = Some(msg.clone());
            msg
        })?;
        std_listener
            .set_nonblocking(true)
            .map_err(|e| format!("无法配置非阻塞监听：{e}"))?;
        let bound_port = std_listener
            .local_addr()
            .map(|addr| addr.port())
            .unwrap_or(port);
        let (tx, rx) = oneshot::channel();
        rt.running = true;
        rt.port = Some(bound_port);
        rt.started_at = Some(chrono::Local::now().to_rfc3339());
        rt.last_error = None;
        rt.shutdown_tx = Some(tx);
        drop(rt);

        let app_handle = app.clone();
        tauri::async_runtime::spawn(async move {
            let listener = match TcpListener::from_std(std_listener) {
                Ok(l) => l,
                Err(err) => {
                    let manager = app_handle.state::<McpServerManager>();
                    if let Ok(mut rt) = manager.runtime.lock() {
                        rt.running = false;
                        rt.port = None;
                        rt.started_at = None;
                        rt.shutdown_tx = None;
                        rt.last_error = Some(format!("MCP 服务启动失败：{err}"));
                    }
                    return;
                }
            };
            serve_listener(listener, rx, app_handle.clone()).await;
            let manager = app_handle.state::<McpServerManager>();
            if let Ok(mut rt) = manager.runtime.lock() {
                if rt.port == Some(bound_port) && rt.shutdown_tx.is_none() {
                    rt.running = false;
                    rt.port = None;
                    rt.started_at = None;
                }
            };
        });
        Ok(())
    }

    pub fn stop(&self) {
        if let Ok(mut rt) = self.runtime.lock() {
            if let Some(tx) = rt.shutdown_tx.take() {
                let _ = tx.send(());
            }
            rt.running = false;
            rt.port = None;
            rt.started_at = None;
        }
    }

    pub fn shutdown(&self) {
        self.stop();
    }

    fn status_value(&self, store: &Store) -> Result<Value, String> {
        let config = load_config(store)?;
        let token = read_token(store)?;
        let (running, active_port, started_at, last_error) = {
            let rt = self.runtime.lock().map_err(|e| e.to_string())?;
            (
                rt.running,
                rt.port,
                rt.started_at.clone(),
                rt.last_error.clone(),
            )
        };
        let port = active_port.unwrap_or(config.port);
        let endpoint = endpoint_for(port);
        let clients = match dirs::home_dir() {
            Some(home) => install::inspect_clients(
                &home,
                &endpoint,
                if config.require_auth {
                    token.as_deref()
                } else {
                    None
                },
            ),
            None => Vec::new(),
        };
        Ok(json!({
            "running": running,
            "port": config.port,
            "activePort": active_port,
            "endpoint": endpoint,
            "autoStart": config.auto_start,
            "requireAuth": config.require_auth,
            "hasToken": token.is_some(),
            "tokenPreview": token.as_deref().map(token_preview),
            "startedAt": started_at,
            "lastError": last_error,
            "clients": clients,
        }))
    }
}

pub(crate) fn start_if_enabled(app: tauri::AppHandle) {
    let auto_start = {
        let state = app.state::<AppState>();
        let Ok(store) = state.store.lock() else {
            return;
        };
        load_config(&store).map(|c| c.auto_start).unwrap_or(false)
    };
    if auto_start {
        let manager = app.state::<McpServerManager>();
        if let Err(err) = manager.start(&app) {
            eprintln!("栖点 MCP 服务自动启动失败：{err}");
        }
    }
}

struct HttpRequest {
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

#[derive(Debug)]
enum HttpReadError {
    BadRequest(&'static str),
    PayloadTooLarge,
}

fn validate_host(host: &str) -> bool {
    let trimmed = host.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(rest) = trimmed.strip_prefix("[::1]") {
        return rest.is_empty()
            || rest
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    }
    let (name, port) = match trimmed.split_once(':') {
        Some((h, p)) => (h, Some(p)),
        None => (trimmed, None),
    };
    let port_ok = port.is_none_or(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    port_ok && matches!(name.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost")
}

fn validate_origin(origin: &str) -> bool {
    let Ok(parsed) = url::Url::parse(origin.trim()) else {
        return false;
    };
    if parsed.scheme() == "tauri" && parsed.host_str() == Some("localhost") {
        return true;
    }
    matches!(parsed.scheme(), "http" | "https")
        && matches!(
            parsed.host_str(),
            Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
        )
}

fn verify_bearer(auth_header: Option<&str>, expected: &str) -> bool {
    let Some(raw) = auth_header.map(str::trim) else {
        return false;
    };
    let Some((scheme, token)) = raw.split_once(' ') else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    #[allow(deprecated)]
    ring::constant_time::verify_slices_are_equal(token.trim().as_bytes(), expected.as_bytes())
        .is_ok()
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

async fn decode_chunked(initial: &[u8], stream: &mut TcpStream) -> Result<Vec<u8>, HttpReadError> {
        let mut raw = initial.to_vec();
        let mut pos = 0usize;
        let mut decoded = Vec::new();
        loop {
            let line_end = loop {
                if let Some(rel) = raw[pos..].windows(2).position(|w| w == b"\r\n") {
                    break pos + rel;
                }
                if raw.len() - pos > MAX_BODY_BYTES + 1024 {
                    return Err(HttpReadError::PayloadTooLarge);
                }
                let mut chunk = [0u8; 4096];
                let n = stream
                    .read(&mut chunk)
                    .await
                    .map_err(|_| HttpReadError::BadRequest("读取 chunked 请求中断"))?;
                if n == 0 {
                    return Err(HttpReadError::BadRequest("chunked 请求不完整"));
                }
                raw.extend_from_slice(&chunk[..n]);
            };
            let size_line = std::str::from_utf8(&raw[pos..line_end])
                .map_err(|_| HttpReadError::BadRequest("chunked 长度无效"))?;
            let size_hex = size_line.split(';').next().unwrap_or("").trim();
            let size = usize::from_str_radix(size_hex, 16)
                .map_err(|_| HttpReadError::BadRequest("chunked 长度格式无效"))?;
            pos = line_end + 2;
            if size == 0 {
                break;
            }
            if decoded.len().saturating_add(size) > MAX_BODY_BYTES {
                return Err(HttpReadError::PayloadTooLarge);
            }
            while raw.len() - pos < size + 2 {
                let mut chunk = [0u8; 4096];
                let n = stream
                    .read(&mut chunk)
                    .await
                    .map_err(|_| HttpReadError::BadRequest("读取 chunked 数据中断"))?;
                if n == 0 {
                    return Err(HttpReadError::BadRequest("chunked 数据不完整"));
                }
                raw.extend_from_slice(&chunk[..n]);
            }
            decoded.extend_from_slice(&raw[pos..pos + size]);
            if &raw[pos + size..pos + size + 2] != b"\r\n" {
                return Err(HttpReadError::BadRequest("chunked 结尾分隔符无效"));
            }
            pos += size + 2;
        }
        Ok(decoded)
    }

async fn read_http_request(stream: &mut TcpStream) -> Result<Option<HttpRequest>, HttpReadError> {
    let mut buf = Vec::with_capacity(2048);
    let mut temp = [0u8; 2048];
    let header_end = loop {
        if let Some(pos) = find_header_end(&buf) {
            break pos;
        }
        if buf.len() > MAX_HEADER_BYTES {
            return Err(HttpReadError::BadRequest("请求头过大"));
        }
        let n = match stream.read(&mut temp).await {
            Ok(n) => n,
            Err(_) => return Ok(None),
        };
        if n == 0 {
            return Ok(None);
        }
        buf.extend_from_slice(&temp[..n]);
    };

    let header_text = std::str::from_utf8(&buf[..header_end])
        .map_err(|_| HttpReadError::BadRequest("请求头编码无效"))?;
    let mut lines = header_text.split("\r\n");
    let request_line = lines
        .next()
        .ok_or(HttpReadError::BadRequest("缺少请求行"))?;
    let mut parts = request_line.split_whitespace();
    let method = parts
        .next()
        .ok_or(HttpReadError::BadRequest("缺少请求方法"))?
        .to_string();
    let target = parts
        .next()
        .ok_or(HttpReadError::BadRequest("缺少请求路径"))?;
    let path = target.split('?').next().unwrap_or(target).to_string();

    let mut headers = HashMap::new();
    let mut content_length: Option<usize> = None;
    let mut is_chunked = false;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return Err(HttpReadError::BadRequest("请求头格式无效"));
        };
        let key = name.trim().to_ascii_lowercase();
        let val = value.trim().to_string();
        if key == "content-length" {
            let parsed = val
                .parse::<usize>()
                .map_err(|_| HttpReadError::BadRequest("Content-Length 无效"))?;
            if content_length.is_some_and(|prev| prev != parsed) {
                return Err(HttpReadError::BadRequest("重复且冲突的 Content-Length"));
            }
            content_length = Some(parsed);
        } else if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
            is_chunked = true;
        }
        headers.insert(key, val);
    }

    let body_start = header_end + 4;
    let body = if is_chunked {
        decode_chunked(&buf[body_start..], stream).await?
    } else if let Some(len) = content_length {
        if len > MAX_BODY_BYTES {
            return Err(HttpReadError::PayloadTooLarge);
        }
        let mut out = buf[body_start..].to_vec();
        while out.len() < len {
            let remaining = len - out.len();
            let mut chunk = vec![0u8; remaining.min(8192)];
            let n = stream
                .read(&mut chunk)
                .await
                .map_err(|_| HttpReadError::BadRequest("读取请求体中断"))?;
            if n == 0 {
                return Err(HttpReadError::BadRequest("请求体不完整"));
            }
            out.extend_from_slice(&chunk[..n]);
        }
        out.truncate(len);
        out
    } else {
        Vec::new()
    };

    Ok(Some(HttpRequest {
        method,
        path,
        headers,
        body,
    }))
}

async fn write_http_response(
    stream: &mut TcpStream,
    status: u16,
    reason: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
) {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes()).await;
    if !body.is_empty() {
        let _ = stream.write_all(body).await;
    }
    let _ = stream.flush().await;
}

fn cors_headers(origin: Option<&str>) -> Vec<(&'static str, String)> {
    let Some(origin) = origin else {
        return Vec::new();
    };
    vec![
        ("Access-Control-Allow-Origin", origin.to_string()),
        ("Access-Control-Allow-Methods", "POST, DELETE, OPTIONS".into()),
        (
            "Access-Control-Allow-Headers",
            "Content-Type, Authorization, Mcp-Session-Id, Mcp-Protocol-Version, Accept".into(),
        ),
        ("Access-Control-Expose-Headers", "Mcp-Session-Id".into()),
        ("Vary", "Origin".into()),
    ]
}

fn valid_session_id(raw: Option<&str>) -> String {
    match raw.map(str::trim) {
        Some(s)
            if !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') =>
        {
            s.to_string()
        }
        _ => uuid::Uuid::now_v7().to_string(),
    }
}

fn check_auth(
    app: &tauri::AppHandle,
    headers: &HashMap<String, String>,
) -> Result<(), (u16, &'static str, &'static str)> {
    let (require_auth, expected) = {
        let state = app.state::<AppState>();
        let store = state
            .store
            .lock()
            .map_err(|_| (500, "Internal Server Error", "工作空间锁定失败"))?;
        let cfg = load_config(&store)
            .map_err(|_| (500, "Internal Server Error", "读取 MCP 配置失败"))?;
        let tok = if cfg.require_auth {
            read_token(&store)
                .map_err(|_| (500, "Internal Server Error", "读取 MCP 凭据失败"))?
        } else {
            None
        };
        (cfg.require_auth, tok)
    };
    if !require_auth {
        return Ok(());
    }
    let Some(expected) = expected else {
        return Err((401, "Unauthorized", "MCP 服务尚未生成访问令牌"));
    };
    if verify_bearer(headers.get("authorization").map(String::as_str), &expected) {
        Ok(())
    } else {
        Err((401, "Unauthorized", "缺少或无效的 Bearer 访问令牌"))
    }
}

async fn handle_connection(mut stream: TcpStream, app: tauri::AppHandle) {
    let req = match tokio::time::timeout(READ_TIMEOUT, read_http_request(&mut stream)).await {
        Ok(Ok(Some(req))) => req,
        Ok(Ok(None)) | Err(_) => return,
        Ok(Err(HttpReadError::PayloadTooLarge)) => {
            write_http_response(
                &mut stream,
                413,
                "Payload Too Large",
                &[("Content-Type", "application/json; charset=utf-8".into())],
                r#"{"error":"请求体超过 1 MiB 限制"}"#.as_bytes(),
            )
            .await;
            return;
        }
        Ok(Err(HttpReadError::BadRequest(msg))) => {
            let body = serde_json::to_vec(&json!({ "error": msg })).unwrap_or_default();
            write_http_response(
                &mut stream,
                400,
                "Bad Request",
                &[("Content-Type", "application/json; charset=utf-8".into())],
                &body,
            )
            .await;
            return;
        }
    };

    if !req
        .headers
        .get("host")
        .is_some_and(|h| validate_host(h))
    {
        write_http_response(
            &mut stream,
            403,
            "Forbidden",
            &[("Content-Type", "application/json; charset=utf-8".into())],
            r#"{"error":"禁止访问：Host 校验未通过"}"#.as_bytes(),
        )
        .await;
        return;
    }

    let origin = req.headers.get("origin").map(String::as_str);
    if let Some(orig) = origin {
        if !validate_origin(orig) {
            write_http_response(
                &mut stream,
                403,
                "Forbidden",
                &[("Content-Type", "application/json; charset=utf-8".into())],
                r#"{"error":"禁止访问：Origin 校验未通过"}"#.as_bytes(),
            )
            .await;
            return;
        }
    }

    let mut base_headers = cors_headers(origin);
    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/health") => {
            base_headers.push(("Content-Type", "application/json; charset=utf-8".into()));
            let body = serde_json::to_vec(&json!({
                "status": "ok",
                "service": "perch-mcp",
                "version": env!("CARGO_PKG_VERSION"),
            }))
            .unwrap_or_default();
            write_http_response(&mut stream, 200, "OK", &base_headers, &body).await;
        }
        ("OPTIONS", "/mcp") => {
            base_headers.push(("Allow", "POST, DELETE, OPTIONS".into()));
            write_http_response(&mut stream, 204, "No Content", &base_headers, &[]).await;
        }
        ("GET", "/mcp") => {
            base_headers.push(("Allow", "POST, DELETE, OPTIONS".into()));
            write_http_response(&mut stream, 405, "Method Not Allowed", &base_headers, &[]).await;
        }
        ("DELETE", "/mcp") => {
            if let Err((code, reason, msg)) = check_auth(&app, &req.headers) {
                base_headers.push(("Content-Type", "application/json; charset=utf-8".into()));
                let body = serde_json::to_vec(&json!({ "error": msg })).unwrap_or_default();
                write_http_response(&mut stream, code, reason, &base_headers, &body).await;
                return;
            }
            write_http_response(&mut stream, 204, "No Content", &base_headers, &[]).await;
        }
        ("POST", "/mcp") => {
            if let Err((code, reason, msg)) = check_auth(&app, &req.headers) {
                base_headers.push(("Content-Type", "application/json; charset=utf-8".into()));
                if code == 401 {
                    base_headers.push(("WWW-Authenticate", "Bearer realm=\"perch-mcp\"".into()));
                }
                let body = serde_json::to_vec(&json!({ "error": msg })).unwrap_or_default();
                write_http_response(&mut stream, code, reason, &base_headers, &body).await;
                return;
            }
            let payload: Value = match serde_json::from_slice(&req.body) {
                Ok(v) => v,
                Err(_) => {
                    base_headers.push(("Content-Type", "application/json; charset=utf-8".into()));
                    let body = serde_json::to_vec(&json!({
                        "jsonrpc": "2.0",
                        "id": null,
                        "error": { "code": -32700, "message": "无效的 JSON 请求体" }
                    }))
                    .unwrap_or_default();
                    write_http_response(&mut stream, 400, "Bad Request", &base_headers, &body)
                        .await;
                    return;
                }
            };
            let session_id = valid_session_id(req.headers.get("mcp-session-id").map(String::as_str));
            base_headers.push(("Mcp-Session-Id", session_id));
            match tools::handle_jsonrpc(&app, &payload).await {
                None => {
                    write_http_response(&mut stream, 202, "Accepted", &base_headers, &[]).await;
                }
                Some(resp) => {
                    base_headers.push(("Content-Type", "application/json; charset=utf-8".into()));
                    let body = serde_json::to_vec(&resp).unwrap_or_default();
                    write_http_response(&mut stream, 200, "OK", &base_headers, &body).await;
                }
            }
        }
        _ => {
            base_headers.push(("Content-Type", "application/json; charset=utf-8".into()));
            write_http_response(
                &mut stream,
                404,
                "Not Found",
                &base_headers,
                r#"{"error":"未找到对应路径"}"#.as_bytes(),
            )
            .await;
        }
    }
}

async fn serve_listener(
    listener: TcpListener,
    mut shutdown_rx: oneshot::Receiver<()>,
    app: tauri::AppHandle,
) {
    loop {
        tokio::select! {
            _ = &mut shutdown_rx => break,
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let app_clone = app.clone();
                        tauri::async_runtime::spawn(async move {
                            handle_connection(stream, app_clone).await;
                        });
                    }
                    Err(err) => {
                        eprintln!("栖点 MCP 接收连接失败：{err}");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }
}

#[tauri::command]
pub fn mcp_server_status(
    state: State<AppState>,
    manager: State<McpServerManager>,
) -> Result<Value, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    manager.status_value(&store)
}

#[tauri::command]
pub fn mcp_server_save_config(
    app: tauri::AppHandle,
    state: State<AppState>,
    manager: State<McpServerManager>,
    port: u16,
    auto_start: bool,
    require_auth: bool,
) -> Result<Value, String> {
    let port = validate_port(port)?;
    let (was_running, prev_port) = {
        let rt = manager.runtime.lock().map_err(|e| e.to_string())?;
        (rt.running, rt.port)
    };
    {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let next = McpServerConfig {
            port,
            auto_start,
            require_auth,
        };
        save_config(&store, &next)?;
        if require_auth {
            let _ = ensure_token(&store)?;
        }
    }
    if was_running && prev_port != Some(port) {
        manager.stop();
        manager.start(&app)?;
    }
    let store = state.store.lock().map_err(|e| e.to_string())?;
    manager.status_value(&store)
}

#[tauri::command]
pub fn mcp_server_start(
    app: tauri::AppHandle,
    state: State<AppState>,
    manager: State<McpServerManager>,
) -> Result<Value, String> {
    manager.start(&app)?;
    let store = state.store.lock().map_err(|e| e.to_string())?;
    manager.status_value(&store)
}

#[tauri::command]
pub fn mcp_server_stop(
    state: State<AppState>,
    manager: State<McpServerManager>,
) -> Result<Value, String> {
    manager.stop();
    let store = state.store.lock().map_err(|e| e.to_string())?;
    manager.status_value(&store)
}

#[tauri::command]
pub fn mcp_server_reveal_token(state: State<AppState>) -> Result<String, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    ensure_token(&store)
}

#[tauri::command]
pub fn mcp_server_regenerate_token(
    state: State<AppState>,
    manager: State<McpServerManager>,
) -> Result<Value, String> {
    let store = state.store.lock().map_err(|e| e.to_string())?;
    let _ = regenerate_token(&store)?;
    manager.status_value(&store)
}

#[tauri::command]
pub fn mcp_server_copy_snippet(
    state: State<AppState>,
    manager: State<McpServerManager>,
    target: String,
) -> Result<(), String> {
    let (config, token, port) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let config = load_config(&store)?;
        let token = if config.require_auth || target == "token" {
            Some(ensure_token(&store)?)
        } else {
            read_token(&store)?
        };
        let active_port = manager.runtime.lock().ok().and_then(|rt| rt.port);
        let port = active_port.unwrap_or(config.port);
        (config, token, port)
    };
    let endpoint = endpoint_for(port);
    let snippet = install::build_snippet(&target, &endpoint, config.require_auth, token.as_deref())?;
    crate::image_actions::write_clipboard_text(snippet)
}

#[tauri::command]
pub fn mcp_server_quick_install(
    state: State<AppState>,
    manager: State<McpServerManager>,
    client: String,
) -> Result<Value, String> {
    let home = dirs::home_dir().ok_or("无法获取用户主目录")?;
    let (endpoint, token) = {
        let store = state.store.lock().map_err(|e| e.to_string())?;
        let config = load_config(&store)?;
        let token = if config.require_auth {
            Some(ensure_token(&store)?)
        } else {
            None
        };
        let active_port = manager.runtime.lock().ok().and_then(|rt| rt.port);
        (endpoint_for(active_port.unwrap_or(config.port)), token)
    };
    install::install_client(&home, &client, &endpoint, token.as_deref())
}

#[tauri::command]
pub fn mcp_server_quick_uninstall(client: String) -> Result<Value, String> {
    let home = dirs::home_dir().ok_or("无法获取用户主目录")?;
    install::uninstall_client(&home, &client)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_origin_validation_block_untrusted_sources() {
        assert!(validate_host("127.0.0.1:19480"));
        assert!(validate_host("localhost:19480"));
        assert!(validate_host("localhost"));
        assert!(validate_host("[::1]:19480"));
        assert!(!validate_host("evil.example:19480"));
        assert!(!validate_host("127.0.0.1.evil.com"));
        assert!(!validate_host(""));

        assert!(validate_origin("tauri://localhost"));
        assert!(validate_origin("http://127.0.0.1:1420"));
        assert!(validate_origin("http://localhost:5173"));
        assert!(validate_origin("https://[::1]:19480"));
        assert!(!validate_origin("https://evil.example"));
        assert!(!validate_origin("not-a-url"));
    }

    #[test]
    fn bearer_verification_and_token_preview() {
        assert!(verify_bearer(Some("Bearer secret-123"), "secret-123"));
        assert!(verify_bearer(Some("bearer secret-123"), "secret-123"));
        assert!(!verify_bearer(Some("Bearer wrong"), "secret-123"));
        assert!(!verify_bearer(Some("Basic secret-123"), "secret-123"));
        assert!(!verify_bearer(None, "secret-123"));

        let tok = generate_token().unwrap();
        assert!(tok.starts_with("perch_mcp_"));
        assert_eq!(tok.len(), 74);
        assert!(token_preview(&tok).contains("••••"));
    }

    #[test]
    fn config_roundtrip_and_port_validation() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("data")).unwrap();
        let defaults = load_config(&store).unwrap();
        assert_eq!(defaults.port, DEFAULT_PORT);
        assert!(!defaults.auto_start);
        assert!(defaults.require_auth);

        assert!(save_config(
            &store,
            &McpServerConfig {
                port: 80,
                auto_start: false,
                require_auth: true,
            }
        )
        .is_err());

        let next = McpServerConfig {
            port: 29480,
            auto_start: true,
            require_auth: false,
        };
        save_config(&store, &next).unwrap();
        let loaded = load_config(&store).unwrap();
        assert_eq!(loaded.port, 29480);
        assert!(loaded.auto_start);
        assert!(!loaded.require_auth);
    }

    #[tokio::test]
    async fn chunked_http_request_decodes_properly() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            read_http_request(&mut sock).await.unwrap().unwrap()
        });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(
                b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
            )
            .await
            .unwrap();
        let req = server.await.unwrap();
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/mcp");
        assert_eq!(req.body, b"hello world");
    }

    #[tokio::test]
    async fn http_parser_rejects_oversized_content_length() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            read_http_request(&mut sock).await
        });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(
                b"POST /mcp HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: 2097152\r\n\r\n",
            )
            .await
            .unwrap();
        assert!(matches!(
            server.await.unwrap(),
            Err(HttpReadError::PayloadTooLarge)
        ));
    }
}
