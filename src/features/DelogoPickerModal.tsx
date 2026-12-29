import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Loader2 } from "lucide-react";
import Modal from "../components/Modal";
import { api, native } from "../lib/api";
import {
  DELOGO_MODE_OPTIONS,
  DELOGO_PRESET_RECTS,
  buildPreviewTimestamps,
  moveDelogoRect,
  normalizeDelogoConfig,
  rectFromDragPoints,
  resizeDelogoRect,
  type DelogoRect,
  type DelogoResizeHandle,
  type VideoDelogoConfig,
  type VideoDelogoMode,
  type VideoDelogoPreset,
} from "../lib/video-downloader";

interface DelogoPickerModalProps {
  title: string;
  url: string;
  directUrl?: string | null;
  localPath?: string | null;
  cookiesBrowser?: string;
  durationSec?: number | null;
  thumbnailDataUrl?: string | null;
  hasFfmpeg: boolean;
  initialConfig: VideoDelogoConfig;
  onApply: (config: VideoDelogoConfig) => void;
  onClose: () => void;
}

type DragState =
  | {
      mode: "draw";
      startX: number;
      startY: number;
    }
  | {
      mode: "move";
      startX: number;
      startY: number;
      origin: DelogoRect;
    }
  | {
      mode: "resize";
      handle: DelogoResizeHandle;
      startX: number;
      startY: number;
      origin: DelogoRect;
    };

const HANDLES: DelogoResizeHandle[] = ["nw", "ne", "sw", "se"];

const PRESET_BUTTONS: Array<{
  value: Exclude<VideoDelogoPreset, "custom">;
  label: string;
}> = [
  { value: "bottom_right", label: "右下角" },
  { value: "bottom_left", label: "左下角" },
  { value: "top_right", label: "右上角" },
  { value: "top_left", label: "左上角" },
];

export default function DelogoPickerModal({
  title,
  url,
  directUrl,
  localPath,
  cookiesBrowser,
  durationSec,
  thumbnailDataUrl,
  hasFfmpeg,
  initialConfig,
  onApply,
  onClose,
}: DelogoPickerModalProps) {
  const [draft, setDraft] = useState<VideoDelogoConfig>(() =>
    normalizeDelogoConfig(initialConfig),
  );
  const [activeKey, setActiveKey] = useState<string>(thumbnailDataUrl ? "cover" : "t-0");
  const [frameCache, setFrameCache] = useState<Record<string, string>>(() => {
    const initial: Record<string, string> = {};
    if (thumbnailDataUrl) initial.cover = thumbnailDataUrl;
    return initial;
  });
  const [loadingKey, setLoadingKey] = useState<string | null>(null);
  const [frameError, setFrameError] = useState<string | null>(null);

  const stageRef = useRef<HTMLDivElement>(null);
  const dragRef = useRef<DragState | null>(null);
  const mountedRef = useRef(true);

  const timestampOptions = useMemo(
    () => buildPreviewTimestamps(durationSec),
    [durationSec],
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadFrame = useCallback(
    async (key: string, sec: number) => {
      setActiveKey(key);
      setFrameError(null);
      if (frameCache[key]) return;
      if (!native || !hasFfmpeg) {
        setFrameError("当前环境无法截取视频帧，可直接使用封面或先安装 ffmpeg");
        return;
      }
      setLoadingKey(key);
      try {
        const res = await api.videoDownloaderPreviewFrame({
          localPath: localPath || undefined,
          directUrl: directUrl || undefined,
          url: url || undefined,
          cookiesBrowser:
            cookiesBrowser && cookiesBrowser !== "none" ? cookiesBrowser : undefined,
          timestampSec: sec,
        });
        if (!mountedRef.current) return;
        setFrameCache((prev) => ({ ...prev, [key]: res.dataUrl }));
      } catch (e) {
        if (!mountedRef.current) return;
        setFrameError(e instanceof Error ? e.message : String(e));
      } finally {
        if (mountedRef.current) {
          setLoadingKey((cur) => (cur === key ? null : cur));
        }
      }
    },
    [cookiesBrowser, directUrl, frameCache, hasFfmpeg, localPath, url],
  );

  // 无封面时自动抓取首帧 0s
  useEffect(() => {
    if (!thumbnailDataUrl && hasFfmpeg && native && timestampOptions.length > 0) {
      void loadFrame(timestampOptions[0].key, timestampOptions[0].sec);
    }
    // 仅在打开弹窗时触发一次自动抓取
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const currentImage =
    frameCache[activeKey] ??
    (thumbnailDataUrl ? frameCache.cover : Object.values(frameCache)[0]);

  const toPercentPoint = (clientX: number, clientY: number) => {
    const el = stageRef.current;
    if (!el) return null;
    const rect = el.getBoundingClientRect();
    if (rect.width <= 0 || rect.height <= 0) return null;
    const xPct = Math.min(100, Math.max(0, ((clientX - rect.left) / rect.width) * 100));
    const yPct = Math.min(100, Math.max(0, ((clientY - rect.top) / rect.height) * 100));
    return { xPct, yPct };
  };

  const handleStagePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !currentImage) return;
    const pt = toPercentPoint(e.clientX, e.clientY);
    if (!pt) return;
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = {
      mode: "draw",
      startX: pt.xPct,
      startY: pt.yPct,
    };
    const next = rectFromDragPoints(pt.xPct, pt.yPct, pt.xPct, pt.yPct);
    setDraft((prev) => ({ ...prev, preset: "custom", ...next }));
  };

  const handleSelectionPointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    const pt = toPercentPoint(e.clientX, e.clientY);
    if (!pt) return;
    e.preventDefault();
    e.stopPropagation();
    stageRef.current?.setPointerCapture(e.pointerId);
    dragRef.current = {
      mode: "move",
      startX: pt.xPct,
      startY: pt.yPct,
      origin: {
        xPct: draft.xPct,
        yPct: draft.yPct,
        wPct: draft.wPct,
        hPct: draft.hPct,
      },
    };
  };

  const handleResizePointerDown = (
    e: React.PointerEvent<HTMLSpanElement>,
    handle: DelogoResizeHandle,
  ) => {
    if (e.button !== 0) return;
    const pt = toPercentPoint(e.clientX, e.clientY);
    if (!pt) return;
    e.preventDefault();
    e.stopPropagation();
    stageRef.current?.setPointerCapture(e.pointerId);
    dragRef.current = {
      mode: "resize",
      handle,
      startX: pt.xPct,
      startY: pt.yPct,
      origin: {
        xPct: draft.xPct,
        yPct: draft.yPct,
        wPct: draft.wPct,
        hPct: draft.hPct,
      },
    };
  };

  const handleStagePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    const pt = toPercentPoint(e.clientX, e.clientY);
    if (!pt) return;
    if (drag.mode === "draw") {
      const next = rectFromDragPoints(drag.startX, drag.startY, pt.xPct, pt.yPct);
      setDraft((prev) => ({ ...prev, preset: "custom", ...next }));
    } else if (drag.mode === "move") {
      const next = moveDelogoRect(
        drag.origin,
        pt.xPct - drag.startX,
        pt.yPct - drag.startY,
      );
      setDraft((prev) => ({ ...prev, preset: "custom", ...next }));
    } else {
      const next = resizeDelogoRect(
        drag.origin,
        drag.handle,
        pt.xPct - drag.startX,
        pt.yPct - drag.startY,
      );
      setDraft((prev) => ({ ...prev, preset: "custom", ...next }));
    }
  };

  const handleStagePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!dragRef.current) return;
    dragRef.current = null;
    if (stageRef.current?.hasPointerCapture(e.pointerId)) {
      stageRef.current.releasePointerCapture(e.pointerId);
    }
  };

  return (
    <Modal
      title="框选角标水印区域"
      wide
      onClose={onClose}
      className="vd-picker-modal"
    >
      <div className="vd-picker-toolbar">
        <div className="vd-picker-frames">
          {thumbnailDataUrl && (
            <button
              type="button"
              className={activeKey === "cover" ? "is-active" : undefined}
              onClick={() => {
                setActiveKey("cover");
                setFrameError(null);
              }}
            >
              封面
            </button>
          )}
          {timestampOptions.map((opt) => (
            <button
              key={opt.key}
              type="button"
              className={activeKey === opt.key ? "is-active" : undefined}
              disabled={!hasFfmpeg && !frameCache[opt.key]}
              onClick={() => void loadFrame(opt.key, opt.sec)}
            >
              {loadingKey === opt.key && (
                <Loader2 size={12} className="vd-spin" aria-hidden="true" />
              )}
              {opt.label}
            </button>
          ))}
        </div>
        <span className="vd-picker-tip">
          若角标在播放中才出现，可切换「中段 / 后段」帧定位
        </span>
      </div>

      {frameError && (
        <div className="vd-picker-error" role="alert">
          {frameError}
        </div>
      )}

      <div className="vd-picker-canvas-wrap">
        {currentImage ? (
          <div
            ref={stageRef}
            className="vd-picker-stage"
            onPointerDown={handleStagePointerDown}
            onPointerMove={handleStagePointerMove}
            onPointerUp={handleStagePointerUp}
            onPointerCancel={handleStagePointerUp}
          >
            <img
              src={currentImage}
              alt={title}
              className="vd-picker-img"
              draggable={false}
            />
            <div
              className="vd-picker-selection"
              style={{
                left: `${draft.xPct}%`,
                top: `${draft.yPct}%`,
                width: `${draft.wPct}%`,
                height: `${draft.hPct}%`,
              }}
              onPointerDown={handleSelectionPointerDown}
            >
              <span className="vd-picker-badge">
                {draft.xPct}%, {draft.yPct}% · {draft.wPct}%×{draft.hPct}%
              </span>
              {HANDLES.map((h) => (
                <span
                  key={h}
                  className={`vd-picker-handle is-${h}`}
                  onPointerDown={(e) => handleResizePointerDown(e, h)}
                />
              ))}
            </div>
            {loadingKey && (
              <div className="vd-picker-loading">
                <Loader2 size={16} className="vd-spin" aria-hidden="true" />
                <span>正在截取画面帧…</span>
              </div>
            )}
          </div>
        ) : (
          <div className="vd-picker-empty">
            {loadingKey ? (
              <>
                <Loader2 size={20} className="vd-spin" aria-hidden="true" />
                <span>正在加载视频画面…</span>
              </>
            ) : (
              <span>暂无可用画面预览，请点击上方时间点截取帧</span>
            )}
          </div>
        )}
      </div>

      <div className="vd-picker-footer">
        <div className="vd-picker-presets">
          {DELOGO_MODE_OPTIONS.map((m) => (
            <button
              key={m.value}
              type="button"
              className={draft.mode === m.value ? "is-active" : undefined}
              onClick={() =>
                setDraft((prev) => ({
                  ...prev,
                  mode: m.value as VideoDelogoMode,
                }))
              }
            >
              {m.label}
            </button>
          ))}
          <span className="vd-picker-sep" aria-hidden="true" />
          {PRESET_BUTTONS.map((p) => (
            <button
              key={p.value}
              type="button"
              className={draft.preset === p.value ? "is-active" : undefined}
              onClick={() =>
                setDraft((prev) => ({
                  ...prev,
                  preset: p.value,
                  ...DELOGO_PRESET_RECTS[p.value],
                }))
              }
            >
              {p.label}
            </button>
          ))}
        </div>

        <div className="vd-picker-nums">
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
                step={0.5}
                value={draft[field.key]}
                onChange={(e) =>
                  setDraft((prev) =>
                    normalizeDelogoConfig({
                      ...prev,
                      preset: "custom",
                      [field.key]: Number(e.target.value),
                    }),
                  )
                }
              />
            </label>
          ))}
        </div>

        <div className="vd-picker-actions">
          <button type="button" onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className="primary"
            onClick={() =>
              onApply(
                normalizeDelogoConfig({
                  ...draft,
                  enabled: true,
                }),
              )
            }
          >
            应用区域
          </button>
        </div>
      </div>
    </Modal>
  );
}
