import { useEffect, useRef, useState } from "react";
import { Download } from "lucide-react";
import QRCode from "qrcode";
import Modal from "../components/Modal";
import { command } from "../lib/api";

type Release = { version: string; apk?: string; ipa?: string };
const platforms = {
  apk: { name: "Android", format: "APK" },
  ipa: { name: "iPhone", format: "IPA · 未签名" },
};
type Platform = keyof typeof platforms;

function DownloadCode({ label, url }: { label: string; url: string }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    if (!canvas.current) return;
    void QRCode.toCanvas(canvas.current, url, { width: 220, margin: 4 })
      .catch(() => setFailed(true));
  }, [url]);
  return failed ? <p role="alert">二维码生成失败，请使用下方按钮下载</p> : (
    <canvas ref={canvas} role="img" aria-label={label + " 下载二维码"}
      style={{ maxWidth: "100%", borderRadius: "var(--lg-radius-card)" }} />
  );
}

function DownloadDialog({ close }: { close: () => void }) {
  const [platform, setPlatform] = useState<Platform>("apk");
  const [release, setRelease] = useState<Release>();
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [message, setMessage] = useState("");
  const [retry, setRetry] = useState(0);
  const { name, format } = platforms[platform];
  const url = release?.[platform];

  useEffect(() => {
    let active = true;
    void command<Release>("latest_mobile_release")
      .then(data => { if (active) setRelease(data); })
      .catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [retry]);

  function select(next: Platform) {
    if (next !== platform) setMessage("");
    setPlatform(next);
  }

  async function save() {
    setSaving(true);
    setMessage("");
    try {
      await command<string>("download_mobile_package", { platform });
      setMessage(platform === "apk" ? "APK 已保存到桌面" : "IPA 已保存到桌面");
    } catch (e) {
      setMessage(String(e));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Modal title="下载 App" onClose={close} busy={saving}>
      <div className="segmented" role="tablist" aria-label="手机系统">
        {(["apk", "ipa"] as const).map(key => (
          <button key={key} type="button" role="tab" id={"download-" + key}
            aria-selected={key === platform} aria-controls="download-panel"
            className={key === platform ? "active" : ""} style={{ flex: 1 }}
            tabIndex={key === platform ? 0 : -1} disabled={saving}
            onClick={() => select(key)}
            onKeyDown={event => {
              if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
              event.preventDefault();
              const next = event.key === "Home" ? "apk" : event.key === "End" ? "ipa"
                : key === "apk" ? "ipa" : "apk";
              select(next);
              document.getElementById("download-" + next)?.focus();
            }}>
            {platforms[key].name}
          </button>
        ))}
      </div>
      <div id="download-panel" role="tabpanel" aria-labelledby={"download-" + platform}
        style={{ display: "grid", justifyItems: "center", gap: 12, paddingTop: 18, textAlign: "center" }}>
        {release && url ? (
          <>
            <strong>v{release.version} · {format}</strong>
            <DownloadCode key={url} label={name} url={url} />
            <span className="muted">用{name === "Android" ? "安卓手机" : " iPhone "}相机扫码下载最新正式版</span>
            {platform === "ipa" && <small>支持导入 LiveContainer / AltStore / SideStore，或使用个人 Apple 账号重签安装。</small>}
            <button className="primary" type="button" disabled={saving} onClick={() => void save()}>
              <Download size={16} /> {saving ? "正在下载…" : "下载到桌面"}
            </button>
            {message && <span role="status">{message}</span>}
          </>
        ) : error || release ? (
          <>
            <span role="status">{error || `最新正式版暂无 ${name} 安装包`}</span>
            <button type="button" onClick={() => {
              setError("");
              setRelease(undefined);
              setRetry(value => value + 1);
            }}>重新查询</button>
          </>
        ) : <span role="status">正在查询 GitHub 最新正式版…</span>}
      </div>
    </Modal>
  );
}

export default function MobileDownloads() {
  const [open, setOpen] = useState(false);
  return (
    <>
      <button type="button" onClick={() => setOpen(true)}>
        <Download size={15} /> 下载 App
      </button>
      {open && <DownloadDialog close={() => setOpen(false)} />}
    </>
  );
}
