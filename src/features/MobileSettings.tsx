import { useCallback, useEffect, useRef, useState } from "react";
import { QrCode, RefreshCw, ShieldCheck, Smartphone, Trash2 } from "lucide-react";
import QRCode from "qrcode";
import GlassSelect from "../components/GlassSelect";
import { command, native } from "../lib/api";
import MobileDownloads from "./MobileDownloads";
import { checkMobilePairing } from "./MobilePairingDialog";
import {
  DeviceDetails, ReplacementNotice, RevokeDialog, hasPairing, mobilePollDelay, pairingCode,
  type Device, type Pending,
} from "./mobile-device";
import "./mobile-settings.css";

type Address = { url: string; ip: string; interface: string; tailnet: boolean };
type Status = {
  running: boolean;
  machineName: string;
  systemName: string;
  addresses: Address[];
  qrAddress: string | null;
  qr: { urls: string[]; pin: string; code: string; owner: string } | null;
  pending: Pending | null;
  devices: Device[];
};
type Action = "status" | "start" | "stop" | "name" | "issue" | "cancel" | "approve" | "reject" | "revoke" | "agent-enable" | "agent-disable";
type Params = { id?: string; address?: string; machineName?: string };
type Shortcut = { shown: boolean; toggle: () => void };

function Switch({ label, checked, onClick, disabled }: {
  label: string; checked: boolean; onClick: () => void; disabled?: boolean;
}) {
  return (
    <button className="model-status-switch" type="button" role="switch"
      aria-label={label} aria-checked={checked} disabled={disabled} onClick={onClick}>
      <span className="model-switch-track" aria-hidden="true"><span /></span>
    </button>
  );
}

function addressLabel(a: Address) {
  return `${a.ip}（${a.interface}）${a.tailnet ? " · Tailscale" : ""}`;
}

export default function MobileSettings({ shortcut }: { shortcut?: Shortcut }) {
  const [status, setStatus] = useState<Status>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [pollFailed, setPollFailed] = useState(false);
  const [draft, setDraft] = useState<string>();
  const [address, setAddress] = useState("");
  const [revoke, setRevoke] = useState<Device>();
  const canvas = useRef<HTMLCanvasElement>(null);
  const latest = useRef<Status | undefined>(undefined);
  const request = useRef(0);
  const locked = useRef(false);
  const qr = status?.qr ? JSON.stringify(status.qr) : "";
  const pending = status?.pending;
  const addresses = status?.addresses ?? [];
  const name = draft ?? status?.machineName ?? "";
  const dirty = name.trim() !== (status?.machineName ?? "");
  const unavailable = !status || busy;
  const missing = !!address && !addresses.some(a => a.url === address);

  const run = useCallback(async (action: Action, args: Params & { target?: Device } = {}, poll = false) => {
    if (locked.current) return;
    const seq = ++request.current;
    if (!poll) {
      locked.current = true;
      setBusy(true);
      setError("");
    }
    const send = (op: Action, options: Params = {}) =>
      command<Status>("mobile_control", { action: op, ...options });
    const { target, ...params } = args;
    function applyStatus(next: Status) {
      if (next.qr) setAddress(next.qrAddress ?? "");
      latest.current = next;
      setStatus(next);
      setPollFailed(false);
    }
    try {
      // 弹框打开或列表刷新间隔内，手机可能已被移除或重新配对。
      if (target) {
        const current = await send("status");
        if (seq !== request.current) return;
        applyStatus(current);
        if (!hasPairing(current.devices, target)) {
          if (action !== "revoke") setError("原授权已失效，请核对设备列表后重新操作。");
          return;
        }
        params.id = target.id;
      }
      if (action === "issue" && !latest.current?.running) {
        const started = await send("start");
        if (seq !== request.current) return;
        applyStatus(started);
      }
      const next = await send(action, params);
      if (seq !== request.current) return;
      applyStatus(next);
      if (action === "name") setDraft(undefined);
      if (action === "revoke") setRevoke(undefined);
      if (!poll) setError("");
    } catch (e) {
      if (seq !== request.current) return;
      if (poll) setPollFailed(true);
      else setError(e instanceof Error ? e.message : "移动服务不可用");
    } finally {
      if (seq === request.current && !poll) {
        locked.current = false;
        setBusy(false);
      }
    }
  }, []);

  useEffect(() => {
    if (native) void run("status");
    return () => { ++request.current; locked.current = false; };
  }, [run]);

  const pollDelay = mobilePollDelay(!!(qr || pending), !!status?.running, status?.devices.length ?? 0);
  useEffect(() => {
    if (pending) checkMobilePairing();
  }, [pending?.id]);
  useEffect(() => {
    if (busy || pollDelay === null) return;
    let stopped = false;
    const poll = async () => {
      await run("status", {}, true);
      if (!stopped) timer = window.setTimeout(poll, pollDelay);
    };
    let timer = window.setTimeout(poll, pollDelay);
    return () => { stopped = true; window.clearTimeout(timer); };
  }, [busy, pollDelay, run]);

  useEffect(() => {
    if (!qr || !canvas.current) return;
    void QRCode.toCanvas(canvas.current, qr, { width: 520, margin: 4, errorCorrectionLevel: "M" })
      .catch(() => setError("二维码生成失败，请刷新配对码"));
  }, [qr]);

  return (
    <section className="mobile-settings" aria-label="移动端连接设置">
      <div className="mobile-card">
        <div className="mobile-line">
          <div>
            <h3>移动端连接</h3>
            <p>允许已配对的手机访问栖点。开启后，重启栖点时自动恢复服务。</p>
          </div>
          <div className="mobile-actions">
            <MobileDownloads />
            <Switch label="移动端连接" checked={!!status?.running} disabled={unavailable}
              onClick={() => void run(status?.running ? "stop" : "start")} />
          </div>
        </div>
        {shortcut && <div className="mobile-line">
          <div><strong>显示侧边栏入口</strong><p>在侧边栏快速打开移动端连接设置。</p></div>
          <Switch label="显示侧边栏入口" checked={shortcut.shown} onClick={shortcut.toggle} />
        </div>}
      </div>

      {!native && <p>请在栖点桌面客户端配置手机连接。</p>}
      {(error || pollFailed) && !revoke && <div className="mobile-line error" role="alert">
        <span>{error || "刷新失败，当前显示的是上次获取的状态。"}</span>
        <button disabled={busy} onClick={() => void run("status")}>刷新状态</button>
      </div>}

      <div className="mobile-card">
        <div>
          <label htmlFor="mobile-machine-name">机器名称</label>
          <div className="mobile-field">
            <input id="mobile-machine-name" placeholder={status?.systemName || "使用系统名称"}
              disabled={unavailable} value={name} maxLength={64}
              onChange={e => setDraft(e.target.value)}
              onKeyDown={e => {
                if (e.key === "Enter" && !e.nativeEvent.isComposing && dirty) void run("name", { machineName: name.trim() });
                if (e.key === "Escape") setDraft(undefined);
              }} />
            {dirty && <button disabled={busy} onClick={() => void run("name", { machineName: name.trim() })}>保存名称</button>}
          </div>
          <p>手机配对或重新连接时将显示「{status?.machineName || status?.systemName || "这台电脑"}」。留空使用系统名称。</p>
        </div>
        <div>
          <h3>配对手机</h3>
          <p>在栖点 App 中点「扫码绑定电脑」，扫码后在这台电脑上确认。</p>
          {pending ? <div className="mobile-approval" role="status">
            <strong><ShieldCheck size={16} /><span>允许「<bdi>{pending.name}</bdi>」连接这台电脑？</span></strong>
            <ReplacementNotice code={pending.replaceCode} />
            <p>仅允许你刚刚扫码的手机。授权后可读写会议、BUG、任务和需求，包括有权限的禅道修改和删除。</p>
            <div className="mobile-actions">
              <button disabled={busy} onClick={() => void run("reject", { id: pending.id })}>拒绝</button>
              <button className="primary" disabled={busy} onClick={() => void run("approve", { id: pending.id })}>允许连接</button>
            </div>
          </div> : <>
            {!qr && <>
              <fieldset disabled={unavailable}>
                <legend>连接方式</legend>
                <div className="mobile-options">
                  <label>
                    <input type="radio" name="mobile-route" checked={!address} onChange={() => setAddress("")} />
                    <span>自动连接<small>依次尝试局域网和 Tailscale 地址，切换网络后可自动重连。</small></span>
                  </label>
                  <label>
                    <input type="radio" name="mobile-route" checked={!!address} disabled={!addresses.length}
                      onChange={() => setAddress(addresses[0].url)} />
                    <span>指定地址<small>二维码只包含所选地址，适合有多个网络接口的电脑。</small></span>
                  </label>
                </div>
              </fieldset>
              <label htmlFor="mobile-address">此电脑的地址</label>
              <div className="mobile-field">
                <GlassSelect id="mobile-address" value={address} disabled={unavailable || !addresses.length}
                  placeholder={missing ? "原地址已失效，请重新选择" : "未发现可用地址"}
                  options={addresses.length ? [
                    { value: "", label: `自动 · ${Math.min(addresses.length, 8)} 个候选地址` },
                    ...addresses.map(a => ({ value: a.url, label: addressLabel(a) })),
                  ] : []}
                  onValueChange={setAddress} />
                <button className="icon-button" title="刷新地址" aria-label="刷新地址" disabled={unavailable}
                  onClick={() => void run("status")}><RefreshCw size={16} /></button>
              </div>
              <p>{!addresses.length && status ? "请连接局域网或 Tailscale 后刷新地址。" :
                "手机需与电脑在同一局域网，或通过 Tailscale 访问这台电脑。"}</p>
            </>}
            {qr && <div className="mobile-qr">
              <canvas hidden={missing} key={qr} ref={canvas} role="img" aria-label="栖点手机配对二维码" />
              <p>{missing ? "所选地址已失效，请取消配对并重新选择地址。" :
                "配对码生成后 3 分钟内有效，仅可使用一次，请勿分享。"}</p>
            </div>}
            <div className="mobile-actions mobile-generate">
              <button className="primary" disabled={unavailable || !addresses.length || missing || dirty}
                onClick={() => void run("issue", { address: address || undefined })}>
                <QrCode size={16} />{qr ? "刷新配对码" : status?.running ? "生成二维码" : "开启服务并生成二维码"}
              </button>
              {qr && <button disabled={busy} onClick={() => void run("cancel")}>取消配对</button>}
              {dirty && <p>请先保存机器名称。</p>}
            </div>
          </>}
        </div>

        <div>
          <h3>已配对的手机</h3>
          {!!status?.devices.length && <p>{status.running
            ? "最近在线表示手机在过去 90 秒内发起过已认证的请求。活动记录仅供参考，无法判断实时连接状态。"
            : "服务已关闭，保留已配对的手机和最后连接记录。"}</p>}
          {status?.devices.length ? <div className="mobile-devices">
            {status.devices.map(device => (
              <div className="mobile-line" key={device.id}>
                <div className="mobile-device">
                  <Smartphone size={18} />
                  <DeviceDetails device={device} running={status.running} />
                </div>
                <div className="mobile-actions">
                  <span>Agent</span>
                  <Switch label={`允许 ${device.name}（${pairingCode(device.id)}）使用 Agent Hub`} checked={!!device.agent} disabled={busy}
                    onClick={() => void run(device.agent ? "agent-disable" : "agent-enable", { target: device })} />
                  <button className="icon-button danger" title="移除手机" aria-label={`移除 ${device.name}（${pairingCode(device.id)}）`} disabled={busy}
                  onClick={() => { setError(""); setRevoke(device); }}><Trash2 size={15} /></button>
                </div>
              </div>
            ))}
          </div> : null}
          {status?.devices.length ? <p>开启 Agent 后，该手机可查看会话和用量，并调用电脑上的 Agent 处理项目，可能修改文件或消耗额度。关闭后不再接受新请求，已开始的任务会继续运行。</p> : null}
          <p>{status?.devices.length ? "关闭服务会保留配对。移除手机后，需重新扫码才能访问。" : "暂无已配对的手机。"}</p>
        </div>
      </div>

      {revoke && status && <RevokeDialog device={revoke} stale={!hasPairing(status.devices, revoke)}
        busy={busy} error={error} onClose={() => setRevoke(undefined)}
        onConfirm={() => void run("revoke", { target: revoke })} />}
    </section>
  );
}
