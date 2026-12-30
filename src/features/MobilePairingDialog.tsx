import { useCallback, useEffect, useRef, useState } from "react";
import Modal from "../components/Modal";
import { command, native } from "../lib/api";
import { subscribeNative } from "../lib/native-listener";
import { ReplacementNotice, type Pending } from "./mobile-device";
import "./mobile-settings.css";

type PairingStatus = { pending: Pending | null };
const checkPairing = "perch-check-pairing";

// 设置页的轮询也能触发确认，覆盖窗口重载或原生事件丢失的情况。
export function checkMobilePairing() {
  window.dispatchEvent(new Event(checkPairing));
}

export default function MobilePairingDialog() {
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState(false);
  const [failedId, setFailedId] = useState<string>();
  const version = useRef(0);
  const refresh = useCallback(async () => {
    const current = ++version.current;
    try {
      const status = await command<PairingStatus>("mobile_control", { action: "status" });
      if (version.current === current) setPending(status.pending);
    } catch {
      // 临时不可用时不展示未经核实的授权请求。
      if (version.current === current) setPending(null);
    }
  }, []);

  useEffect(() => {
    if (!native) return;
    const dispose = subscribeNative("mobile-pairing-changed", refresh);
    window.addEventListener(checkPairing, refresh);
    return () => {
      version.current++;
      dispose();
      window.removeEventListener(checkPairing, refresh);
    };
  }, [refresh]);

  useEffect(() => {
    if (!pending) return;
    // 手机中途断开时 HTTP 处理可能被取消，没有结束通知。
    const timer = window.setInterval(refresh, 2000);
    return () => window.clearInterval(timer);
  }, [pending?.id, refresh]);

  if (!pending) return null;
  async function decide(action: "approve" | "reject") {
    if (!pending || busy) return;
    setBusy(true);
    setFailedId(undefined);
    try {
      await command("mobile_control", { action, id: pending.id });
    } catch {
      // 旧请求的结果可能晚于下一台手机的配对请求。
      setFailedId(pending.id);
    } finally {
      setBusy(false);
      void refresh();
    }
  }
  return <Modal key={pending.id} className="mobile-pairing-dialog" title="手机请求配对" busy={busy} onClose={() => void decide("reject")}>
    <p>允许「<bdi>{pending.name}</bdi>」连接这台电脑？</p>
    <ReplacementNotice code={pending.replaceCode} />
    <p>仅允许刚刚扫码的手机。授权后可读写会议、BUG、任务和需求，包括修改和删除有权限的禅道数据。</p>
    {failedId === pending.id && <p className="error" role="alert">未能确认授权，请检查手机连接。</p>}
    <div className="modal-actions">
      <button disabled={busy} onClick={() => void decide("reject")}>拒绝</button>
      <button className="primary" disabled={busy} onClick={() => void decide("approve")}>允许连接</button>
    </div>
  </Modal>;
}
