import { invoke } from "@tauri-apps/api/core";
import { Copy, CopyPlus, RefreshCw, Square, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { initializeAppearance } from "./lib/appearance";
import "./theme.css";
import "./liquid-motion.css";
import "./embedded-window.css";

interface EmbeddedTab {
  id: string;
  title: string;
  url: string;
}

interface EmbeddedTabsState {
  tabs: EmbeddedTab[];
  activeId: string | null;
  maximized: boolean;
}

type TabAction = "duplicate" | "refresh" | "select" | "close" | "toggleMaximize";

function EmbeddedWindow() {
  const [state, setState] = useState<EmbeddedTabsState>({
    tabs: [],
    activeId: null,
    maximized: false,
  });
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const generation = useRef(0);
  const mounted = useRef(true);
  const activeTab = useRef<HTMLDivElement>(null);

  useEffect(() => {
    activeTab.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [state.activeId]);

  const refreshState = useCallback(async () => {
    const requestGeneration = generation.current;
    try {
      const next = await invoke<EmbeddedTabsState>("embedded_tabs_state");
      if (mounted.current && requestGeneration === generation.current) {
        setState(next);
        setError((previous) => previous === "无法获取标签页状态，请稍后重试。" ? "" : previous);
      }
    } catch {
      if (mounted.current && requestGeneration === generation.current) {
        setError("无法获取标签页状态，请稍后重试。");
      }
    }
  }, []);

  useEffect(() => {
    mounted.current = true;
    const disposeAppearance = initializeAppearance();
    let stopped = false;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      await refreshState();
      if (!stopped) timer = setTimeout(poll, 1000);
    };
    void poll();
    return () => {
      stopped = true;
      mounted.current = false;
      clearTimeout(timer);
      disposeAppearance();
    };
  }, [refreshState]);

  const performAction = async (action: TabAction, tabId?: string) => {
    if (busy) return;
    generation.current += 1;
    setBusy(true);
    setError("");
    try {
      await invoke("embedded_tab_action", { action, tabId });
      await refreshState();
    } catch {
      if (mounted.current) {
        setError(action === "toggleMaximize" ? "调整窗口大小失败，请重试。" : "标签页操作失败，请重试。");
      }
    } finally {
      if (mounted.current) setBusy(false);
    }
  };

  const resizeWindowLabel = state.maximized ? "还原窗口" : "最大化窗口";
  const ResizeWindowIcon = state.maximized ? Copy : Square;

  return (
    <header className="embedded-toolbar" aria-label="应用窗口工具栏">
      <div className="embedded-tabs" role="group" aria-label="标签页">
        {state.tabs.map((tab) => {
          const label = tab.title.trim() || tab.url || "未命名标签页";
          const active = tab.id === state.activeId;
          return (
            <div className={`embedded-tab${active ? " is-active" : ""}`} key={tab.id}
              ref={active ? activeTab : undefined}>
              <button className="embedded-tab-select" type="button" aria-current={active ? "page" : undefined}
                title={label} disabled={busy} onClick={() => void performAction("select", tab.id)}>
                <span>{label}</span>
              </button>
              <button className="embedded-tab-close" type="button"
                aria-label={`关闭标签页：${label}`} title="关闭标签页" disabled={busy}
                onClick={() => void performAction("close", tab.id)}>
                <X size={14} aria-hidden="true" />
              </button>
            </div>
          );
        })}
      </div>
      {error && <div className="embedded-error" role="alert">
        <span title={error}>{error}</span>
        <button type="button" onClick={() => setError("")} aria-label="关闭错误提示">
          <X size={14} aria-hidden="true" />
        </button>
      </div>}
      <div className="embedded-actions" role="group" aria-label="浏览器操作">
        <button type="button" aria-label="刷新当前标签页"
          title="刷新当前标签页" disabled={busy || !state.activeId}
          onClick={() => void performAction("refresh", state.activeId ?? undefined)}>
          <RefreshCw size={16} aria-hidden="true" />
          <span>刷新</span>
        </button>
        <button type="button" aria-label="复制当前标签页"
          title="复制当前标签页" disabled={busy || !state.activeId}
          onClick={() => void performAction("duplicate", state.activeId ?? undefined)}>
          <CopyPlus size={16} aria-hidden="true" />
          <span>复制标签</span>
        </button>
        <div className="embedded-window-actions">
          <button type="button" aria-label={resizeWindowLabel} title={resizeWindowLabel}
            disabled={busy || !state.activeId} onClick={() => void performAction("toggleMaximize")}>
            <ResizeWindowIcon size={16} aria-hidden="true" />
          </button>
        </div>
      </div>
    </header>
  );
}

createRoot(document.getElementById("root")!).render(<EmbeddedWindow />);
