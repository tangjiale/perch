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
        })
    }
    fn authorized(&self, token: &str) -> bool {
        if token.len() != 64 || !self.enabled {
            return false;
        }
        let hash = digest(token);
        self.devices.iter().any(|d| d.hash == hash)
    }
    fn agent_allowed(&self, token: &str) -> bool {
        self.authorized(token)
            && self
                .devices
                .iter()
                .any(|d| d.agent && d.hash == digest(token))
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
    installation: Option<String>,
    name: String,
    deadline: Instant,
    reply: oneshot::Sender<Value>,
}

struct Service {
    generation: PathBuf,
    entry: credential_vault::Entry,
    identity: Identity,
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
        let identity = match entry.get_password() {
            Ok(raw) => serde_json::from_str(&raw).map_err(|_| "移动服务凭据损坏")?,
            Err(credential_vault::Error::NoEntry) => Identity::create()?,
            Err(e) => return Err(e.to_string()),
        };
        Ok(Self {
            generation: store.generation.clone(),
            entry,
            identity,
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
        let hash = digest(token);
        let index = self
            .identity
            .devices
            .iter()
            .position(|d| d.hash == hash)
            .ok_or(UNAVAILABLE)?;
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
        let replaces = installation.is_some()
            && self
                .identity
                .devices
                .iter()
                .any(|d| d.installation == installation);
        if name.is_empty()
            || name.chars().count() > 64
            || name.chars().any(char::is_control)
            || self
                .code
                .as_ref()
                .is_none_or(|current| current.value != code)
            || (self.identity.devices.len() >= 32 && !replaces)
        {
            return Err("二维码无效、过期或设备数已达上限".into());
        }
        self.code = None;
        let (reply, rx) = oneshot::channel();
        self.pending = Some(Pending {
            id: random()?,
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
        if p.installation.is_some() {
            next.devices.retain(|d| d.installation != p.installation);
        }
        next.devices.push(Device {
            installation: p.installation,
            agent: false,
            id: p.id.clone(),
            name: p.name,
            hash: digest(&token),
            since: chrono::Utc::now().timestamp_millis(),
        });
        self.persist(next)?;
        if p.reply
            .send(json!({"token":token,"owner":self.identity.owner,"deviceId":p.id,"machineName":self.identity.effective_name()}))
            .is_err()
        {
            self.persist(previous)?;
            return Err("手机已断开，请重新扫码".into());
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
        next.devices.retain(|d| d.id != id);
        if next.devices.len() == self.identity.devices.len() {
            return Err("未找到此设备".into());
        }
        self.persist(next)?;
        self.live = None;
        Ok(())
    }
    fn status(&mut self, addresses: &[http::Address]) -> Value {
        self.expire();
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
            "pending":self.pending.as_ref().map(|p|json!({"id":p.id,"name":p.name})),
            "devices":self.identity.devices.iter().map(|d|json!({"id":d.id,"name":d.name,"since":d.since,"agent":d.agent})).collect::<Vec<_>>()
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
