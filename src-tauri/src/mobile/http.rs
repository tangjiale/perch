use super::*;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
    Request, Response, StatusCode,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use std::{convert::Infallible, net::IpAddr, sync::Arc};
use tauri::Emitter;
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};
use tokio_rustls::{
    rustls::{
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
        ServerConfig,
    },
    TlsAcceptor,
};

fn tailscale(ip: std::net::Ipv4Addr) -> bool {
    let [first, second, _, _] = ip.octets();
    first == 100 && (64..=127).contains(&second)
}
fn allowed(ip: std::net::Ipv4Addr) -> bool {
    ip.is_private() || ip.is_link_local() || tailscale(ip)
}
#[derive(Serialize)]
pub(super) struct Address {
    pub(super) url: String,
    ip: std::net::Ipv4Addr,
    interface: String,
    tailnet: bool,
}

fn ordered(interfaces: impl Iterator<Item = (std::net::Ipv4Addr, String)>) -> Vec<Address> {
    let mut addrs: Vec<_> = interfaces
        .filter(|(ip, name)| allowed(*ip) && !name.trim().is_empty())
        .map(|(ip, interface)| Address {
            url: format!("https://{ip}:{PORT}"),
            ip,
            interface,
            tailnet: tailscale(ip),
        })
        .collect();
    addrs.sort_by(|a, b| {
        let priority = |a: &Address| {
            if a.ip.is_link_local() {
                3
            } else if a.tailnet {
                1
            } else if a.ip.octets()[0] == 192 {
                0
            } else {
                2
            }
        };
        (priority(a), a.ip, &a.interface).cmp(&(priority(b), b.ip, &b.interface))
    });
    addrs.dedup_by_key(|a| a.ip);
    // 全部地址供手选，自动二维码最多八个，优先保留局域网和组网地址各一个。
    if let Some(i) = addrs.iter().position(|a| a.tailnet) {
        if i > 1 {
            let addr = addrs.remove(i);
            addrs.insert(1, addr);
        } else if i == 0 {
            if let Some(j) = addrs.iter().position(|a| a.ip.is_private()) {
                let addr = addrs.remove(j);
                addrs.insert(0, addr);
            }
        }
    }
    addrs
}
pub(super) fn addresses() -> Vec<Address> {
    ordered(
        if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|iface| match iface.ip() {
                IpAddr::V4(ip) if iface.is_oper_up() => Some((ip, iface.name)),
                _ => None,
            }),
    )
}
pub(super) fn tls(identity: &Identity) -> Result<TlsAcceptor, String> {
    let config = ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(identity.cert.clone())],
            PrivatePkcs8KeyDer::from(identity.key.clone()).into(),
        )
        .map_err(|_| "移动服务证书无效")?;
    Ok(TlsAcceptor::from(Arc::new(config)))
}

type Reply = Response<Full<Bytes>>;
fn reply(status: StatusCode, data: Value) -> Reply {
    let mut res = Response::new(Full::new(Bytes::from(data.to_string())));
    *res.status_mut() = status;
    res.headers_mut().insert(
        "content-type",
        "application/json; charset=utf-8".parse().unwrap(),
    );
    res.headers_mut()
        .insert("cache-control", "no-store".parse().unwrap());
    res
}
fn error(status: StatusCode, message: &str) -> Reply {
    reply(status, json!({"error":message}))
}

pub(super) async fn serve<R: tauri::Runtime>(
    app: AppHandle<R>,
    listener: TcpListener,
    tls: TlsAcceptor,
    cancel: CancellationToken,
) {
    let slots = Arc::new(Semaphore::new(12));
    loop {
        let incoming = tokio::select! {biased; _=cancel.cancelled()=>break, incoming=listener.accept()=>incoming};
        let Ok((socket, peer)) = incoming else {
            tokio::time::sleep(Duration::from_millis(250)).await;
            continue;
        };
        if !matches!(peer.ip(),IpAddr::V4(ip) if allowed(ip)||ip.is_loopback()) {
            continue;
        }
        let Ok(slot) = slots.clone().try_acquire_owned() else {
            continue;
        };
        let (app, tls, stop) = (app.clone(), tls.clone(), cancel.clone());
        tokio::spawn(async move {
            let _slot = slot;
            let Ok(Ok(stream)) = timeout(Duration::from_secs(6), tls.accept(socket)).await else {
                return;
            };
            let svc = service_fn(move |req| {
                let (app, stop) = (app.clone(), stop.clone());
                async move { Ok::<_, Infallible>(handle(app, req, stop).await) }
            });
            // 限制慢连接。写入另起任务，断网不取消已经发往禅道的写请求。
            let mut builder = http1::Builder::new();
            builder
                .keep_alive(false)
                .timer(TokioTimer::new())
                .header_read_timeout(Duration::from_secs(8))
                .max_buf_size(32768);
            let _ = timeout(
                Duration::from_secs(150),
                builder.serve_connection(TokioIo::new(stream), svc),
            )
            .await;
        });
    }
}

pub(super) fn with_service<T, R: tauri::Runtime>(
    app: &AppHandle<R>,
    stop: &CancellationToken,
    op: impl FnOnce(&mut Service, &Store) -> Result<T, String>,
) -> Result<T, String> {
    let state = app.state::<AppState>();
    let store = state.store.lock().map_err(|_| UNAVAILABLE)?;
    let manager = app.state::<Mobile>();
    let mut guard = manager.0.lock().map_err(|_| UNAVAILABLE)?;
    let s = guard
        .as_mut()
        .filter(|s| {
            s.generation == store.generation && s.listener.is_some() && !stop.is_cancelled()
        })
        .ok_or(UNAVAILABLE)?;
    op(s, &store)
}
async fn handle<R: tauri::Runtime>(
    app: AppHandle<R>,
    req: Request<Incoming>,
    stop: CancellationToken,
) -> Reply {
    use StatusCode as S;
    let path = req.uri().path().to_owned();
    if req.method() != hyper::Method::POST
        || req.headers().contains_key("origin")
        || !req
            .headers()
            .get("content-type")
            .and_then(|h| h.to_str().ok())
            .is_some_and(|v| {
                v.split(';')
                    .next()
                    .is_some_and(|t| t.trim().eq_ignore_ascii_case("application/json"))
            })
    {
        return error(S::BAD_REQUEST, "仅支持 JSON POST");
    }
    let token = req
        .headers()
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("")
        .to_owned();
    let pair = path == "/pair";
    if !pair {
        match with_service(&app, &stop, |s, _| Ok(s.identity.failure(&token))) {
            Ok(None) => {}
            Ok(Some(reason)) => {
                return reply(
                    S::UNAUTHORIZED,
                    json!({"error":"请重新配对","reason":reason}),
                );
            }
            Err(_) => return error(S::SERVICE_UNAVAILABLE, UNAVAILABLE),
        }
    }
    let limit = match path.as_str() {
        "/pair" => 2048,
        "/chunk" => 920_000,
        "/agent/send" => 28 * 1024 * 1024,
        "/save" | "/delete" => 36 * 1024 * 1024,
        _ => 2 * 1024 * 1024,
    };
    let Ok(Ok(bytes)) = timeout(
        Duration::from_secs(30),
        Limited::new(req.into_body(), limit).collect(),
    )
    .await
    else {
        return error(S::PAYLOAD_TOO_LARGE, "请求超时或内容过大");
    };
    let Ok(body) = serde_json::from_slice::<Value>(&bytes.to_bytes()) else {
        return error(S::BAD_REQUEST, "请求格式无效");
    };
    if pair {
        let Ok(rx) = with_service(&app, &stop, |s, _| {
            s.request(
                crate::data::text(&body, "code"),
                crate::data::text(&body, "name"),
                crate::data::text(&body, "installation"),
            )
        }) else {
            return error(S::FORBIDDEN, "二维码无效或已失效，请重新扫码");
        };
        // 只发通知，授权信息由主窗口重新查询，配对码和令牌不广播。
        let _ = app.emit("mobile-pairing-changed", ());
        let response = match timeout(PAIR_WAIT, rx).await {
            Ok(Ok(value)) if !stop.is_cancelled() => reply(S::OK, value),
            _ => error(S::FORBIDDEN, "电脑未批准配对或请求超时"),
        };
        let _ = app.emit("mobile-pairing-changed", ());
        return response;
    }
    // 读完请求体后再次核验授权，并在持有工作空间锁期间登记，阻止还原竞态。
    let probe = path == "/list" && body["probe"] == true;
    let Ok((active, generation, workspace, probe_reply)) = with_service(&app, &stop, |s, store| {
        let index = s.identity.device_index(&token).ok_or(UNAVAILABLE)?;
        if ACTIVE.fetch_add(1, Ordering::SeqCst) >= 4 {
            drop(Active);
            return Err("busy".into());
        }
        s.mark_seen(index);
        Ok((
            Active,
            s.generation.clone(),
            store.workspace_id.clone(),
            probe
                .then(|| s.probe(&token, crate::data::text(&body, "installation")))
                .transpose()?,
        ))
    }) else {
        return error(S::SERVICE_UNAVAILABLE, "服务繁忙或授权失效");
    };
    // 重连探测只校验通道和授权，不加载完整任务列表。
    if let Some(value) = probe_reply {
        return reply(S::OK, value);
    }
    if path.starts_with("/agent/") {
        let result = tokio::task::spawn_blocking(move || {
            let _active = active;
            agent::dispatch(&app, &stop, &token, &path, &body)
        })
        .await;
        return match result {
            Ok(Ok(value)) => reply(S::OK, value),
            Ok(Err(reason)) => match reason.as_str() {
                "agent-disabled" => error(S::FORBIDDEN, "请在电脑上允许此手机访问 Agent"),
                "no-agent" => error(S::UNPROCESSABLE_ENTITY, "请在电脑上检查 Agent 连接"),
                _ => error(S::CONFLICT, "会话已变更或操作未确认，请刷新核对"),
            },
            Err(_) => error(S::INTERNAL_SERVER_ERROR, "操作未确认，请刷新核对"),
        };
    }
    if path == "/live-transcript" {
        let _guard = active;
        return match with_service(&app, &stop, |s, store| {
            if !s.identity.authorized(&token) {
                return Err(UNAVAILABLE.into());
            }
            crate::meeting_realtime::mobile::poll(&app, store, &mut s.live, &body)
        }) {
            Ok(value) => reply(S::OK, value),
            Err(_) => error(S::CONFLICT, "实时转录暂不可用"),
        };
    }
    let task = tokio::spawn(async move {
        let _guard = active;
        let kind = if path == "/finish" {
            "meeting"
        } else {
            crate::data::text(&body, "kind")
        };
        let update = json!({
            "workspaceId":workspace,
            "generationId":generation.file_name().and_then(|s| s.to_str()),
            "kind":kind,
        });
        let result = domain::dispatch(app.state::<AppState>(), &path, body).await;
        if let ("/finish", Ok(value)) = (path.as_str(), &result) {
            if let (Some(id), Some(revision)) = (value["id"].as_str(), value["revision"].as_i64()) {
                let _ = with_service(&app, &stop, |s, _| {
                    if s.live.as_ref().is_some_and(|live| live.meeting == id) {
                        s.live = None;
                    }
                    Ok(())
                });
                let id = id.to_owned();
                let handle = app.clone();
                let update = update.clone();
                tokio::spawn(async move {
                    static SLOTS: Semaphore = Semaphore::const_new(1);
                    let Ok(permit) = SLOTS.acquire().await else {
                        return;
                    };
                    let _ = tokio::task::spawn_blocking(move || {
                        let _permit = permit;
                        match crate::meeting_realtime::replay::transcribe_upload(
                            &handle, generation, id, revision,
                        ) {
                            Ok(true) => {
                                let _ = handle.emit("mobile-updated", update);
                            }
                            Ok(false) => {}
                            Err(_) => {
                                eprintln!("手机会议已保存，本机转录未完成，可在会议助手重试。")
                            }
                        }
                    })
                    .await;
                });
            }
        }
        if result.is_ok() && matches!(path.as_str(), "/save" | "/delete" | "/finish") {
            let _ = app.emit("mobile-updated", update);
        }
        result
    });
    match task.await {
        Ok(Ok(data)) => reply(S::OK, data),
        Ok(Err(message)) => error(S::CONFLICT, &message),
        Err(_) => error(S::INTERNAL_SERVER_ERROR, "处理失败，请刷新核对后再操作"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mobile::domain::dispatch;
    use std::net::Ipv4Addr;
    use tauri::test::MockRuntime;

    #[test]
    fn qr_keeps_lan_and_tailnet_and_excludes_public_addresses() {
        for (s, ok) in [
            ("100.63.255.255", false),
            ("100.64.0.0", true),
            ("100.127.255.255", true),
            ("100.128.0.0", false),
            ("127.0.0.1", false),
            ("8.8.8.8", false),
        ] {
            assert_eq!(allowed(s.parse().unwrap()), ok)
        }
        let ips = (1..=12)
            .map(|n| Ipv4Addr::new(192, 168, 1, n))
            .chain([Ipv4Addr::new(100, 65, 0, 1)]);
        let addresses = ordered(ips.map(|ip| (ip, "test0".to_owned())));
        assert_eq!(addresses.len(), 13);
        assert_eq!(addresses[0].url, "https://192.168.1.1:19483");
        assert_eq!(addresses[1].url, "https://100.65.0.1:19483");
        assert!(addresses[1].tailnet);
        assert!(!addresses[0].tailnet);
    }

    fn fixture() -> (tempfile::TempDir, tauri::App<MockRuntime>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open_at(dir.path().join("temp")).unwrap();
        let app = tauri::test::mock_app();
        app.manage(AppState {
            store: Mutex::new(store),
        });
        app.manage(Mobile::default());
        app.manage(crate::agent_hub::AgentHubManager::default());
        (dir, app)
    }
    #[test]
    fn name_is_optional_persistent_and_can_restore_system_default() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let service = Service::load(&store).unwrap();
        let mut old = serde_json::to_value(&service.identity).unwrap();
        old.as_object_mut().unwrap().remove("machineName");
        service.entry.set_password(&old.to_string()).unwrap();
        let mut loaded = Service::load(&store).unwrap();
        assert!(loaded.identity.machine_name.is_empty());
        assert_eq!(loaded.identity.owner, service.identity.owner);
        assert!(!loaded.identity.effective_name().is_empty());
        loaded.rename(&"名".repeat(64)).unwrap();
        assert!(loaded.rename(&"名".repeat(65)).is_err());
        assert!(loaded.rename("电脑\n名称").is_err());
        loaded.rename("  测试电脑  ").unwrap();
        let mut restored = Service::load(&store).unwrap();
        assert_eq!(restored.status(&[])["machineName"], "测试电脑");
        assert_eq!(restored.identity.effective_name(), "测试电脑");
        assert_eq!(restored.identity.cert, service.identity.cert);
        restored.rename("  ").unwrap();
        let mut auto = Service::load(&store).unwrap();
        let status = auto.status(&[]);
        assert_eq!(status["machineName"], "");
        assert_eq!(status["systemName"], auto.identity.effective_name());
    }

    #[test]
    fn approved_installation_replaces_only_its_own_token() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let mut service = Service::load(&store).unwrap();
        service.listener = Some(CancellationToken::new());
        service.identity.enabled = true;
        let pair = |s: &mut Service, install: &str, accept| {
            s.issue(None, &[]).unwrap();
            let code = s.code.as_ref().unwrap().value.clone();
            let mut reply = s.request(&code, "iPhone", install).unwrap();
            let id = s.pending.as_ref().unwrap().id.clone();
            s.decide(&id, accept).unwrap();
            reply.try_recv().ok()
        };
        let first = pair(&mut service, "", true).unwrap();
        let second = pair(&mut service, "", true).unwrap();
        let token = first["token"].as_str().unwrap();
        let install = random().unwrap();
        service
            .set_agent(first["deviceId"].as_str().unwrap(), true)
            .unwrap();
        assert_eq!(
            service.probe(token, &install).unwrap()["deviceId"],
            first["deviceId"]
        );
        assert!(service.identity.agent_allowed(token));
        assert!(pair(&mut service, &install, false).is_none());
        assert!(service.identity.authorized(token));
        let renewed = pair(&mut service, &install, true).unwrap();
        let mut saved = Service::load(&store).unwrap();
        let old_id = first["deviceId"].as_str().unwrap();
        let new_id = renewed["deviceId"].as_str().unwrap();
        assert_eq!(&old_id[..8], &new_id[..8]);
        assert_ne!(old_id, new_id);
        assert!(saved.set_agent(old_id, true).is_err());
        assert!(saved.revoke(old_id).is_err());
        assert_eq!(saved.identity.devices.len(), 2);
        assert!(!saved.identity.authorized(token));
        assert_eq!(saved.identity.failure(token), Some(AuthFailure::Replaced));
        assert!(saved.identity.authorized(second["token"].as_str().unwrap()));
        let next = renewed["token"].as_str().unwrap();
        assert!(saved.identity.authorized(next));
        assert!(!saved.identity.agent_allowed(next));
        assert!(!saved.status(&[]).to_string().contains(&install));
        assert!(saved.probe("invalid", &install).is_err());
        saved.revoke(new_id).unwrap();
        let saved = Service::load(&store).unwrap();
        assert_eq!(saved.identity.failure(next), Some(AuthFailure::Removed));
        assert_eq!(saved.identity.failure(token), Some(AuthFailure::Replaced));
        assert_eq!(
            saved.identity.failure("unknown"),
            Some(AuthFailure::Invalid)
        );
        assert!(saved.identity.authorized(second["token"].as_str().unwrap()));
    }

    #[test]
    fn stable_code_survives_service_restart_and_reapproval() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let install = random().unwrap();
        let request = |s: &mut Service| {
            s.issue(None, &[]).unwrap();
            let code = s.code.as_ref().unwrap().value.clone();
            let rx = s.request(&code, "iPhone", &install).unwrap();
            (s.pending.as_ref().unwrap().id.clone(), rx)
        };
        let mut s = Service::load(&store).unwrap();
        s.identity.enabled = true;
        s.listener = Some(CancellationToken::new());
        let (id, mut rx) = request(&mut s);
        assert!(s.status(&[])["pending"]["replaceCode"].is_null());
        s.decide(&id, true).unwrap();
        let first = rx.try_recv().unwrap();
        let token = first["token"].as_str().unwrap();
        s.set_agent(&id, true).unwrap();
        drop(s);

        let mut s = Service::load(&store).unwrap();
        s.listener = Some(CancellationToken::new());
        assert!(s.identity.agent_allowed(token));
        assert_eq!(s.probe(token, &install).unwrap()["deviceId"], id);
        let (renewal, _rx) = request(&mut s);
        assert_eq!(
            s.status(&[])["pending"]["replaceCode"],
            id[..8].to_uppercase()
        );
        assert_eq!(renewal[..8], id[..8]);
        s.revoke(&id).unwrap();
        // 确认弹框打开时撤销旧设备，晚到的批准不能恢复授权。
        assert!(s.decide(&renewal, true).is_err());
        assert!(s.identity.devices.is_empty());
        let (next, mut rx) = request(&mut s);
        s.decide(&next, true).unwrap();
        assert_eq!(next[..8], id[..8]);
        assert_ne!(next, id);
        let replacement = rx.try_recv().unwrap();
        assert!(s
            .identity
            .authorized(replacement["token"].as_str().unwrap()));
        assert!(!s.identity.authorized(token));
        assert_eq!(s.identity.devices.len(), 1);
        assert!(!s.identity.devices[0].agent);

        // 另一台同名手机即使候选短编号冲突，也应分配独立编号。
        let another = random().unwrap();
        let key = Service::installation(&another).unwrap();
        let candidate = digest(format!("{}:{key}", s.identity.owner));
        s.identity.devices[0].id.replace_range(..8, &candidate[..8]);
        s.issue(None, &[]).unwrap();
        let code = s.code.as_ref().unwrap().value.clone();
        let _other = s.request(&code, "iPhone", &another).unwrap();
        let other_id = s.pending.as_ref().unwrap().id.clone();
        assert_ne!(other_id[..8], candidate[..8]);
        s.decide(&other_id, true).unwrap();
        assert_eq!(s.identity.devices.len(), 2);
    }

    #[test]
    fn recent_activity_is_throttled_and_independent_of_authorization() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let store = state.store.lock().unwrap();
        let mut s = Service::load(&store).unwrap();
        s.listener = Some(CancellationToken::new());
        s.identity.enabled = true;
        s.issue(None, &[]).unwrap();
        let code = s.code.as_ref().unwrap().value.clone();
        let mut rx = s.request(&code, "iPhone", "").unwrap();
        let id = s.pending.as_ref().unwrap().id.clone();
        s.decide(&id, true).unwrap();
        let grant = rx.try_recv().unwrap();
        let token = grant["token"].as_str().unwrap();
        // 无时间信息的旧版授权仍能正常加载。
        let mut legacy = serde_json::to_value(&s.identity).unwrap();
        legacy.as_object_mut().unwrap().remove("retired");
        legacy["devices"][0]
            .as_object_mut()
            .unwrap()
            .remove("last_seen_at");
        s.entry.set_password(&legacy.to_string()).unwrap();
        let mut s = Service::load(&store).unwrap();
        s.listener = Some(CancellationToken::new());
        assert!(s.status(&[])["devices"][0]["lastSeenAt"].is_null());
        s.mark_seen(s.identity.device_index(token).unwrap());
        let status = s.status(&[]);
        assert_eq!(status["devices"][0]["recentlyOnline"], true);
        assert!(!status.to_string().contains(&digest(token)));
        let flush = s.seen_flush;
        s.mark_seen(0);
        assert_eq!(s.seen_flush, flush);
        s.identity.devices[0].last_seen_at = Some(1);
        assert_eq!(s.status(&[])["devices"][0]["recentlyOnline"], false);
        let mut reopened = Service::load(&store).unwrap();
        assert_eq!(
            reopened.status(&[])["devices"][0]["lastSeenAt"],
            status["devices"][0]["lastSeenAt"]
        );
        assert_eq!(reopened.status(&[])["devices"][0]["recentlyOnline"], false);
        reopened.revoke(&id).unwrap();
        s.seen_flush = None;
        s.mark_seen(0);
        assert!(!Service::load(&store).unwrap().identity.authorized(token));
    }

    #[test]
    fn manual_address_is_validated_and_survives_polling() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let mut service = Service::load(&state.store.lock().unwrap()).unwrap();
        let ips = (1..=10)
            .map(|n| (Ipv4Addr::new(192, 168, 0, n), "en0".to_owned()))
            .chain([
                (Ipv4Addr::new(100, 64, 5, 6), "utun1".to_owned()),
                (Ipv4Addr::LOCALHOST, "lo0".to_owned()),
                (Ipv4Addr::new(8, 8, 8, 8), "test".to_owned()),
                (Ipv4Addr::new(192, 168, 0, 1), "en1".to_owned()),
            ]);
        let candidates = ordered(ips);
        assert_eq!(candidates.len(), 11);
        assert!(service.issue(None, &candidates).is_err());
        service.listener = Some(CancellationToken::new());
        let initial = service.status(&candidates);
        assert!(initial["qr"].is_null());
        assert_eq!(
            initial["addresses"][1],
            json!({
                "url":"https://100.64.5.6:19483","interface":"utun1","ip":"100.64.5.6","tailnet":true
            })
        );
        let selected = &candidates[10].url;
        service.issue(Some(selected), &candidates).unwrap();
        let qr = service.status(&candidates)["qr"].clone();
        assert_eq!(qr["urls"], json!([selected]));
        assert_eq!(service.status(&candidates[10..])["qrAddress"], *selected);
        for invalid in [
            "https://192.168.0.111:19483",
            "http://192.168.0.1:19483",
            "https://100.64.5.6:19483/",
        ] {
            assert!(service.issue(Some(invalid), &candidates).is_err());
        }
        assert!(service.status(&candidates[..3])["qr"] == qr);
        for address in [None, Some("")] {
            service.issue(address, &candidates).unwrap();
            let status = service.status(&candidates);
            assert!(status["qrAddress"].is_null());
            assert_eq!(status["qr"]["urls"], status["urls"]);
            assert_eq!(status["urls"].as_array().unwrap().len(), 8);
        }
        service.stop();
        assert!(service.status(&candidates)["qr"].is_null());
    }

    // 由 Rust 启动真实 TLS 监听器与 Flutter 测试进程，仅使用回环地址及临时工作空间。
    #[tokio::test]
    #[ignore = "需要 PATH 中的 Flutter SDK 及 mobile 依赖"]
    async fn flutter_desktop_roundtrip() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let mut service = Service::load(&state.store.lock().unwrap()).unwrap();
        // 默认不访问模型。显式指定合成语音时使用隔离 HOME 中的测试模型。
        let speech = if std::env::var_os("PERCH_TEST_LIVE_PCM").is_some() {
            json!({"mode":"local","localSpeakerDiarization":std::env::var_os("PERCH_TEST_LIVE_SPEAKERS").is_some()})
        } else {
            json!({"mode":"api","modelId":"fixture"})
        };
        state
            .store
            .lock()
            .unwrap()
            .conn
            .lock()
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO settings(key,value) VALUES('meeting-speech',?1)",
                [speech.to_string()],
            )
            .unwrap();
        service.identity.enabled = true;
        service.rename("测试电脑").unwrap();
        #[cfg(unix)]
        let desktop_chat = {
            use crate::agent_hub::store;
            use std::{io::Write, os::unix::fs::OpenOptionsExt};
            let root = _dir.path().join("agent-project");
            std::fs::create_dir(&root).unwrap();
            let binary = _dir.path().join("mock-claude");
            let mut file = std::fs::OpenOptions::new()
                .create_new(true)
                .write(true)
                .mode(0o700)
                .open(&binary)
                .unwrap();
            file.write_all(
                r#"#!/bin/sh
# 当前 Claude 协议保持 stdin 打开以响应权限请求，只读取初始化与首条消息。
IFS= read -r init || exit 1
IFS= read -r prompt || exit 1
echo '{"type":"assistant","message":{"model":"test-actual","content":[]}}'
echo '{"type":"content_block_delta","delta":{"text":"模拟回复"}}'
sleep 0.6
echo '{"type":"result","result":"模拟回复","usage":{"input_tokens":61,"output_tokens":7}}'
"#
                .as_bytes(),
            )
            .unwrap();
            let guard = state.store.lock().unwrap();
            store::ensure_default_connections(&guard).unwrap();
            guard
                .conn
                .lock()
                .unwrap()
                .execute(
                    "UPDATE agent_hub_connections SET enabled=(id='claude'), binary_path=?1",
                    [binary.to_str().unwrap()],
                )
                .unwrap();
            store::save_models_cache(
                &guard,
                &[crate::agent_hub::types::AgentHubModel {
                    id: "test-requested".into(),
                    display_name: "测试模型".into(),
                    description: None,
                    connection_id: "claude".into(),
                    agent_type: "claude".into(),
                    provider_label: "测试".into(),
                    effort_levels: vec!["high".into()],
                    supports_fast: false,
                    is_default: true,
                    source: "test".into(),
                }],
            )
            .unwrap();
            let mut prefs = store::read_usage_preferences(&guard);
            prefs.default_connection_id = Some("claude".into());
            store::save_usage_preferences(&guard, prefs).unwrap();
            guard.conn.lock().unwrap().execute(
                "INSERT INTO agent_hub_usage_snapshots(id,connection_id,account_key,metric_kind,window_key,window_label,value,status,observed_at)
                 VALUES('snapshot','claude','private-account','quota_used_percent','primary','5h',32,'fresh',123)", []
            ).unwrap();
            let project =
                store::upsert_project(&guard, root.to_str().unwrap(), Some("模拟项目"), None)
                    .unwrap();
            store::create_conversation(
                &guard,
                &project.id,
                "电脑发起",
                None,
                Some("direct"),
                Some("claude"),
                Some("test-requested"),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            )
            .unwrap()
            .id
        };
        #[cfg(unix)]
        let stream = {
            use crate::agent_hub::{self, AgentHubManager};
            use tauri::Listener;
            let file = agent_hub::agent_hub_save_attachment(
                app.state(),
                desktop_chat.clone(),
                "说明.txt".into(),
                None,
                Some("YWJj".into()),
                None,
            )
            .unwrap();
            let input = serde_json::from_value(json!({
                "conversationId":desktop_chat,"clientRequestId":"fixture-pc",
                "attachments":[file],
                "content":"电脑提问","connectionId":"claude","modelId":"test-requested"
            }))
            .unwrap();
            agent_hub::start_turn(app.handle().clone(), input, |_| Ok(())).unwrap();
            timeout(Duration::from_secs(6), async {
                while app.state::<AgentHubManager>().active_run_count() != 0 {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            })
            .await
            .unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            app.listen("agent-hub-event", move |e| {
                let event: Value = serde_json::from_str(e.payload()).unwrap();
                tx.send(event).unwrap();
            });
            rx
        };
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let stop = CancellationToken::new();
        service.listener = Some(stop.clone());
        service.issue(None, &[]).unwrap();
        let qr = json!({
            "urls":[format!("https://{}", socket.local_addr().unwrap())],
            "owner":service.identity.owner, "pin":digest(&service.identity.cert),
            "code":service.code.as_ref().unwrap().value
        });
        let acceptor = tls(&service.identity).unwrap();
        let manager = app.state::<Mobile>();
        *manager.0.lock().unwrap() = Some(service);
        let worker = tokio::spawn(serve(app.handle().clone(), socket, acceptor, stop.clone()));
        let mut client = tokio::process::Command::new(if cfg!(windows) {
            "flutter.bat"
        } else {
            "flutter"
        })
        .current_dir(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../mobile"))
        .args([
            "test",
            "--no-pub",
            "-r",
            "expanded",
            "test/desktop_integration.dart",
        ])
        .env("PERCH_TEST_QR", qr.to_string())
        .env("PERCH_TEST_AGENT", cfg!(unix).to_string())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
        let result = timeout(Duration::from_secs(60), async {
            loop {
                if let Some(exit) = client.try_wait().unwrap() {
                    return exit;
                }
                let pending = manager
                    .0
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|s| s.pending.as_ref().map(|p| p.id.clone()));
                if let Some(id) = pending {
                    with_service(app.handle(), &stop, |s, _| {
                        s.decide(&id, true)?;
                        s.set_agent(&id, true)
                    })
                    .unwrap();
                    return client.wait().await.unwrap();
                }
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
        })
        .await
        .unwrap();
        manager.stop();
        worker.await.unwrap();
        assert!(result.success(), "Flutter 客户端联调失败");
        #[cfg(unix)]
        {
            let events: Vec<_> = stream.try_iter().collect();
            assert!(events.iter().any(|e| e["eventType"] == "run.started"
                && e["payload"]["userMessage"]["content"] == "联调问题"));
            assert!(events
                .iter()
                .any(|e| e["eventType"] == "message.delta" && e["seq"] == 1));
            assert!(events
                .iter()
                .any(|e| e["eventType"] == "run.completed" && e["conversationId"] == desktop_chat));
            let guard = state.store.lock().unwrap();
            let messages = crate::agent_hub::store::list_messages(&guard, &desktop_chat).unwrap();
            assert_eq!(messages.len(), 4);
            assert_eq!(messages[2].content, "联调问题");
        }
    }

    #[tokio::test]
    async fn tls_pair_once_persist_and_revoke() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let mut service = Service::load(&state.store.lock().unwrap()).unwrap();
        let mut next = service.identity.clone();
        next.enabled = true;
        next.machine_name = "测试电脑".into();
        service.persist(next).unwrap();
        let cert = service.identity.cert.clone();
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = socket.local_addr().unwrap();
        let cancel = CancellationToken::new();
        service.listener = Some(cancel.clone());
        service.issue(None, &[]).unwrap();
        let code = service.code.as_ref().unwrap().value.clone();
        let tls = tls(&service.identity).unwrap();
        let manager = app.state::<Mobile>();
        *manager.0.lock().unwrap() = Some(service);
        let worker = tokio::spawn(serve(app.handle().clone(), socket, tls, cancel.clone()));
        let client = reqwest::Client::builder()
            .no_proxy()
            .resolve("perch.local", addr)
            .tls_info(true)
            .tls_built_in_root_certs(false)
            .add_root_certificate(reqwest::Certificate::from_der(&cert).unwrap())
            .timeout(Duration::from_secs(5))
            .build()
            .unwrap();
        let url = format!("https://perch.local:{}", addr.port());
        let list = || {
            client
                .post(format!("{url}/list"))
                .json(&json!({"kind":"task"}))
        };
        let res = list().send().await.unwrap();
        assert_eq!(res.status(), 401);
        let image = |kind: &str| {
            client
                .post(format!("{url}/{kind}-image"))
                .json(&json!({"id":"t","source":"{1.png}"}))
        };
        for kind in ["task", "bug"] {
            assert_eq!(image(kind).send().await.unwrap().status(), 401);
        }
        assert_eq!(
            digest(
                res.extensions()
                    .get::<reqwest::tls::TlsInfo>()
                    .unwrap()
                    .peer_certificate()
                    .unwrap()
            ),
            digest(&cert)
        );
        assert_eq!(res.json::<Value>().await.unwrap()["reason"], "invalid");
        let pair = || {
            client
                .post(format!("{url}/pair"))
                .json(&json!({"name":"测试手机","code":code}))
                .send()
        };
        let (changed, mut events) = tokio::sync::mpsc::unbounded_channel();
        let listener = app.listen("mobile-pairing-changed", move |event| {
            let _ = changed.send(event.payload().to_owned());
        });
        let task = tokio::spawn(pair());
        assert_eq!(
            timeout(Duration::from_secs(4), events.recv())
                .await
                .unwrap()
                .as_deref(),
            Some("null")
        );
        let id = timeout(Duration::from_secs(4), async {
            loop {
                if let Some(p) = manager.0.lock().unwrap().as_ref().unwrap().pending.as_ref() {
                    break p.id.clone();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(!task.is_finished());
        assert_eq!(pair().await.unwrap().status(), 403);
        with_service(app.handle(), &cancel, |s, _| s.decide(&id, true)).unwrap();
        let data: Value = task.await.unwrap().unwrap().json().await.unwrap();
        assert_eq!(events.try_recv().unwrap(), "null");
        assert!(events.try_recv().is_err());
        app.unlisten(listener);
        let token = data["token"].as_str().unwrap();
        let denied = client
            .post(format!("{url}/agent/index"))
            .bearer_auth(token)
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        assert_eq!(denied.status(), 403);
        assert_eq!(data["machineName"], "测试电脑");
        for kind in ["task", "bug"] {
            let missing = image(kind).bearer_auth(token).send().await.unwrap();
            assert_eq!(missing.status(), 409);
            assert!(!missing.json::<Value>().await.unwrap()["error"]
                .as_str()
                .unwrap()
                .contains("不支持的移动端请求"));
        }
        let probe = client
            .post(format!("{url}/list"))
            .bearer_auth(token)
            .json(&json!({"kind":"task","probe":true}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(data["deviceId"], id);
        assert_eq!(
            probe,
            json!({"machineName":data["machineName"], "deviceId":id})
        );
        with_service(app.handle(), &cancel, |s, _| s.rename("桌面新名称")).unwrap();
        let renamed = client
            .post(format!("{url}/list"))
            .bearer_auth(token)
            .json(&json!({"probe":true}))
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap();
        assert_eq!(renamed, json!({"machineName":"桌面新名称", "deviceId":id}));
        let saved = Service::load(&state.store.lock().unwrap()).unwrap();
        assert!(saved.identity.authorized(token));
        assert_eq!(saved.identity.owner, data["owner"]);
        assert_eq!(saved.identity.cert, cert);
        assert_eq!(
            list().bearer_auth(token).send().await.unwrap().status(),
            200
        );
        use tauri::Listener;
        let (tx, rx) = oneshot::channel();
        app.once("mobile-updated", move |event| {
            let _ = tx.send(serde_json::from_str::<Value>(event.payload()).unwrap());
        });
        let info = state.store.lock().unwrap().info();
        let saved = client
            .post(format!("{url}/save"))
            .bearer_auth(token)
            .json(&json!({"kind":"meeting","item":{"title":"同步测试","revision":0}}))
            .send()
            .await
            .unwrap();
        assert_eq!(saved.status(), 200);
        let event = timeout(Duration::from_secs(2), rx).await.unwrap().unwrap();
        assert_eq!(event["workspaceId"], info["workspaceId"]);
        assert_eq!(event["generationId"], info["generationId"]);
        assert_eq!(event["kind"], "meeting");
        // 模拟工作空间切换时旧监听器尚有在途请求，不能将其当成撤销授权。
        let generation = {
            let mut guard = manager.0.lock().unwrap();
            let s = guard.as_mut().unwrap();
            std::mem::replace(&mut s.generation, PathBuf::from("other-generation"))
        };
        assert_eq!(
            list().bearer_auth(token).send().await.unwrap().status(),
            503
        );
        manager.0.lock().unwrap().as_mut().unwrap().generation = generation;
        assert_eq!(
            list().bearer_auth(token).send().await.unwrap().status(),
            200
        );
        with_service(app.handle(), &cancel, |s, _| s.revoke(&id)).unwrap();
        for kind in ["task", "bug"] {
            assert_eq!(
                image(kind)
                    .bearer_auth(token)
                    .send()
                    .await
                    .unwrap()
                    .status(),
                401
            );
        }
        let removed = list().bearer_auth(token).send().await.unwrap();
        assert_eq!(removed.status(), 401);
        assert_eq!(removed.json::<Value>().await.unwrap()["reason"], "removed");
        assert!(!Service::load(&state.store.lock().unwrap())
            .unwrap()
            .identity
            .authorized(token));
        manager.stop();
        worker.await.unwrap();
    }

    #[tokio::test]
    async fn task_project_create_and_image_use_verified_execution() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        {
            let store = state.store.lock().unwrap();
            store
                .save(
                    "connection",
                    json!({"id":"c","name":"模拟","baseUrl":base,"enabled":true}),
                )
                .unwrap();
            crate::integrations::credential(&store.workspace_id, "c")
                .unwrap()
                .set_password("mock")
                .unwrap();
            store.save_batch(vec![("project",json!({"id":"p","name":"项目","source":"zentao","connectionId":"c","remoteId":"12"}))],vec![],true).unwrap();
        }
        let projects = dispatch(state.clone(), "/list", json!({"kind":"project"}))
            .await
            .unwrap();
        assert_eq!(
            projects,
            json!([{"id":"p","name":"项目","source":"zentao","connectionId":"c","remoteId":"12"}])
        );
        let notes = r#"<img src="{7.png}">"#;
        let server = tokio::spawn(async move {
            for expected in [
                "GET /api.php/v1/user",
                "GET /api.php/v1/projects/12",
                "POST /api.php/v1/executions?project=12",
                "GET /api.php/v1/user",
                "GET /api.php/v1/executions/99",
                "GET /api.php/v1/user",
                "GET /api.php/v1/executions/99",
                "GET /api.php/v1/files/7",
            ] {
                let (socket, _) = listener.accept().await.unwrap();
                let handler = service_fn(move |req: Request<Incoming>| async move {
                    assert_eq!(req.headers()["token"], "mock");
                    let path = format!("{} {}", req.method(), req.uri());
                    assert_eq!(path, expected);
                    let response = match path.as_str() {
                        "GET /api.php/v1/user" => {
                            reply(StatusCode::OK, json!({"profile":{"account":"me"}}))
                        }
                        "GET /api.php/v1/projects/12" => {
                            reply(StatusCode::OK, json!({"id":12,"model":"scrum"}))
                        }
                        "POST /api.php/v1/executions?project=12"
                        | "GET /api.php/v1/executions/99" => {
                            if req.method() == hyper::Method::POST {
                                let body: Value = serde_json::from_slice(
                                    &req.into_body().collect().await.unwrap().to_bytes(),
                                )
                                .unwrap();
                                assert_eq!(body["project"], 12);
                                assert_eq!(body["end"], "2026-09-09");
                                assert!(body.get("reminder").is_none());
                            }
                            reply(
                                StatusCode::OK,
                                json!({"id":99,"project":12,"name":"执行","desc":notes,"type":"sprint","lifetime":"short","status":"wait","PM":{"account":"me"},"begin":"2026-09-08","end":"2026-09-09"}),
                            )
                        }
                        "GET /api.php/v1/files/7" => Response::builder()
                            .header("content-type", "image/png")
                            .body(Full::new(Bytes::from_static(b"\x89PNG\r\n\x1a\n")))
                            .unwrap(),
                        _ => panic!("未授权的模拟请求 {path}"),
                    };
                    Ok::<_, Infallible>(response)
                });
                http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(socket), handler)
                    .await
                    .unwrap();
            }
        });
        let id = uuid::Uuid::now_v7().to_string();
        let mut body = json!({"kind":"task","item":{"title":"执行","id":id,"revision":0,"projectId":"p","notes":notes,
            "schedule":{"kind":"all_day","start":"2026-09-08","end":"2026-09-10","timezone":"Asia/Shanghai"},
            "reminder":{"enabled":true,"advanceMinutes":60}}});
        assert!(dispatch(state.clone(), "/save", body.clone())
            .await
            .unwrap_err()
            .contains("确认"));
        body["action"] = json!("createExecution");
        let saved = dispatch(state.clone(), "/save", body).await.unwrap();
        assert_eq!(saved["id"], id);
        assert!(saved.get("draftId").is_none());
        assert_eq!(saved["remoteId"], "99");
        assert_eq!(saved["reminder"]["advanceMinutes"], 60);
        assert_eq!(saved["schedule"]["timezone"], "Asia/Shanghai");
        assert_eq!(saved["schedule"]["end"], "2026-09-10");
        let read = |source: &str| {
            dispatch(
                state.clone(),
                "/task-image",
                json!({"id":id,"source":source}),
            )
        };
        assert!(read("https://other.invalid/file-read-7.png")
            .await
            .unwrap_err()
            .contains("当前禅道站点"));
        assert!(read("{8.png}")
            .await
            .unwrap_err()
            .contains("不在当前禅道执行描述"));
        assert_eq!(
            read("{7.png}").await.unwrap(),
            json!({"dataUrl":"data:image/png;base64,iVBORw0KGgo="})
        );
        timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn four_domains_crud_revision_and_conversion() {
        let (_dir, app) = fixture();
        let state = app.state::<AppState>();
        for kind in ["meeting", "task", "bug", "requirement"] {
            let id = uuid::Uuid::now_v7().to_string();
            let saved = dispatch(
                state.clone(),
                "/save",
                json!({"kind":kind,"item":{"id":id,"title":"初稿","revision":0}}),
            )
            .await
            .unwrap();
            assert_eq!(saved["revision"], 1);
            let got = dispatch(state.clone(), "/get", json!({"kind":kind,"id":saved["id"]}))
                .await
                .unwrap();
            assert_eq!(got["title"], "初稿");
            let rows = dispatch(state.clone(), "/list", json!({"kind":kind}))
                .await
                .unwrap();
            assert_eq!(rows[0]["id"], saved["id"]);
            let changed = dispatch(
                state.clone(),
                "/save",
                json!({"kind":kind,"item":{"id":saved["id"],"title":"修改","revision":1}}),
            )
            .await
            .unwrap();
            assert_eq!(changed["revision"], 2);
            assert!(
                dispatch(state.clone(), "/delete", json!({"kind":kind,"item":saved}))
                    .await
                    .is_err()
            );
            if kind == "requirement" {
                let input = json!({"kind":"task","item":{"id":id,"title":"转换","requirementOrigin":{"revision":2}}});
                let task = dispatch(state.clone(), "/save", input.clone())
                    .await
                    .unwrap();
                assert_eq!(task["id"], id);
                assert!(dispatch(state.clone(), "/save", input).await.is_err());
            }
            let current = dispatch(
                state.clone(),
                "/get",
                json!({"kind":kind,"id":changed["id"]}),
            )
            .await
            .unwrap();
            dispatch(
                state.clone(),
                "/delete",
                json!({"kind":kind,"item":current}),
            )
            .await
            .unwrap();
            assert!(dispatch(
                state.clone(),
                "/get",
                json!({"kind":kind,"id":changed["id"]})
            )
            .await
            .is_err());
        }
        for kind in ["connection", "model", "password", "app", "settings"] {
            assert!(
                dispatch(state.clone(), "/get", json!({"kind":kind,"id":"1"}))
                    .await
                    .is_err()
            );
            assert!(dispatch(state.clone(), "/list", json!({"kind":kind}))
                .await
                .is_err());
        }
    }
}
