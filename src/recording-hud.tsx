import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { Maximize2, Minimize2 } from "lucide-react";
import "./recording-hud.css";

interface HudState {
  active: boolean;
  elapsedSec: number;
  level: number;
  markCount: number;
  realtimeMode: boolean;
  title: string;
  subtitle: string;
}

declare global {
  interface Window {
    __perchHudUpdate?: (next: HudState) => void;
  }
}

const DEFAULT_STATE: HudState = {
  active: false,
  elapsedSec: 0,
  level: 0,
  markCount: 0,
  realtimeMode: true,
  title: "会议录音",
  subtitle: "后台持续录音中",
};

function formatClock(totalSeconds: number): string {
  const s = Math.max(0, Math.floor(totalSeconds));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const rem = s % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(rem)}` : `${pad(m)}:${pad(rem)}`;
}

function RecordingHudApp() {
  const [state, setState] = useState<HudState>(DEFAULT_STATE);
  const [expanded, setExpanded] = useState(false);
  const [keepExpanded, setKeepExpanded] = useState(false);
  const [clockSec, setClockSec] = useState(0);
  const [phase, setPhase] = useState(0);

  const syncedAtRef = useRef(Date.now());
  const collapseTimerRef = useRef<number | null>(null);
  const levelRef = useRef(0);
  const expandedRef = useRef(false);
  const keepExpandedRef = useRef(false);

  const clearCollapseTimer = () => {
    if (collapseTimerRef.current !== null) {
      window.clearTimeout(collapseTimerRef.current);
      collapseTimerRef.current = null;
    }
  };

  const setExpandedRemote = (next: boolean) => {
    expandedRef.current = next;
    setExpanded(next);
    void invoke("recording_hud_set_expanded", { expanded: next }).catch(() => undefined);
  };

  useEffect(() => {
    const applyState = (next: HudState) => {
      syncedAtRef.current = Date.now();
      levelRef.current = Math.max(levelRef.current * 0.65, Math.min(1, next.level || 0));
      setState(next);
      setClockSec(next.elapsedSec || 0);
      if (!next.active) {
        clearCollapseTimer();
        keepExpandedRef.current = false;
        setKeepExpanded(false);
        if (expandedRef.current) {
          setExpandedRemote(false);
        }
      }
    };
    window.__perchHudUpdate = applyState;
    void invoke<HudState>("recording_hud_state")
      .then(applyState)
      .catch(() => undefined);
    return () => {
      delete window.__perchHudUpdate;
      clearCollapseTimer();
    };
  }, []);

  useEffect(() => {
    const timer = window.setInterval(() => {
      setPhase((p) => p + 0.35);
      levelRef.current = Math.max(0.08, levelRef.current * 0.9);
      if (state.active) {
        const delta = Math.floor((Date.now() - syncedAtRef.current) / 1000);
        setClockSec(state.elapsedSec + Math.max(0, delta));
      }
    }, 90);
    return () => window.clearInterval(timer);
  }, [state.active, state.elapsedSec]);

  const handleMouseEnter = () => {
    clearCollapseTimer();
    if (!expandedRef.current) setExpandedRemote(true);
  };

  const handleMouseLeave = () => {
    if (keepExpandedRef.current) return;
    clearCollapseTimer();
    collapseTimerRef.current = window.setTimeout(() => {
      collapseTimerRef.current = null;
      if (keepExpandedRef.current) return;
      setExpandedRemote(false);
    }, 200);
  };

  const toggleKeepExpanded = () => {
    clearCollapseTimer();
    if (!keepExpandedRef.current) {
      keepExpandedRef.current = true;
      setKeepExpanded(true);
      if (!expandedRef.current) setExpandedRemote(true);
    } else {
      keepExpandedRef.current = false;
      setKeepExpanded(false);
      setExpandedRemote(false);
    }
  };

  const startDrag = (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if ((e.target as HTMLElement).closest("button")) return;
    void invoke("recording_hud_drag").catch(() => undefined);
  };

  const sendAction = (action: "open" | "mark" | "stop") => {
    void invoke("recording_hud_action", { action }).catch(() => undefined);
  };

  const barCount = expanded ? 12 : 5;
  const lvl = Math.max(0.08, Math.min(1, levelRef.current));

  const renderBars = (wide: boolean) => (
    <span className={`hud-bars${wide ? " is-wide" : ""}`} aria-hidden="true">
      {Array.from({ length: barCount }).map((_, i) => {
        const wave = 0.38 + 0.62 * Math.abs(Math.sin(phase + i * 0.72));
        const height = wide ? 3.5 + 14.5 * lvl * wave : 3.5 + 11.5 * lvl * wave;
        return <span key={i} className="hud-bar" style={{ height }} />;
      })}
    </span>
  );

  return (
    <div
      className={`hud-pill ${expanded ? "is-expanded" : "is-compact"}`}
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
      onMouseDown={startDrag}
      onDoubleClick={(e) => {
        if ((e.target as HTMLElement).closest("button")) return;
        sendAction("open");
      }}
    >
      {!expanded ? (
        <div className="hud-compact-row">
          <span className="hud-left">
            <span className="hud-pulse-dot" />
            {renderBars(false)}
          </span>
          <span className="hud-right">
            {state.markCount > 0 && <span className="hud-mark-dot" />}
            <span className="hud-timer">{formatClock(clockSec)}</span>
          </span>
        </div>
      ) : (
        <>
          <div className="hud-top-row">
            <span className="hud-left">
              <span className="hud-pulse-dot" />
              <span className="hud-mode">
                {state.realtimeMode ? "实时转录" : "会议录音"}
              </span>
            </span>
            <span className="hud-right">
              {state.markCount > 0 && (
                <span className="hud-mark-badge">重点 {state.markCount}</span>
              )}
              <span className="hud-timer">{formatClock(clockSec)}</span>
              <button
                type="button"
                className={`hud-size-btn${keepExpanded ? " is-locked" : ""}`}
                title={keepExpanded ? "缩小为迷你框" : "保持大框（不自动缩小）"}
                aria-label={keepExpanded ? "缩小为迷你框" : "保持大框（不自动缩小）"}
                aria-pressed={keepExpanded}
                onClick={toggleKeepExpanded}
              >
                {keepExpanded ? (
                  <Minimize2 size={11} strokeWidth={2.2} />
                ) : (
                  <Maximize2 size={11} strokeWidth={2.2} />
                )}
              </button>
            </span>
          </div>

          <div className="hud-mid">
            <div className="hud-title-row">
              <span className="hud-title">{state.title || "会议录音"}</span>
              {renderBars(true)}
            </div>
            <span className="hud-subtitle">
              {state.subtitle || "后台持续录音中"}
            </span>
          </div>

          <div className="hud-actions">
            <button
              type="button"
              className="hud-btn is-mark"
              onClick={() => sendAction("mark")}
            >
              重点
            </button>
            <button
              type="button"
              className="hud-btn"
              onClick={() => sendAction("open")}
            >
              打开窗口
            </button>
            <button
              type="button"
              className="hud-btn is-stop"
              onClick={() => sendAction("stop")}
            >
              结束录音
            </button>
          </div>
        </>
      )}
    </div>
  );
}

createRoot(document.getElementById("root")!).render(<RecordingHudApp />);
