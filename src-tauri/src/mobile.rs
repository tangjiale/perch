//! 默认关闭。监听器、TLS 证书及设备授权按工作空间的数据代隔离。
mod agent;
mod domain;
mod http;

use crate::{credential_vault, storage::Store, AppState};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

const PORT: u16 = 19483;
const PAIR_WAIT: Duration = Duration::from_secs(90);
const RECENT_MS: i64 = 90_000;
const SEEN_FLUSH: Duration = Duration::from_secs(60);
const RETIRED_LIMIT: usize = 64;
const UNAVAILABLE: &str = "移动服务已关闭或工作空间已切换";
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct Active;
impl Drop for Active {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::SeqCst);
    }
}
pub(crate) fn ensure_idle() -> Result<(), String> {
    if ACTIVE.load(Ordering::SeqCst) != 0 {
        return Err("手机正在访问工作空间，请稍后重试".into());
    }
    Ok(())
}

fn random() -> Result<String, String> {
    let mut bytes = [0; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| "无法生成安全随机数")?;
    Ok(hex::encode(bytes))
}
fn digest(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[derive(Clone, Serialize, Deserialize)]
struct Device {
    // 仅用于用户批准后的去重，不作为身份认证或 Agent 授权依据。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    installation: Option<String>,
    #[serde(default)]
    agent: bool,
    id: String,
    name: String,
    hash: String,
    since: i64,
    #[serde(default)]
    last_seen_at: Option<i64>,
}

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
enum AuthFailure {
    Removed,
    Replaced,
    Invalid,
}

// 仅在加密凭据中保留最近失效的摘要，用于解释拒绝原因，绝不据此放行。
#[derive(Clone, Serialize, Deserialize)]
struct RetiredGrant {
    hash: String,
    reason: AuthFailure,
}

#[derive(Clone, Serialize, Deserialize)]
struct Identity {
    #[serde(default, rename = "machineName")]
    machine_name: String,
    enabled: bool,
    owner: String,
    cert: Vec<u8>,
    key: Vec<u8>,
    devices: Vec<Device>,
    #[serde(default)]
    retired: Vec<RetiredGrant>,
}

fn system_name() -> String {
    hostname::get()
        .ok()
        .map(|s| s.to_string_lossy().trim().to_owned())
        .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
        .unwrap_or_else(|| "栖点电脑".to_owned())
}

impl Identity {
    fn effective_name(&self) -> String {
        if self.machine_name.is_empty() {
            system_name()
        } else {
            self.machine_name.clone()
        }
    }

    fn create() -> Result<Self, String> {
        let pair = rcgen::generate_simple_self_signed(vec!["perch.local".to_string()])
            .map_err(|_| "无法生成移动服务证书")?;
        Ok(Self {
            machine_name: String::new(),
            enabled: false,
            owner: uuid::Uuid::now_v7().to_string(),
            cert: pair.cert.der().to_vec(),
            key: pair.signing_key.serialize_der(),
            devices: vec![],
            retired: vec![],
        })
    }
    fn device_index(&self, token: &str) -> Option<usize> {
        if token.len() != 64 || !self.enabled {
            return None;
        }
        let hash = digest(token);
        self.devices.iter().position(|d| d.hash == hash)
    }
    fn authorized(&self, token: &str) -> bool {
        self.device_index(token).is_some()
    }
    fn failure(&self, token: &str) -> Option<AuthFailure> {
        if self.authorized(token) {
            return None;
        }
        let hash = digest(token);
        Some(
            self.retired
                .iter()
                .rev()
                .find(|r| r.hash == hash)
                .map_or(AuthFailure::Invalid, |r| r.reason),
        )
    }
    fn retire(&mut self, id: &str, reason: AuthFailure) -> Result<(), String> {
        let index = self
            .devices
            .iter()
            .position(|d| d.id == id)
            .ok_or("此授权已变更，请刷新设备列表")?;
        let device = self.devices.remove(index);
        self.retired.push(RetiredGrant {
            hash: device.hash,
            reason,
        });
        self.retired
            .drain(..self.retired.len().saturating_sub(RETIRED_LIMIT));
        Ok(())
    }
    fn for_installation(&self, installation: Option<&str>) -> Option<&Device> {
        let key = installation?;
        self.devices
            .iter()
            .find(|d| d.installation.as_deref() == Some(key))
    }
    // 只有前八位用于核对。每次授权都换完整 ID，旧窗口的移除或提权操作不能命中新授权。
    fn next_device_id(
        &self,
        installation: Option<&str>,
        previous: Option<&Device>,
    ) -> Result<String, String> {
        let mut id = random()?;
        if let Some(old) = previous {
            id.replace_range(..8, old.id.get(..8).ok_or("原配对编号无效")?);
        } else if let Some(key) = installation {
            let code = digest(format!("{}:{key}", self.owner));
            id.replace_range(..8, &code[..8]);
        }
        while self.devices.iter().any(|d| {
            Some(d.id.as_str()) != previous.map(|p| p.id.as_str()) && d.id.starts_with(&id[..8])
        }) {
            id = random()?;
        }
        Ok(id)
    }
    fn agent_allowed(&self, token: &str) -> bool {
        self.device_index(token)
            .is_some_and(|i| self.devices[i].agent)
    }
}

struct PairCode {
    value: String,
    expires: Instant,
    // 手选地址只属于本次二维码，轮询或网卡变化不会自动改选其他地址。
    address: Option<String>,
}

struct Pending {
    id: String,
    replaces: Option<String>,
    installation: Option<String>,
    name: String,
    deadline: Instant,
    reply: oneshot::Sender<Value>,
}

struct Service {
    generation: PathBuf,
    entry: credential_vault::Entry,
    identity: Identity,
    seen_entry: credential_vault::Entry,
    seen_flush: Option<Instant>,
    listener: Option<CancellationToken>,
    code: Option<PairCode>,
    pending: Option<Pending>,
    live: Option<crate::meeting_realtime::mobile::Preview>,
}
impl Drop for Service {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Service {
    fn load(store: &Store) -> Result<Self, String> {
        let generation = store
            .generation
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or(UNAVAILABLE)?;
        let entry = credential_vault::entry(&store.workspace_id, "mobile-tls-devices", generation)
            .map_err(|e| e.to_string())?;
        let mut identity: Identity = match entry.get_password() {
            Ok(raw) => serde_json::from_str(&raw).map_err(|_| "移动服务凭据损坏")?,
            Err(credential_vault::Error::NoEntry) => Identity::create()?,
            Err(e) => return Err(e.to_string()),
        };
        let seen_entry =
            credential_vault::entry(&store.workspace_id, "mobile-last-seen", generation)
                .map_err(|e| e.to_string())?;
        // 在线时间独立于授权快照。旧进程刷新时间时不能把已被移除的授权写回。
        if let Some(seen) = seen_entry
            .get_password()
            .ok()
            .and_then(|raw| serde_json::from_str::<BTreeMap<String, i64>>(&raw).ok())
        {
            for device in &mut identity.devices {
                device.last_seen_at = device.last_seen_at.max(seen.get(&device.id).copied());
            }
        }
        Ok(Self {
            generation: store.generation.clone(),
            entry,
            identity,
            seen_entry,
            seen_flush: None,
            listener: None,
            code: None,
            pending: None,
            live: None,
        })
    }
    fn persist(&mut self, next: Identity) -> Result<(), String> {
        let raw = serde_json::to_string(&next).map_err(|_| "设备授权保存失败")?;
        self.entry.set_password(&raw).map_err(|e| e.to_string())?;
        self.identity = next;
        Ok(())
    }
    fn mark_seen(&mut self, index: usize) {
        // 生成中手机每秒可能轮询多次，内存实时更新，凭据库最多每分钟为此写一次。
        self.identity.devices[index].last_seen_at = Some(chrono::Utc::now().timestamp_millis());
        if self.seen_flush.is_none_or(|t| t.elapsed() >= SEEN_FLUSH) {
            self.seen_flush = Some(Instant::now());
            let seen: BTreeMap<_, _> = self
                .identity
                .devices
                .iter()
                .filter_map(|d| d.last_seen_at.map(|t| (&d.id, t)))
                .collect();
            if let Ok(raw) = serde_json::to_string(&seen) {
                let _ = self.seen_entry.set_password(&raw);
            }
        }
    }
    fn rename(&mut self, input: &str) -> Result<(), String> {
        let name = input.trim();
        if name.chars().count() > 64 || name.chars().any(char::is_control) {
            return Err("电脑名称最多 64 个字符，不能包含换行或控制字符".into());
        }
        if self.identity.machine_name != name {
            let mut next = self.identity.clone();
            next.machine_name = name.to_owned();
            self.persist(next)?;
        }
        Ok(())
    }
    fn stop(&mut self) {
        self.live = None;
        if let Some(cancel) = self.listener.take() {
            cancel.cancel();
        }
        self.pending = None;
        self.code = None;
    }
    fn start(&mut self, app: AppHandle) -> Result<(), String> {
        if self.listener.is_some() {
            return Ok(());
        }
        let acceptor = http::tls(&self.identity)?;
        let socket = std::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, PORT))
            .map_err(|_| "无法监听移动端口 19483，请检查端口占用")?;
        socket
            .set_nonblocking(true)
            .map_err(|_| "无法启动移动服务")?;
        let listener = tokio::net::TcpListener::from_std(socket).map_err(|_| "无法启动移动服务")?;
        if !self.identity.enabled {
            let mut next = self.identity.clone();
            next.enabled = true;
            self.persist(next)?;
        }
        let cancel = CancellationToken::new();
        tokio::spawn(http::serve(app, listener, acceptor, cancel.clone()));
        self.listener = Some(cancel);
        Ok(())
    }
    fn expire(&mut self) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.deadline <= Instant::now() || p.reply.is_closed())
        {
            self.pending = None;
        }
        if self
            .code
            .as_ref()
            .is_some_and(|code| code.expires <= Instant::now())
        {
            self.code = None;
        }
    }
    fn issue(&mut self, address: Option<&str>, candidates: &[http::Address]) -> Result<(), String> {
        if self.listener.is_none() {
            return Err(UNAVAILABLE.into());
        }
        let address = address.filter(|s| !s.is_empty());
        if address.is_some_and(|url| !candidates.iter().any(|a| a.url == url)) {
            return Err("所选地址不在当前可用网卡中，请刷新后重选".into());
        }
        self.code = Some(PairCode {
            value: random()?,
            expires: Instant::now() + Duration::from_secs(180),
            address: address.map(str::to_owned),
        });
        self.pending = None;
        Ok(())
    }
    fn installation(value: &str) -> Option<String> {
        (value.len() == 64 && value.bytes().all(|v| v.is_ascii_hexdigit())).then(|| digest(value))
    }
    fn probe(&mut self, token: &str, installation: &str) -> Result<Value, String> {
        let index = self.identity.device_index(token).ok_or(UNAVAILABLE)?;
        // 旧版已授权设备在首次有效重连时补登记。探测不得合并、替换其他设备。
        if let Some(key) = Self::installation(installation) {
            if self.identity.devices[index].installation.is_none()
                && !self
                    .identity
                    .devices
                    .iter()
                    .any(|d| d.installation.as_ref() == Some(&key))
            {
                let mut next = self.identity.clone();
                next.devices[index].installation = Some(key);
                self.persist(next)?;
            }
        }
        Ok(
            json!({"machineName":self.identity.effective_name(), "deviceId":self.identity.devices[index].id}),
        )
    }
    fn request(
        &mut self,
        code: &str,
        name: &str,
        installation: &str,
    ) -> Result<oneshot::Receiver<Value>, String> {
        self.expire();
        let name = name.trim();
        let installation = Self::installation(installation);
        let previous = self.identity.for_installation(installation.as_deref());
        if name.is_empty()
            || name.chars().count() > 64
            || name.chars().any(char::is_control)
            || self
                .code
                .as_ref()
                .is_none_or(|current| current.value != code)
            || (self.identity.devices.len() >= 32 && previous.is_none())
        {
            return Err("二维码无效、过期或设备数已达上限".into());
        }
        let id = self
            .identity
            .next_device_id(installation.as_deref(), previous)?;
        let replaces = previous.map(|d| d.id.clone());
        self.code = None;
        let (reply, rx) = oneshot::channel();
        self.pending = Some(Pending {
            id,
            replaces,
            installation,
            name: name.into(),
            deadline: Instant::now() + PAIR_WAIT,
            reply,
        });
        Ok(rx)
    }
    fn decide(&mut self, id: &str, accept: bool) -> Result<(), String> {
        self.expire();
        if self.pending.as_ref().is_none_or(|p| p.id != id) {
            return Err("配对请求已失效".into());
        }
        let p = self.pending.take().ok_or("配对请求已失效")?;
        if !accept {
            return Ok(());
        }
        let token = random()?;
        let previous = self.identity.clone();
        let mut next = self.identity.clone();
        // 等待确认时旧设备可能被手动移除，或首次重连补齐了安装标识。
        if next
            .for_installation(p.installation.as_deref())
            .map(|d| &d.id)
            != p.replaces.as_ref()
        {
            return Err("配对记录已变更，请重新扫码确认".into());
        }
        if let Some(old) = &p.replaces {
            next.retire(old, AuthFailure::Replaced)?;
        }
        let now = chrono::Utc::now().timestamp_millis();
        next.devices.push(Device {
            installation: p.installation,
            agent: false,
            id: p.id.clone(),
            name: p.name,
            hash: digest(&token),
            since: now,
            last_seen_at: Some(now),
        });
        self.persist(next)?;
        if p.reply
            .send(json!({"token":token,"owner":self.identity.owner,"deviceId":p.id,"machineName":self.identity.effective_name()}))
            .is_err()
        {
            self.persist(previous)?;
            return Err("手机已断开，请重新扫码".into());
        }
        if p.replaces.is_some() {
            self.live = None;
        }
        Ok(())
    }
    fn set_agent(&mut self, id: &str, enabled: bool) -> Result<(), String> {
        let mut next = self.identity.clone();
        let device = next
            .devices
            .iter_mut()
            .find(|d| d.id == id)
            .ok_or("未找到此设备")?;
        device.agent = enabled;
        self.persist(next)
    }
    fn revoke(&mut self, id: &str) -> Result<(), String> {
        let mut next = self.identity.clone();
        next.retire(id, AuthFailure::Removed)?;
        self.persist(next)?;
        self.live = None;
        Ok(())
    }
    fn status(&mut self, addresses: &[http::Address]) -> Value {
        self.expire();
        let now = chrono::Utc::now().timestamp_millis();
        let urls: Vec<_> = addresses.iter().take(8).map(|a| a.url.as_str()).collect();
        let qr = self.code.as_ref().and_then(|code| {
            let selected = match code.address.as_deref() {
                Some(url) => vec![url],
                None if urls.is_empty() => return None,
                None => urls.clone(),
            };
            Some(json!({"urls":selected,"owner":self.identity.owner,
                "pin":digest(&self.identity.cert),"code":code.value}))
        });
        json!({
            "running":self.listener.is_some(), "urls":urls, "addresses":addresses, "qr":qr,
            "qrAddress":self.code.as_ref().and_then(|code|code.address.as_deref()),
            "systemName":system_name(), "machineName":self.identity.machine_name,
            "pending":self.pending.as_ref().map(|p|json!({
                "id":p.id,"name":p.name,
                "replaceCode":p.replaces.as_ref().and_then(|id| id.get(..8)).map(str::to_ascii_uppercase),
            })),
            "devices":self.identity.devices.iter().map(|d|json!({
                "id":d.id,"name":d.name,"since":d.since,"agent":d.agent,
                "lastSeenAt":d.last_seen_at,
                "recentlyOnline":self.listener.is_some() && d.last_seen_at.is_some_and(|seen|
                    (0..=RECENT_MS).contains(&now.saturating_sub(seen))),
            })).collect::<Vec<_>>()
        })
    }
}

#[derive(Default)]
pub(crate) struct Mobile(Mutex<Option<Service>>);
impl Mobile {
    pub(crate) fn stop(&self) {
        if let Ok(mut guard) = self.0.lock() {
            *guard = None;
        }
    }
}

#[tauri::command]
pub(crate) async fn mobile_control(
    app: AppHandle,
    action: String,
    id: Option<String>,
    machine_name: Option<String>,
    address: Option<String>,
) -> Result<Value, String> {
    control(
        app,
        &action,
        id.as_deref().unwrap_or(""),
        machine_name.as_deref(),
        address.as_deref(),
    )
}
fn control(
    app: AppHandle,
    action: &str,
    id: &str,
    machine_name: Option<&str>,
    address: Option<&str>,
) -> Result<Value, String> {
    let addresses = http::addresses();
    let state = app.state::<AppState>();
    let store = state.store.lock().map_err(|_| UNAVAILABLE)?;
    let manager = app.state::<Mobile>();
    let mut guard = manager.0.lock().map_err(|_| UNAVAILABLE)?;
    if guard
        .as_ref()
        .is_none_or(|s| s.generation != store.generation)
    {
        *guard = Some(Service::load(&store)?);
    }
    let service = guard.as_mut().ok_or(UNAVAILABLE)?;
    match action {
        "resume" if service.identity.enabled => service.start(app.clone())?,
        "resume" | "status" => {}
        "start" => service.start(app.clone())?,
        "name" => service.rename(machine_name.ok_or("缺少电脑名称")?)?,
        "stop" => {
            let mut next = service.identity.clone();
            next.enabled = false;
            service.persist(next)?;
            service.stop();
        }
        "issue" if addresses.is_empty() => return Err("未发现可用地址，请检查网络并刷新".into()),
        "issue" => service.issue(address, &addresses)?,
        "cancel" => {
            service.code = None;
            service.pending = None;
        }
        "approve" | "reject" => service.decide(id, action == "approve")?,
        "revoke" => service.revoke(id)?,
        "agent-enable" | "agent-disable" => service.set_agent(id, action == "agent-enable")?,
        _ => return Err("未知操作".into()),
    }
    Ok(service.status(&addresses))
}
pub(crate) fn resume(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        if control(app, "resume", "", None, None).is_err() {
            eprintln!("移动服务未能自动启动，请检查设置。");
        }
    });
}
