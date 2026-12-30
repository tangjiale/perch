import Modal from "../components/Modal";

export type Device = {
  id: string;
  name: string;
  since: number;
  agent: boolean;
  lastSeenAt: number | null;
  recentlyOnline: boolean;
};

export type Pending = { id: string; name: string; replaceCode: string | null };

export function pairingCode(id: string) {
  return id.slice(0, 8).toUpperCase();
}

// 重新配对可沿用原编号。活动时间和 Agent 开关变化不代表更换了授权。
export function hasPairing(devices: Device[], target: Device) {
  return devices.some(device => device.id === target.id && device.since === target.since);
}

export function mobilePollDelay(pairing: boolean, running: boolean, deviceCount: number) {
  if (pairing) return 1500;
  return running && deviceCount > 0 ? 15000 : null;
}

const dateTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric", month: "2-digit", day: "2-digit",
  hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false,
});

export function DeviceDetails({ device, running }: { device: Device; running: boolean }) {
  const active = running && device.recentlyOnline;
  return <div className="mobile-device-details">
    <div className="mobile-device-heading">
      <bdi>{device.name}</bdi>
      <span className={active ? "mobile-activity active" : "mobile-activity"}>
        {active ? "最近在线" : "最近无活动"}
      </span>
    </div>
    <p>最后连接时间　{device.lastSeenAt == null ? "暂无记录" : dateTime.format(device.lastSeenAt)}</p>
    <p className="mobile-device-meta">
      <span>配对时间　{dateTime.format(device.since)}</span>
      <span>配对编号　<bdi dir="ltr">{pairingCode(device.id)}</bdi></span>
    </p>
  </div>;
}

export function ReplacementNotice({ code }: { code: string | null }) {
  if (!code) return null;
  return <p className="mobile-replacement">
    重新配对将保留原配对编号 <strong><bdi dir="ltr">{pairingCode(code)}</bdi></strong>。
    旧授权将失效，如需使用 Agent，请在配对后重新开启。
  </p>;
}

export function RevokeDialog({ device, stale, busy, error, onClose, onConfirm }: {
  device: Device; stale: boolean; busy: boolean; error: string;
  onClose: () => void; onConfirm: () => void;
}) {
  return <Modal title="移除已配对的手机？" busy={busy} onClose={onClose}>
    <p>「<bdi>{device.name}</bdi>」的配对编号为 <strong><bdi dir="ltr">{pairingCode(device.id)}</bdi></strong>。</p>
    {stale ? <p className="error" role="alert">原授权已失效，请关闭弹框并核对设备列表。</p> : <>
      <p>移除后，这台手机将失去访问权限，手机上未上传的录音会保留。</p>
      {error && <p className="error" role="alert">{error}</p>}
    </>}
    <div className="modal-actions">
      <button disabled={busy} onClick={onClose}>{stale ? "关闭" : "取消"}</button>
      {!stale && <button className="danger" disabled={busy} onClick={onConfirm}>确认移除</button>}
    </div>
  </Modal>;
}
