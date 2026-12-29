import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  ClipboardPaste,
  Crop,
  Download,
  Film,
  FolderOpen,
  Link2,
  Loader2,
  Play,
  RefreshCw,
  Square,
  Trash2,
  X,
} from "lucide-react";
import GlassSelect from "../components/GlassSelect";
import DelogoPickerModal from "./DelogoPickerModal";
import { api, native } from "../lib/api";
import { subscribeNative } from "../lib/native-listener";
import type { StorageInfo } from "../lib/types";
import {
  COOKIE_BROWSER_OPTIONS,
  DELOGO_MODE_OPTIONS,
  DELOGO_PRESET_OPTIONS,
  DELOGO_PRESET_RECTS,
  detectVideoPlatform,
  extractVideoUrls,
  formatMediaDuration,
  formatMediaSize,
  normalizeDelogoConfig,
  readVideoDownloadHistory,
  readVideoDownloaderPrefs,
  saveVideoDownloadHistory,
  saveVideoDownloaderPrefs,
  type VideoDelogoMode,
  type VideoDelogoPreset,
  type VideoDownloadHistoryItem,
  type VideoDownloadProgress,
  type VideoDownloaderEnv,
  type VideoParseResult,
} from "../lib/video-downloader";
import "./video-downloader.css";

interface VideoTaskItem {
  id: string;
  url: string;
  platform: string;
  status:
    | "parsing"
    | "ready"
    | "starting"
    | "downloading"
    | "merging"
    | "completed"
    | "cancelled"
    | "failed";
  parsed?: VideoParseResult;
  formatId: string;
  downloadCover: boolean;
  percent?: number | null;
  speed?: string | null;
  eta?: string | null;
  downloadedBytes?: number | null;
  totalBytes?: number | null;
  filePath?: string | null;
  message?: string | null;
  error?: string | null;
}

const makeTaskId = () =>
  typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID()
    : `vd-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function VideoDownloaderTool({
  info,
  notify,
}: {
  info: StorageInfo;
  notify: (text: string) => void;
}) {
  const prefKey = `perch.videoDownloader.prefs:${JSON.stringify([info.workspaceId, info.dataRoot])}`;
  const historyKey = `perch.videoDownloader.history:${JSON.stringify([info.workspaceId, info.dataRoot])}`;

  const [env, setEnv] = useState<VideoDownloaderEnv | null>(null);
  const [loadingEnv, setLoadingEnv] = useState(false);
  const [installingEngine, setInstallingEngine] = useState(false);
  const [enginePercent, setEnginePercent] = useState<number | null>(null);

  const [prefs, setPrefs] = useState(() => readVideoDownloaderPrefs(prefKey));
  const [history, setHistory] = useState<VideoDownloadHistoryItem[]>(() =>
    readVideoDownloadHistory(historyKey),
  );
  const [rawInput, setRawInput] = useState("");
  const [parsing, setParsing] = useState(false);
  const [tasks, setTasks] = useState<VideoTaskItem[]>([]);
  const [showDelogoEditor, setShowDelogoEditor] = useState(false);
  const [pickerTaskId, setPickerTaskId] = useState<string | null>(null);

  const pickerTask = useMemo(
    () => (pickerTaskId ? tasks.find((t) => t.id === pickerTaskId) ?? null : null),
    [pickerTaskId, tasks],
  );

  const openPickerForFirstVideo = () => {
    const firstVideo = tasks.find((t) => {
      if (!t.parsed) return false;
      const fmt = t.parsed.formats.find((f) => f.id === t.formatId);
      return !fmt?.audioOnly;
    });
    if (!firstVideo) {
      notify("请先解析一条视频链接，即可在视频画面上框选角标区域");
      return;
    }
    setPickerTaskId(firstVideo.id);
  };

  const tasksRef = useRef(tasks);
  tasksRef.current = tasks;

  const effectiveSaveDir = prefs.saveDir || env?.defaultSaveDir || "";

  useEffect(() => {
    saveVideoDownloaderPrefs(prefKey, prefs);
  }, [prefKey, prefs]);

  useEffect(() => {
    saveVideoDownloadHistory(historyKey, history);
  }, [historyKey, history]);

  const loadEnv = useCallback(async () => {
    if (!native) return;
    setLoadingEnv(true);
    try {
      const next = await api.videoDownloaderEnv();
      setEnv(next);
    } catch (e) {
      notify(`检测下载内核失败：${errText(e)}`);
    } finally {
      setLoadingEnv(false);
    }
  }, [notify]);

  useEffect(() => {
    void loadEnv();
  }, [loadEnv]);

  useEffect(() => {
    if (!native) return;
    const dispose = subscribeNative<VideoDownloadProgress>(
      "video-downloader-progress",
      ({ payload }) => {
        if (!payload) return;
        if (payload.taskId === "__engine__") {
          setEnginePercent(payload.percent ?? null);
          return;
        }
        setTasks((prev) =>
          prev.map((item) => {
            if (item.id !== payload.taskId) return item;
            const nextStatus = payload.status as VideoTaskItem["status"];
            if (nextStatus === "completed" && item.status !== "completed") {
              const chosenFormat = item.parsed?.formats.find((f) => f.id === item.formatId);
              const entry: VideoDownloadHistoryItem = {
                id: item.id,
                url: item.url,
                platform: item.parsed?.platform ?? item.platform,
                title: item.parsed?.title ?? item.url,
                formatLabel: chosenFormat?.label ?? "默认画质",
                filePath: payload.filePath ?? item.filePath,
                saveDir: effectiveSaveDir,
                completedAt: Date.now(),
              };
              setHistory((h) => [entry, ...h.filter((x) => x.id !== entry.id)].slice(0, 50));
            }
            return {
              ...item,
              status: nextStatus,
              percent: payload.percent ?? item.percent,
              speed: payload.speed ?? null,
              eta: payload.eta ?? null,
              downloadedBytes: payload.downloadedBytes ?? item.downloadedBytes,
              totalBytes: payload.totalBytes ?? item.totalBytes,
              filePath: payload.filePath ?? item.filePath,
              message: payload.message ?? null,
              error: nextStatus === "failed" ? payload.message ?? "下载失败" : null,
            };
          }),
        );
      },
    );
    return () => {
      void dispose();
    };
  }, [effectiveSaveDir]);

  const handleInstallEngine = async () => {
    if (!native || installingEngine) return;
    setInstallingEngine(true);
    setEnginePercent(0);
    try {
      const next = await api.videoDownloaderInstallEngine();
      setEnv(next);
      notify("yt-dlp 内核安装/更新完成");
    } catch (e) {
      notify(`安装内核失败：${errText(e)}`);
    } finally {
      setInstallingEngine(false);
      setEnginePercent(null);
    }
  };

  const handlePickSaveDir = async () => {
    if (!native) return;
    const picked = await open({
      directory: true,
      multiple: false,
      defaultPath: effectiveSaveDir || undefined,
      title: "选择视频保存目录",
    });
    if (typeof picked === "string" && picked.trim()) {
      setPrefs((prev) => ({ ...prev, saveDir: picked }));
    }
  };

  const handlePasteClipboard = async () => {
    try {
      const text = await navigator.clipboard.readText();
      if (!text.trim()) {
        notify("剪贴板为空");
        return;
      }
      setRawInput((prev) => (prev.trim() ? `${prev.trim()}\n${text.trim()}` : text.trim()));
    } catch (e) {
      notify(`读取剪贴板失败：${errText(e)}`);
    }
  };

  const parseSingleItem = async (itemId: string, url: string) => {
    setTasks((prev) =>
      prev.map((t) =>
        t.id === itemId
          ? { ...t, status: "parsing", message: "正在解析链接…", error: null }
          : t,
      ),
    );
    try {
      const parsed = await api.videoDownloaderParse(
        url,
        prefs.cookiesBrowser === "none" ? undefined : prefs.cookiesBrowser,
      );
      setTasks((prev) =>
        prev.map((t) =>
          t.id === itemId
            ? {
                ...t,
                platform: parsed.platform,
                status: "ready",
                parsed,
                formatId: parsed.formats[0]?.id ?? "best",
                message: null,
                error: null,
              }
            : t,
        ),
      );
    } catch (e) {
      setTasks((prev) =>
        prev.map((t) =>
          t.id === itemId
            ? {
                ...t,
                status: "failed",
                message: null,
                error: errText(e),
              }
            : t,
        ),
      );
    }
  };

  const handleParse = async () => {
    if (!native) {
      notify("请在栖点桌面应用中使用视频链接下载");
      return;
    }
    const urls = extractVideoUrls(rawInput);
    if (urls.length === 0) {
      notify("未识别到有效的 http(s) 视频链接");
      return;
    }
    setParsing(true);
    const created: VideoTaskItem[] = urls.map((url) => ({
      id: makeTaskId(),
      url,
      platform: detectVideoPlatform(url),
      status: "parsing",
      formatId: "best",
      downloadCover: prefs.downloadCover,
      message: "正在解析链接…",
    }));
    setTasks((prev) => [...created, ...prev]);
    setRawInput("");

    await Promise.all(created.map((item) => parseSingleItem(item.id, item.url)));
    setParsing(false);
  };

  const startDownload = async (item: VideoTaskItem) => {
    if (!native) return;
    if (!effectiveSaveDir) {
      notify("请先选择保存目录");
      return;
    }
    setTasks((prev) =>
      prev.map((t) =>
        t.id === item.id
          ? { ...t, status: "starting", percent: 0, speed: null, eta: null, error: null }
          : t,
      ),
    );
    const chosenFormat = item.parsed?.formats.find((f) => f.id === item.formatId);
    const shouldDelogo =
      prefs.delogo.enabled && Boolean(env?.ffmpegPath) && !chosenFormat?.audioOnly;
    try {
      await api.videoDownloaderStart({
        taskId: item.id,
        url: item.parsed?.canonicalUrl || item.url,
        title: item.parsed?.title,
        formatId: item.formatId,
        saveDir: effectiveSaveDir,
        cookiesBrowser:
          prefs.cookiesBrowser === "none" ? undefined : prefs.cookiesBrowser,
        downloadCover: item.downloadCover,
        directDownloadUrl: item.parsed?.directDownloadUrl ?? undefined,
        delogo: shouldDelogo ? prefs.delogo : undefined,
      });
    } catch (e) {
      setTasks((prev) =>
        prev.map((t) =>
          t.id === item.id
            ? { ...t, status: "failed", error: errText(e), message: null }
            : t,
        ),
      );
    }
  };

  const handleDownloadAll = () => {
    const readyItems = tasksRef.current.filter((t) => t.status === "ready");
    if (readyItems.length === 0) return;
    for (const item of readyItems) {
      void startDownload(item);
    }
  };

  const handleCancel = async (taskId: string) => {
    if (!native) return;
    try {
      await api.videoDownloaderCancel(taskId);
    } catch (e) {
      notify(`取消失败：${errText(e)}`);
    }
  };

  const handleOpenPath = async (path?: string | null, reveal = false) => {
    if (!native || !path) return;
    try {
      await api.videoDownloaderOpenPath(path, reveal);
    } catch (e) {
      notify(`打开失败：${errText(e)}`);
    }
  };

  const readyCount = useMemo(
    () => tasks.filter((t) => t.status === "ready").length,
    [tasks],
  );
  const completedCount = useMemo(
    () => tasks.filter((t) => t.status === "completed").length,
    [tasks],
  );

  return (
    <div className="vd-tool">
      {/* 合并后的紧凑输入与环境栏 */}
      <div className="tool-panel">
        <div className="vd-input-head">
          <div className="vd-env-chips">
            <span className={`vd-chip ${env?.ytDlpPath ? "is-ready" : "is-missing"}`}>
              <Film size={12} aria-hidden="true" />
              {env?.ytDlpPath
                ? `yt-dlp ${env.ytDlpVersion ?? ""}${env.managedYtDlp ? "（内置）" : "（系统）"}`
                : "未检测到 yt-dlp"}
            </span>
            <span className={`vd-chip ${env?.ffmpegPath ? "is-ready" : "is-missing"}`}>
              {env?.ffmpegPath
                ? `${env.ffmpegVersion || "ffmpeg 已就绪"}`
                : "未检测到 ffmpeg"}
            </span>
          </div>

          <div className="vd-env-actions">
            <button
              type="button"
              disabled={!native || installingEngine}
              onClick={() => void handleInstallEngine()}
            >
              {installingEngine ? (
                <Loader2 size={13} className="vd-spin" aria-hidden="true" />
              ) : (
                <Download size={13} aria-hidden="true" />
              )}
              {installingEngine
                ? enginePercent !== null
                  ? `下载内核 ${Math.round(enginePercent)}%`
                  : "下载内核…"
                : env?.ytDlpPath
                  ? "更新内核"
                  : "安装内核"}
            </button>
            <button
              type="button"
              disabled={!native || loadingEnv}
              onClick={() => void loadEnv()}
              title="重新探测本机内核"
            >
              <RefreshCw size={13} className={loadingEnv ? "vd-spin" : undefined} aria-hidden="true" />
              刷新
            </button>
          </div>
        </div>

        <textarea
          className="vd-textarea"
          value={rawInput}
          onChange={(e) => setRawInput(e.target.value)}
          placeholder="粘贴抖音、B站、小红书、快手、YouTube、TikTok、X 等整段分享文案或视频直链（支持一次多条，Cmd/Ctrl + Enter 解析）"
          onKeyDown={(e) => {
            if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
              e.preventDefault();
              void handleParse();
            }
          }}
        />

        <div className="vd-controls-row">
          <div className="vd-settings-inline">
            <label className="vd-save-dir-field">
              <span>保存目录</span>
              <div className="vd-save-dir-group">
                <input
                  type="text"
                  value={effectiveSaveDir}
                  onChange={(e) =>
                    setPrefs((prev) => ({ ...prev, saveDir: e.target.value }))
                  }
                  placeholder="默认 ~/Downloads/Perch"
                />
                <button
                  type="button"
                  disabled={!native}
                  onClick={() => void handlePickSaveDir()}
                  title="选择保存目录"
                >
                  <FolderOpen size={14} aria-hidden="true" />
                  选择
                </button>
                <button
                  type="button"
                  disabled={!native || !effectiveSaveDir}
                  onClick={() => void handleOpenPath(effectiveSaveDir, false)}
                  title="打开保存目录"
                >
                  打开
                </button>
              </div>
            </label>

            <div className="vd-cookie-field">
              <label htmlFor="vd-cookie-select">浏览器 Cookie</label>
              <GlassSelect
                id="vd-cookie-select"
                aria-label="浏览器 Cookie 来源"
                options={COOKIE_BROWSER_OPTIONS.map((o) => ({
                  value: o.value,
                  label: o.label,
                }))}
                value={prefs.cookiesBrowser}
                onValueChange={(val) =>
                  setPrefs((prev) => ({ ...prev, cookiesBrowser: val }))
                }
              />
            </div>
          </div>

          <div className="vd-submit-actions">
            <button type="button" onClick={() => void handlePasteClipboard()}>
              <ClipboardPaste size={14} aria-hidden="true" />
              粘贴
            </button>
            {rawInput && (
              <button type="button" onClick={() => setRawInput("")}>
                清空
              </button>
            )}
            <button
              type="button"
              className="primary"
              disabled={!native || parsing || !rawInput.trim()}
              onClick={() => void handleParse()}
            >
              {parsing ? (
                <Loader2 size={14} className="vd-spin" aria-hidden="true" />
              ) : (
                <Link2 size={14} aria-hidden="true" />
              )}
              {parsing ? "解析中…" : "解析链接"}
            </button>
          </div>
        </div>

        <div className="vd-delogo-bar">
          <div className="vd-delogo-row">
            <label className="vd-cover-toggle">
              <input
                type="checkbox"
                checked={prefs.delogo.enabled && Boolean(env?.ffmpegPath)}
                disabled={!env?.ffmpegPath}
                onChange={(e) =>
                  setPrefs((prev) => ({
                    ...prev,
                    delogo: { ...prev.delogo, enabled: e.target.checked },
                  }))
                }
              />
              <span>
                去除角标水印
                {!env?.ffmpegPath && "（需先安装 ffmpeg）"}
              </span>
            </label>

            {prefs.delogo.enabled && Boolean(env?.ffmpegPath) && (
              <>
                <div className="vd-delogo-mode">
                  <GlassSelect
                    aria-label="去角标水印修复模式"
                    options={DELOGO_MODE_OPTIONS.map((o) => ({
                      value: o.value,
                      label: o.label,
                    }))}
                    value={prefs.delogo.mode}
                    onValueChange={(val) =>
                      setPrefs((prev) => ({
                        ...prev,
                        delogo: {
                          ...prev.delogo,
                          mode: (val === "soft" ? "soft" : "smart") as VideoDelogoMode,
                        },
                      }))
                    }
                  />
                </div>
                <div className="vd-delogo-preset">
                  <GlassSelect
                    aria-label="角标水印位置预设"
                    options={DELOGO_PRESET_OPTIONS.map((o) => ({
                      value: o.value,
                      label: o.label,
                    }))}
                    value={prefs.delogo.preset}
                    onValueChange={(val) => {
                      const preset = val as VideoDelogoPreset;
                      if (preset === "custom") {
                        setShowDelogoEditor(true);
                        setPrefs((prev) => ({
                          ...prev,
                          delogo: { ...prev.delogo, preset: "custom" },
                        }));
                        return;
                      }
                      const rect = DELOGO_PRESET_RECTS[preset];
                      setPrefs((prev) => ({
                        ...prev,
                        delogo: { ...prev.delogo, preset, ...rect },
                      }));
                    }}
                  />
                </div>
                <button
                  type="button"
                  className="vd-delogo-toggle-btn"
                  onClick={() => setShowDelogoEditor((v) => !v)}
                >
                  {showDelogoEditor ? "收起微调" : "微调区域"}
                </button>
                <span className="vd-delogo-hint">
                  {prefs.delogo.mode === "soft"
                    ? "对框选圆角区域做平滑融合，适合实心贴纸或静态画面"
                    : "自动识别静止文字笔触并用周边纹理修复，尽量保留背景细节"}
                </span>
              </>
            )}
            {Boolean(env?.ffmpegPath) && (
              <button
                type="button"
                className="vd-delogo-toggle-btn"
                onClick={openPickerForFirstVideo}
              >
                <Crop size={12} aria-hidden="true" />
                画面框选
              </button>
            )}
          </div>

          {prefs.delogo.enabled && Boolean(env?.ffmpegPath) && showDelogoEditor && (
            <div className="vd-delogo-editor">
              {(
                [
                  { key: "xPct", label: "X%" },
                  { key: "yPct", label: "Y%" },
                  { key: "wPct", label: "宽%" },
                  { key: "hPct", label: "高%" },
                ] as const
              ).map((field) => (
                <label key={field.key} className="vd-delogo-num">
                  <span>{field.label}</span>
                  <input
                    type="number"
                    min={field.key === "xPct" || field.key === "yPct" ? 0 : 1}
                    max={field.key === "xPct" || field.key === "yPct" ? 99 : 100}
                    step={1}
                    value={prefs.delogo[field.key]}
                    onChange={(e) =>
                      setPrefs((prev) => ({
                        ...prev,
                        delogo: normalizeDelogoConfig({
                          ...prev.delogo,
                          preset: "custom",
                          [field.key]: Number(e.target.value),
                        }),
                      }))
                    }
                  />
                </label>
              ))}
              <button
                type="button"
                className="vd-delogo-toggle-btn"
                onClick={() =>
                  setPrefs((prev) => ({
                    ...prev,
                    delogo: {
                      ...prev.delogo,
                      preset: "bottom_right",
                      ...DELOGO_PRESET_RECTS.bottom_right,
                    },
                  }))
                }
              >
                重置预设
              </button>
            </div>
          )}
        </div>
      </div>

      {/* 当前解析与下载列表 */}
      {tasks.length > 0 && (
        <div className="tool-panel">
          <div className="vd-section-head">
            <h3>解析与下载队列（{tasks.length}）</h3>
            <div className="vd-section-actions">
              {readyCount > 0 && (
                <button type="button" className="primary" onClick={handleDownloadAll}>
                  <Download size={14} aria-hidden="true" />
                  全部下载（{readyCount}）
                </button>
              )}
              {completedCount > 0 && (
                <button
                  type="button"
                  onClick={() =>
                    setTasks((prev) => prev.filter((t) => t.status !== "completed"))
                  }
                >
                  清空已完成
                </button>
              )}
            </div>
          </div>

          <div className="vd-task-list">
            {tasks.map((item) => {
              const duration = formatMediaDuration(item.parsed?.durationSec);
              const isBusy =
                item.status === "starting" ||
                item.status === "downloading" ||
                item.status === "merging";
              const chosenFormat = item.parsed?.formats.find((f) => f.id === item.formatId);
              const showDelogoPreview =
                prefs.delogo.enabled && Boolean(env?.ffmpegPath) && !chosenFormat?.audioOnly;
              const canPickFrame =
                Boolean(item.parsed) && Boolean(env?.ffmpegPath) && !chosenFormat?.audioOnly;
              const formatOptions = (item.parsed?.formats ?? []).map((f) => ({
                value: f.id,
                label: f.filesize
                  ? `${f.label} · ${formatMediaSize(f.filesize)}`
                  : f.label,
              }));
              return (
                <article key={item.id} className="vd-task-card">
                  <div
                    className={`vd-thumb-wrap${canPickFrame ? " is-pickable" : ""}`}
                    role={canPickFrame ? "button" : undefined}
                    tabIndex={canPickFrame ? 0 : undefined}
                    title={canPickFrame ? "点击打开画面框选去角标水印区域" : undefined}
                    onClick={canPickFrame ? () => setPickerTaskId(item.id) : undefined}
                    onKeyDown={
                      canPickFrame
                        ? (e) => {
                            if (e.key === "Enter" || e.key === " ") {
                              e.preventDefault();
                              setPickerTaskId(item.id);
                            }
                          }
                        : undefined
                    }
                  >
                    {item.parsed?.thumbnailDataUrl ? (
                      <img src={item.parsed.thumbnailDataUrl} alt={item.parsed.title} />
                    ) : item.status === "parsing" ? (
                      <Loader2 size={22} className="vd-spin" aria-hidden="true" />
                    ) : (
                      <Film size={24} aria-hidden="true" />
                    )}
                    {showDelogoPreview && (
                      <span
                        className="vd-delogo-box"
                        title={`去角标区域：${prefs.delogo.xPct}%, ${prefs.delogo.yPct}% · ${prefs.delogo.wPct}%×${prefs.delogo.hPct}%`}
                        style={{
                          left: `${prefs.delogo.xPct}%`,
                          top: `${prefs.delogo.yPct}%`,
                          width: `${prefs.delogo.wPct}%`,
                          height: `${prefs.delogo.hPct}%`,
                        }}
                      />
                    )}
                    {canPickFrame && (
                      <span className="vd-thumb-pick-hint">
                        <Crop size={12} aria-hidden="true" />
                        框选
                      </span>
                    )}
                    {duration && <span className="vd-duration-badge">{duration}</span>}
                  </div>

                  <div className="vd-task-body">
                    <div className="vd-task-top">
                      <div className="vd-task-title-wrap">
                        <span className="vd-platform-tag">
                          {item.parsed?.platform ?? item.platform}
                        </span>
                        <h4 className="vd-task-title" title={item.parsed?.title ?? item.url}>
                          {item.parsed?.title ?? item.url}
                        </h4>
                        {item.parsed?.uploader && (
                          <span className="vd-task-author">{item.parsed.uploader}</span>
                        )}
                        {item.parsed?.engine === "douyin_fallback" && (
                          <span className="vd-task-author">无水印直链</span>
                        )}
                        {item.parsed?.engine === "direct" && (
                          <span className="vd-task-author">直链</span>
                        )}
                      </div>

                      <button
                        type="button"
                        className="icon-button"
                        style={{ width: 24, height: 24, minHeight: 24 }}
                        title="移除任务"
                        onClick={() => {
                          if (isBusy) void handleCancel(item.id);
                          setTasks((prev) => prev.filter((t) => t.id !== item.id));
                        }}
                      >
                        <X size={14} />
                      </button>
                    </div>

                    {item.status === "parsing" && (
                      <div className="vd-progress-meta">
                        <span>正在提取视频信息与可选画质…</span>
                      </div>
                    )}

                    {item.parsed &&
                      (item.status === "ready" ||
                        item.status === "cancelled" ||
                        item.status === "failed") && (
                        <div className="vd-task-controls">
                          <div className="vd-format-select">
                            <GlassSelect
                              aria-label="选择画质或音频格式"
                              options={formatOptions}
                              value={item.formatId}
                              onValueChange={(val) =>
                                setTasks((prev) =>
                                  prev.map((t) =>
                                    t.id === item.id ? { ...t, formatId: val } : t,
                                  ),
                                )
                              }
                            />
                          </div>
                          {item.parsed.engine === "yt-dlp" && (
                            <label className="vd-cover-toggle">
                              <input
                                type="checkbox"
                                checked={item.downloadCover}
                                onChange={(e) =>
                                  setTasks((prev) =>
                                    prev.map((t) =>
                                      t.id === item.id
                                        ? { ...t, downloadCover: e.target.checked }
                                        : t,
                                    ),
                                  )
                                }
                              />
                              <span>保存封面</span>
                            </label>
                          )}
                          <div className="vd-task-buttons">
                            {canPickFrame && (
                              <button
                                type="button"
                                onClick={() => setPickerTaskId(item.id)}
                                title="在视频画面上拖拽框选角标水印区域"
                              >
                                <Crop size={13} aria-hidden="true" />
                                框选
                              </button>
                            )}
                            <button
                              type="button"
                              className="primary"
                              onClick={() => void startDownload(item)}
                            >
                              <Download size={13} aria-hidden="true" />
                              {item.status === "ready" ? "下载" : "重试"}
                            </button>
                          </div>
                        </div>
                      )}

                    {!item.parsed && item.status === "failed" && (
                      <div className="vd-error-row">
                        <span className="vd-error-text" title={item.error ?? undefined}>
                          {item.error}
                        </span>
                        <div className="vd-task-buttons">
                          <button
                            type="button"
                            onClick={() => void parseSingleItem(item.id, item.url)}
                          >
                            <RefreshCw size={12} aria-hidden="true" />
                            重试
                          </button>
                        </div>
                      </div>
                    )}

                    {(isBusy || item.status === "completed") && (
                      <div className="vd-progress-wrap">
                        <div className="vd-progress-track">
                          <div
                            className={`vd-progress-fill${
                              item.status === "completed" ? " is-done" : ""
                            }`}
                            style={{
                              width: `${Math.max(
                                2,
                                Math.min(100, item.percent ?? (isBusy ? 15 : 100)),
                              )}%`,
                            }}
                          />
                        </div>
                        <div className="vd-progress-meta">
                          <span>
                            {item.status === "starting" && "准备下载…"}
                            {item.status === "downloading" &&
                              [
                                item.percent != null
                                  ? `${item.percent.toFixed(1)}%`
                                  : "下载中",
                                item.speed,
                                item.eta ? `剩余 ${item.eta}` : null,
                                item.downloadedBytes != null && item.totalBytes != null
                                  ? `${formatMediaSize(item.downloadedBytes)} / ${formatMediaSize(item.totalBytes)}`
                                  : null,
                              ]
                                .filter(Boolean)
                                .join(" · ")}
                            {item.status === "merging" &&
                              (item.message || "正在合并音视频…")}
                            {item.status === "completed" && (
                              <span style={{ color: "#059669", display: "inline-flex", alignItems: "center", gap: 4 }}>
                                <CheckCircle2 size={13} aria-hidden="true" />
                                已保存到本地
                              </span>
                            )}
                          </span>

                          <div className="vd-section-actions">
                            {isBusy && (
                              <button
                                type="button"
                                onClick={() => void handleCancel(item.id)}
                              >
                                <Square size={12} aria-hidden="true" />
                                取消
                              </button>
                            )}
                            {item.status === "completed" && (
                              <>
                                {item.filePath && (
                                  <button
                                    type="button"
                                    onClick={() => void handleOpenPath(item.filePath, false)}
                                  >
                                    <Play size={12} aria-hidden="true" />
                                    打开文件
                                  </button>
                                )}
                                <button
                                  type="button"
                                  onClick={() =>
                                    void handleOpenPath(
                                      item.filePath || effectiveSaveDir,
                                      Boolean(item.filePath),
                                    )
                                  }
                                >
                                  <FolderOpen size={12} aria-hidden="true" />
                                  定位目录
                                </button>
                                <button
                                  type="button"
                                  onClick={() => void startDownload(item)}
                                  title="按当前设置重新下载"
                                >
                                  <RefreshCw size={12} aria-hidden="true" />
                                  重下
                                </button>
                              </>
                            )}
                          </div>
                        </div>
                      </div>
                    )}

                    {item.parsed && item.error && (
                      <div className="vd-error-text" title={item.error}>
                        {item.error}
                      </div>
                    )}
                    {item.status === "cancelled" && (
                      <div className="vd-progress-meta">已取消下载</div>
                    )}
                  </div>
                </article>
              );
            })}
          </div>
        </div>
      )}

      {/* 最近下载记录 */}
      {history.length > 0 && (
        <div className="tool-panel">
          <div className="vd-section-head">
            <h3>最近下载（{history.length}）</h3>
            <button type="button" onClick={() => setHistory([])}>
              清空记录
            </button>
          </div>
          <div className="vd-history-list">
            {history.map((h) => (
              <div key={h.id} className="vd-history-item">
                <div className="vd-history-info">
                  <div className="vd-history-title" title={h.title}>
                    {h.title}
                  </div>
                  <div className="vd-history-sub">
                    {h.platform} · {h.formatLabel} ·{" "}
                    {new Date(h.completedAt).toLocaleString("zh-CN", { hour12: false })}
                  </div>
                </div>
                <div className="vd-history-actions">
                  {h.filePath && (
                    <button
                      type="button"
                      className="icon-button"
                      title="打开文件"
                      onClick={() => void handleOpenPath(h.filePath, false)}
                    >
                      <Play size={14} />
                    </button>
                  )}
                  <button
                    type="button"
                    className="icon-button"
                    title="定位文件"
                    onClick={() =>
                      void handleOpenPath(h.filePath || h.saveDir, Boolean(h.filePath))
                    }
                  >
                    <FolderOpen size={14} />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    title="删除记录"
                    onClick={() =>
                      setHistory((prev) => prev.filter((x) => x.id !== h.id))
                    }
                  >
                    <Trash2 size={14} />
                  </button>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      <p className="vd-disclaimer">
        仅用于个人学习、研究与合法备份，请确保对下载内容拥有合法权利或授权。Cookie 仅临时传给本地 yt-dlp 子进程，栖点不会保存或上传浏览器 Cookie。
      </p>

      {pickerTask?.parsed && (
        <DelogoPickerModal
          title={pickerTask.parsed.title}
          url={pickerTask.parsed.canonicalUrl || pickerTask.url}
          directUrl={pickerTask.parsed.directDownloadUrl}
          localPath={pickerTask.status === "completed" ? pickerTask.filePath : null}
          cookiesBrowser={prefs.cookiesBrowser}
          durationSec={pickerTask.parsed.durationSec}
          thumbnailDataUrl={pickerTask.parsed.thumbnailDataUrl}
          hasFfmpeg={Boolean(env?.ffmpegPath)}
          initialConfig={prefs.delogo}
          onClose={() => setPickerTaskId(null)}
          onApply={(nextConfig) => {
            setPrefs((prev) => ({ ...prev, delogo: nextConfig }));
            setPickerTaskId(null);
            notify("已更新角标水印区域");
          }}
        />
      )}
    </div>
  );
}
