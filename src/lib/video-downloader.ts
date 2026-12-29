export interface VideoDownloaderEnv {
  ytDlpPath?: string | null;
  ytDlpVersion?: string | null;
  managedYtDlp: boolean;
  ffmpegPath?: string | null;
  ffmpegVersion?: string | null;
  defaultSaveDir: string;
}

export interface VideoFormatOption {
  id: string;
  label: string;
  detail: string;
  ext: string;
  height?: number | null;
  filesize?: number | null;
  audioOnly: boolean;
}

export interface VideoParseResult {
  url: string;
  canonicalUrl: string;
  platform: string;
  title: string;
  uploader?: string | null;
  durationSec?: number | null;
  thumbnailDataUrl?: string | null;
  formats: VideoFormatOption[];
  engine: string;
  directDownloadUrl?: string | null;
}

export type VideoDelogoPreset =
  | "bottom_right"
  | "bottom_left"
  | "top_right"
  | "top_left"
  | "custom";

export type VideoDelogoMode = "smart" | "soft";

export type DelogoResizeHandle = "nw" | "ne" | "sw" | "se";

export interface DelogoRect {
  xPct: number;
  yPct: number;
  wPct: number;
  hPct: number;
}

export interface VideoPreviewFrameRequest {
  localPath?: string;
  directUrl?: string;
  url?: string;
  cookiesBrowser?: string;
  timestampSec: number;
}

export interface VideoPreviewFrameResult {
  dataUrl: string;
  timestampSec: number;
}

export interface VideoDelogoConfig extends DelogoRect {
  enabled: boolean;
  preset: VideoDelogoPreset;
  mode: VideoDelogoMode;
}

export interface VideoDownloadRequest {
  taskId: string;
  url: string;
  title?: string;
  formatId: string;
  saveDir: string;
  cookiesBrowser?: string;
  downloadCover?: boolean;
  directDownloadUrl?: string;
  delogo?: VideoDelogoConfig;
}

export interface VideoDownloadProgress {
  taskId: string;
  status: "starting" | "downloading" | "merging" | "completed" | "cancelled" | "failed" | string;
  percent?: number | null;
  speed?: string | null;
  eta?: string | null;
  downloadedBytes?: number | null;
  totalBytes?: number | null;
  filePath?: string | null;
  message?: string | null;
}

export interface VideoDownloadHistoryItem {
  id: string;
  url: string;
  platform: string;
  title: string;
  formatLabel: string;
  filePath?: string | null;
  saveDir: string;
  completedAt: number;
}

export interface VideoDownloaderPreferences {
  saveDir: string;
  cookiesBrowser: string;
  downloadCover: boolean;
  delogo: VideoDelogoConfig;
}

export const DELOGO_PRESET_OPTIONS = [
  { value: "bottom_right", label: "右下角" },
  { value: "bottom_left", label: "左下角" },
  { value: "top_right", label: "右上角" },
  { value: "top_left", label: "左上角" },
  { value: "custom", label: "自定义" },
] as const;

export const DELOGO_MODE_OPTIONS = [
  { value: "smart", label: "智能修复" },
  { value: "soft", label: "区域柔化" },
] as const;

export const DELOGO_PRESET_RECTS: Record<
  Exclude<VideoDelogoPreset, "custom">,
  { xPct: number; yPct: number; wPct: number; hPct: number }
> = {
  bottom_right: { xPct: 84, yPct: 84, wPct: 14, hPct: 12 },
  bottom_left: { xPct: 2, yPct: 84, wPct: 14, hPct: 12 },
  top_right: { xPct: 84, yPct: 2, wPct: 14, hPct: 12 },
  top_left: { xPct: 2, yPct: 2, wPct: 14, hPct: 12 },
};

export const DEFAULT_DELOGO_CONFIG: VideoDelogoConfig = {
  enabled: false,
  preset: "bottom_right",
  mode: "smart",
  ...DELOGO_PRESET_RECTS.bottom_right,
};

const VALID_DELOGO_PRESETS = new Set<string>(DELOGO_PRESET_OPTIONS.map((o) => o.value));

function clampNumber(val: unknown, fallback: number, min: number, max: number): number {
  const num = typeof val === "number" ? val : Number(val);
  if (!Number.isFinite(num)) return fallback;
  return Math.min(max, Math.max(min, Math.round(num * 10) / 10));
}

export function normalizeDelogoConfig(raw?: Partial<VideoDelogoConfig> | null): VideoDelogoConfig {
  if (!raw || typeof raw !== "object") {
    return { ...DEFAULT_DELOGO_CONFIG };
  }
  const preset: VideoDelogoPreset =
    typeof raw.preset === "string" && VALID_DELOGO_PRESETS.has(raw.preset)
      ? (raw.preset as VideoDelogoPreset)
      : DEFAULT_DELOGO_CONFIG.preset;
  const mode: VideoDelogoMode = raw.mode === "soft" ? "soft" : "smart";
  const baseRect =
    preset === "custom" ? DELOGO_PRESET_RECTS.bottom_right : DELOGO_PRESET_RECTS[preset];
  const xPct = clampNumber(raw.xPct, baseRect.xPct, 0, 99);
  const yPct = clampNumber(raw.yPct, baseRect.yPct, 0, 99);
  const wPct = clampNumber(raw.wPct, baseRect.wPct, 1, Math.max(1, 100 - xPct));
  const hPct = clampNumber(raw.hPct, baseRect.hPct, 1, Math.max(1, 100 - yPct));
  return {
    enabled: Boolean(raw.enabled),
    preset,
    mode,
    xPct,
    yPct,
    wPct,
    hPct,
  };
}

const MIN_DELOGO_SIZE_PCT = 2;

const round1 = (val: number) => Math.round(val * 10) / 10;

const clampPct = (val: number, min: number, max: number) =>
  Math.min(max, Math.max(min, round1(Number.isFinite(val) ? val : min)));

/** 由任意方向拖拽的两个百分比端点生成合法框选矩形。 */
export function rectFromDragPoints(
  x1Pct: number,
  y1Pct: number,
  x2Pct: number,
  y2Pct: number,
): DelogoRect {
  const ax = clampPct(x1Pct, 0, 100);
  const ay = clampPct(y1Pct, 0, 100);
  const bx = clampPct(x2Pct, 0, 100);
  const by = clampPct(y2Pct, 0, 100);
  let xPct = Math.min(ax, bx);
  let yPct = Math.min(ay, by);
  const wPct = Math.max(MIN_DELOGO_SIZE_PCT, round1(Math.abs(bx - ax)));
  const hPct = Math.max(MIN_DELOGO_SIZE_PCT, round1(Math.abs(by - ay)));
  if (xPct + wPct > 100) xPct = Math.max(0, round1(100 - wPct));
  if (yPct + hPct > 100) yPct = Math.max(0, round1(100 - hPct));
  return { xPct, yPct, wPct, hPct };
}

/** 平移选框并保持尺寸不变，限制在画面边界内。 */
export function moveDelogoRect(
  rect: DelogoRect,
  dxPct: number,
  dyPct: number,
): DelogoRect {
  const wPct = clampPct(rect.wPct, MIN_DELOGO_SIZE_PCT, 100);
  const hPct = clampPct(rect.hPct, MIN_DELOGO_SIZE_PCT, 100);
  const xPct = clampPct(rect.xPct + dxPct, 0, Math.max(0, round1(100 - wPct)));
  const yPct = clampPct(rect.yPct + dyPct, 0, Math.max(0, round1(100 - hPct)));
  return { xPct, yPct, wPct, hPct };
}

/** 根据拖拽的角点手柄缩放选框，保持最小尺寸并限制在 [0, 100] 内。 */
export function resizeDelogoRect(
  rect: DelogoRect,
  handle: DelogoResizeHandle,
  dxPct: number,
  dyPct: number,
): DelogoRect {
  let left = rect.xPct;
  let right = rect.xPct + rect.wPct;
  let top = rect.yPct;
  let bottom = rect.yPct + rect.hPct;

  if (handle === "nw" || handle === "sw") {
    left = clampPct(left + dxPct, 0, Math.max(0, right - MIN_DELOGO_SIZE_PCT));
  } else {
    right = clampPct(right + dxPct, Math.min(100, left + MIN_DELOGO_SIZE_PCT), 100);
  }
  if (handle === "nw" || handle === "ne") {
    top = clampPct(top + dyPct, 0, Math.max(0, bottom - MIN_DELOGO_SIZE_PCT));
  } else {
    bottom = clampPct(bottom + dyPct, Math.min(100, top + MIN_DELOGO_SIZE_PCT), 100);
  }

  return {
    xPct: round1(left),
    yPct: round1(top),
    wPct: Math.max(MIN_DELOGO_SIZE_PCT, round1(right - left)),
    hPct: Math.max(MIN_DELOGO_SIZE_PCT, round1(bottom - top)),
  };
}

export interface PreviewTimestampOption {
  key: string;
  label: string;
  sec: number;
}

/** 根据视频时长生成去重的预览抓帧时间点选项。 */
export function buildPreviewTimestamps(
  durationSec?: number | null,
): PreviewTimestampOption[] {
  const candidates: Array<{ label: string; sec: number }> =
    durationSec && Number.isFinite(durationSec) && durationSec > 0
      ? [
          { label: "首帧", sec: 0 },
          { label: "1/3", sec: round1(durationSec * 0.33) },
          { label: "中段", sec: round1(durationSec * 0.5) },
          { label: "后段", sec: round1(Math.max(0, durationSec * 0.85)) },
        ]
      : [
          { label: "首帧", sec: 0 },
          { label: "2s", sec: 2 },
          { label: "5s", sec: 5 },
          { label: "10s", sec: 10 },
        ];

  const seen = new Set<string>();
  const out: PreviewTimestampOption[] = [];
  for (const item of candidates) {
    const safeSec = Math.max(0, round1(item.sec));
    const key = `t-${safeSec}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push({
      key,
      label: item.label === "首帧" ? "首帧 (0s)" : `${item.label} (${safeSec}s)`,
      sec: safeSec,
    });
  }
  return out;
}

export const COOKIE_BROWSER_OPTIONS = [
  { value: "none", label: "不使用 Cookie" },
  { value: "chrome", label: "Google Chrome" },
  { value: "edge", label: "Microsoft Edge" },
  { value: "safari", label: "Safari" },
  { value: "firefox", label: "Firefox" },
  { value: "arc", label: "Arc" },
  { value: "brave", label: "Brave" },
] as const;

const URL_REGEX = /https?:\/\/[^\s<>"'`\u3000]+/gi;
const TRAILING_PUNCT_RE = /[),.;!?，。；！？、：:》〉】』」）\]}]+$/;

/** 从整段分享文案或多行输入中提取并去重 http(s) 链接，清理中文/英文尾部标点。 */
export function extractVideoUrls(text: string): string[] {
  if (!text) return [];
  const matches = text.match(URL_REGEX) ?? [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of matches) {
    const cleaned = raw.trim().replace(TRAILING_PUNCT_RE, "");
    if (!cleaned) continue;
    try {
      const parsed = new URL(cleaned);
      if (parsed.protocol !== "http:" && parsed.protocol !== "https:") continue;
      const normalized = parsed.toString();
      if (!seen.has(normalized)) {
        seen.add(normalized);
        out.push(normalized);
      }
    } catch {
      // 忽略无法解析的片段
    }
  }
  return out;
}

export function detectVideoPlatform(rawUrl: string): string {
  try {
    const host = new URL(rawUrl).hostname.toLowerCase();
    if (host.includes("douyin.com") || host.includes("iesdouyin.com")) return "抖音";
    if (host.includes("bilibili.com") || host.includes("b23.tv")) return "B站";
    if (host.includes("xiaohongshu.com") || host.includes("xhslink.com")) return "小红书";
    if (host.includes("kuaishou.com") || host.includes("chenzhongtech.com")) return "快手";
    if (host.includes("youtube.com") || host.includes("youtu.be")) return "YouTube";
    if (host.includes("tiktok.com")) return "TikTok";
    if (host === "x.com" || host.endsWith(".x.com") || host.includes("twitter.com")) return "X";
    if (host.includes("instagram.com")) return "Instagram";
    if (host.includes("weibo.com") || host.includes("weibo.cn")) return "微博";
    if (host.includes("vimeo.com")) return "Vimeo";
    return host.replace(/^www\./, "") || "网页视频";
  } catch {
    return "网页视频";
  }
}

export function formatMediaDuration(sec?: number | null): string {
  if (sec === null || sec === undefined || !Number.isFinite(sec) || sec <= 0) return "";
  const total = Math.floor(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${pad(m)}:${pad(s)}`;
}

export function formatMediaSize(bytes?: number | null): string {
  if (bytes === null || bytes === undefined || !Number.isFinite(bytes) || bytes <= 0) return "";
  const kb = 1024;
  const mb = kb * 1024;
  const gb = mb * 1024;
  if (bytes >= gb) return `${(bytes / gb).toFixed(2)} GB`;
  if (bytes >= mb) return `${(bytes / mb).toFixed(1)} MB`;
  if (bytes >= kb) return `${Math.round(bytes / kb)} KB`;
  return `${bytes} B`;
}

export function readVideoDownloaderPrefs(key: string): VideoDownloaderPreferences {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) {
      return {
        saveDir: "",
        cookiesBrowser: "none",
        downloadCover: false,
        delogo: { ...DEFAULT_DELOGO_CONFIG },
      };
    }
    const parsed = JSON.parse(raw) as Partial<VideoDownloaderPreferences>;
    return {
      saveDir: typeof parsed.saveDir === "string" ? parsed.saveDir : "",
      cookiesBrowser:
        typeof parsed.cookiesBrowser === "string" && parsed.cookiesBrowser
          ? parsed.cookiesBrowser
          : "none",
      downloadCover: Boolean(parsed.downloadCover),
      delogo: normalizeDelogoConfig(parsed.delogo),
    };
  } catch {
    return {
      saveDir: "",
      cookiesBrowser: "none",
      downloadCover: false,
      delogo: { ...DEFAULT_DELOGO_CONFIG },
    };
  }
}

export function saveVideoDownloaderPrefs(key: string, prefs: VideoDownloaderPreferences): void {
  try {
    localStorage.setItem(key, JSON.stringify(prefs));
  } catch {
    // 忽略本地存储不可用场景
  }
}

export function readVideoDownloadHistory(key: string): VideoDownloadHistoryItem[] {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed.slice(0, 50) : [];
  } catch {
    return [];
  }
}

export function saveVideoDownloadHistory(key: string, items: VideoDownloadHistoryItem[]): void {
  try {
    localStorage.setItem(key, JSON.stringify(items.slice(0, 50)));
  } catch {
    // 忽略本地存储不可用场景
  }
}
