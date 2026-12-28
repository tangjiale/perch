import { useState } from "react";
import * as Popover from "@radix-ui/react-popover";
import {
  ArrowUpDown,
  ChevronRight,
  PanelBottom,
  RefreshCw,
  SlidersHorizontal,
} from "lucide-react";
import { useNavigate } from "react-router-dom";
import {
  formatDisplayPercent,
  formatRelativeObservedAt,
  formatResetCountdown,
  formatUsagePrimary,
  isConnectionReadyForUsageBar,
  sortUsageSnapshots,
  type AgentHubConnection,
  type AgentHubUsageSnapshot,
} from "../../lib/agent-hub";
import { ProviderIcon } from "./ProviderIcons";

interface Props {
  connections: AgentHubConnection[];
  snapshots: AgentHubUsageSnapshot[];
  refreshing: boolean;
  refreshingId?: string | null;
  variant?: "panel" | "statusbar";
  showInGlobalStatusbar?: boolean;
  onToggleGlobalStatusbar?: (next: boolean) => void;
  onRefresh: () => void;
  onRefreshOne?: (connectionId: string) => void;
}

function usageProviderLabel(conn: AgentHubConnection): string {
  return conn.agentType === "deepseek_api" ? "DeepSeek" : conn.displayName;
}

function progressTone(
  pct?: number,
  mode: "used" | "remaining" = "used",
): string {
  if (typeof pct !== "number") return "neutral";
  if (mode === "remaining") {
    if (pct <= 10) return "danger";
    if (pct <= 30) return "warn";
    return "ok";
  }
  if (pct >= 90) return "danger";
  if (pct >= 70) return "warn";
  return "ok";
}

const VIEW_MODE_KEY = "perch.agentHub.usageViewMode";
const DISPLAY_MODE_KEY = "perch.agentHub.usageDisplayMode";

function readPref<T extends string>(key: string, allowed: readonly T[], fallback: T): T {
  try {
    const val = window.localStorage.getItem(key) as T | null;
    if (val && allowed.includes(val)) return val;
  } catch {
    // 忽略受限环境下的 localStorage 读取异常
  }
  return fallback;
}

function writePref(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // 忽略受限环境下的 localStorage 写入异常
  }
}

export default function UsageBar({
  connections,
  snapshots,
  refreshing,
  refreshingId = null,
  variant = "panel",
  showInGlobalStatusbar = false,
  onToggleGlobalStatusbar,
  onRefresh,
  onRefreshOne,
}: Props) {
  const [open, setOpen] = useState(false);
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  const [showDisplayOptions, setShowDisplayOptions] = useState(false);
  const [viewMode, setViewMode] = useState<"compact" | "detailed">(() =>
    readPref(VIEW_MODE_KEY, ["compact", "detailed"] as const, "compact"),
  );
  const [displayMode, setDisplayMode] = useState<"used" | "remaining">(() =>
    readPref(DISPLAY_MODE_KEY, ["used", "remaining"] as const, "used"),
  );
  const navigate = useNavigate();

  const updateViewMode = (next: "compact" | "detailed") => {
    setViewMode(next);
    writePref(VIEW_MODE_KEY, next);
  };

  const updateDisplayMode = (next: "used" | "remaining") => {
    setDisplayMode(next);
    writePref(DISPLAY_MODE_KEY, next);
  };

  const grouped = (connId: string) =>
    snapshots.filter((s) => s.connectionId === connId);

  const connectedForPopover = connections.filter(
    (c) => c.visibleInBar && isConnectionReadyForUsageBar(c, grouped(c.id)),
  );
  const visibleConnections = connectedForPopover;

  const hoveredConn = hoveredId
    ? connectedForPopover.find((c) => c.id === hoveredId) || null
    : null;
  const hoveredSnaps = hoveredConn
    ? sortUsageSnapshots(grouped(hoveredConn.id))
    : [];
  const hoveredQuotaSnaps = hoveredSnaps.filter(
    (s) =>
      (s.metricKind === "quota_used_percent" ||
        s.metricKind === "mcp_quota_percent") &&
      typeof s.value === "number" &&
      Number.isFinite(s.value) &&
      s.status !== "unavailable" &&
      s.status !== "auth_required" &&
      s.status !== "error",
  );
  const hoveredCredits = hoveredSnaps.filter(
    (s) =>
      s.metricKind === "credits" &&
      typeof s.value === "number" &&
      Number.isFinite(s.value),
  );
  const hoveredBalances = hoveredSnaps.filter(
    (s) =>
      s.metricKind === "balance" &&
      typeof s.value === "number" &&
      Number.isFinite(s.value),
  );
  const hoveredDaily = hoveredSnaps.filter(
    (s) =>
      s.metricKind === "daily_spend" &&
      typeof s.value === "number" &&
      Number.isFinite(s.value),
  );
  const latestObservedAt = hoveredSnaps.reduce(
    (max, s) => (s.observedAt > max ? s.observedAt : max),
    0,
  );
  const updatedText = formatRelativeObservedAt(latestObservedAt);
  const isHoveredRefreshing = Boolean(
    hoveredConn && (refreshing || refreshingId === hoveredConn.id),
  );

  const goSettings = () => {
    setOpen(false);
    setHoveredId(null);
    setShowDisplayOptions(false);
    navigate("/settings?tab=agent-hub");
  };

  return (
    <div
      className={`ah-usage-bar${variant === "statusbar" ? " in-statusbar" : ""}`}
      role="status"
      aria-label="智能体账户用量状态栏"
    >
      <Popover.Root
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) {
            setHoveredId(null);
            setShowDisplayOptions(false);
          }
        }}
      >
        <Popover.Trigger asChild>
          <div className="ah-usage-items" role="button" tabIndex={0}>
            {visibleConnections.length === 0 ? (
              <span className="ah-usage-chip muted">用量 · 管理账户</span>
            ) : (
              visibleConnections.map((conn) => {
                const summary = formatUsagePrimary(grouped(conn.id));
                const barPct =
                  typeof summary.percent === "number"
                    ? formatDisplayPercent(summary.percent, displayMode)
                    : undefined;
                return (
                  <span
                    key={conn.id}
                    className={`ah-usage-chip tone-${progressTone(barPct, displayMode)}`}
                    title={`${usageProviderLabel(conn)}${summary.label ? ` · ${summary.label}` : ""}`}
                  >
                    <ProviderIcon agentType={conn.agentType} size={13} />
                    <strong>
                      {typeof barPct === "number" ? `${barPct}%` : summary.text}
                    </strong>
                    {summary.secondary && (
                      <span className="ah-usage-secondary">
                        · {summary.secondary}
                      </span>
                    )}
                  </span>
                );
              })
            )}
          </div>
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Content
            className="ah-usage-popover-wrap"
            side="top"
            align="start"
            sideOffset={8}
            collisionPadding={12}
            onMouseLeave={() => setHoveredId(null)}
          >
            <div className="ah-usage-popover">
              <div className="ah-usage-pop-head">
                <div>
                  <strong>使用量</strong>
                  <span className="muted"> · 所有智能体</span>
                </div>
                <div className="ah-usage-pop-actions">
                  <button
                    type="button"
                    className="ah-icon-btn"
                    onClick={onRefresh}
                    disabled={refreshing}
                    title="手动刷新用量（不触发模型推理）"
                    aria-label="手动刷新用量"
                  >
                    <RefreshCw
                      size={13}
                      className={refreshing ? "ah-spin" : undefined}
                    />
                  </button>
                  <button
                    type="button"
                    className={`ah-icon-btn${showDisplayOptions ? " active" : ""}`}
                    onClick={() => {
                      setShowDisplayOptions((prev) => {
                        const next = !prev;
                        if (next) setHoveredId(null);
                        return next;
                      });
                    }}
                    title="视图与显示选项"
                    aria-label="视图与显示选项"
                    aria-expanded={showDisplayOptions}
                  >
                    <SlidersHorizontal size={13} />
                  </button>
                </div>
              </div>

              <div className="ah-usage-pop-list">
                {connectedForPopover.length === 0 ? (
                  <div className="ah-usage-pop-empty muted">
                    暂无已连接且可读取用量的智能体
                  </div>
                ) : (
                  connectedForPopover.map((conn) => {
                    const list = sortUsageSnapshots(grouped(conn.id));
                    const primary = formatUsagePrimary(list);
                    const countdown = formatResetCountdown(primary.resetAt);
                    const displayPct =
                      typeof primary.percent === "number"
                        ? formatDisplayPercent(primary.percent, displayMode)
                        : undefined;
                    const rowMeta = [countdown, primary.shortWindowTag]
                      .filter(Boolean)
                      .join(" ");
                    const isActive = hoveredId === conn.id;

                    if (viewMode === "detailed") {
                      const quotaItems = list.filter(
                        (s) =>
                          (s.metricKind === "quota_used_percent" ||
                            s.metricKind === "mcp_quota_percent") &&
                          typeof s.value === "number" &&
                          Number.isFinite(s.value) &&
                          s.status !== "unavailable" &&
                          s.status !== "auth_required" &&
                          s.status !== "error",
                      );
                      const creditItems = list.filter(
                        (s) =>
                          s.metricKind === "credits" &&
                          typeof s.value === "number" &&
                          Number.isFinite(s.value),
                      );
                      const balanceItems = list.filter(
                        (s) =>
                          s.metricKind === "balance" &&
                          typeof s.value === "number" &&
                          Number.isFinite(s.value),
                      );
                      const dailyItems = list.filter(
                        (s) =>
                          s.metricKind === "daily_spend" &&
                          typeof s.value === "number" &&
                          Number.isFinite(s.value),
                      );
                      const earliestResetMs = quotaItems
                        .map((s) => (s.resetAt ? Date.parse(s.resetAt) : NaN))
                        .filter((ms) => Number.isFinite(ms))
                        .sort((a, b) => a - b)[0];
                      const earliestCountdown = Number.isFinite(earliestResetMs)
                        ? formatResetCountdown(new Date(earliestResetMs).toISOString())
                        : "";

                      return (
                        <button
                          key={conn.id}
                          type="button"
                          className={`ah-usage-pop-row detailed${isActive ? " active" : ""}`}
                          onMouseEnter={() => {
                            setShowDisplayOptions(false);
                            setHoveredId(conn.id);
                          }}
                          onFocus={() => {
                            setShowDisplayOptions(false);
                            setHoveredId(conn.id);
                          }}
                          onClick={goSettings}
                        >
                          <div className="ah-usage-detail-main">
                            <div className="ah-usage-detail-head">
                              <ProviderIcon agentType={conn.agentType} size={16} />
                              <strong className="ah-usage-pop-title">
                                {usageProviderLabel(conn)}
                              </strong>
                              {earliestCountdown && (
                                <span className="ah-usage-reset">
                                  {earliestCountdown}后重置
                                </span>
                              )}
                            </div>
                            <div className="ah-usage-detail-metrics">
                              {quotaItems.map((s) => {
                                const pct = formatDisplayPercent(
                                  s.value ?? 0,
                                  displayMode,
                                );
                                return (
                                  <span key={s.id} className="ah-detail-metric-item">
                                    <span className="muted">{s.windowLabel}</span>
                                    <span className="ah-usage-track">
                                      <span
                                        className={`ah-usage-fill tone-${progressTone(pct, displayMode)}`}
                                        style={{
                                          width: `${Math.min(100, Math.max(pct > 0 ? 2 : 0, pct))}%`,
                                        }}
                                      />
                                    </span>
                                    <strong>{pct}%</strong>
                                  </span>
                                );
                              })}
                              {creditItems.map((s) => (
                                <span key={s.id} className="ah-detail-metric-item muted">
                                  可用积分 {Math.floor(s.value ?? 0)}
                                </span>
                              ))}
                              {balanceItems.map((s) => (
                                <span key={s.id} className="ah-detail-metric-item">
                                  <strong>
                                    {s.unit}
                                    {(s.value ?? 0).toFixed(2)}
                                  </strong>
                                </span>
                              ))}
                              {dailyItems.map((s) => (
                                <span key={s.id} className="ah-detail-metric-item">
                                  <strong>
                                    今日 {s.unit}
                                    {(s.value ?? 0) === 0
                                      ? "0"
                                      : (s.value ?? 0).toFixed(2)}
                                  </strong>
                                </span>
                              ))}
                            </div>
                          </div>
                          <ChevronRight size={14} className="muted" />
                        </button>
                      );
                    }

                    return (
                      <button
                        key={conn.id}
                        type="button"
                        className={`ah-usage-pop-row${isActive ? " active" : ""}`}
                        onMouseEnter={() => {
                          setShowDisplayOptions(false);
                          setHoveredId(conn.id);
                        }}
                        onFocus={() => {
                          setShowDisplayOptions(false);
                          setHoveredId(conn.id);
                        }}
                        onClick={goSettings}
                      >
                        <span className="ah-usage-pop-name">
                          <ProviderIcon agentType={conn.agentType} size={15} />
                          <span className="ah-usage-pop-title">
                            {usageProviderLabel(conn)}
                          </span>
                        </span>
                        <span className="ah-usage-pop-right">
                          {rowMeta && (
                            <span className="ah-usage-reset">{rowMeta}</span>
                          )}
                          {typeof displayPct === "number" && (
                            <span className="ah-usage-track">
                              <span
                                className={`ah-usage-fill tone-${progressTone(displayPct, displayMode)}`}
                                style={{
                                  width: `${Math.min(100, Math.max(displayPct > 0 ? 2 : 0, displayPct))}%`,
                                }}
                              />
                            </span>
                          )}
                          <strong className="ah-usage-val">
                            {typeof displayPct === "number"
                              ? `${displayPct}%`
                              : primary.text}
                            {primary.secondary ? ` ${primary.secondary}` : ""}
                          </strong>
                          <ChevronRight size={13} className="muted" />
                        </span>
                      </button>
                    );
                  })
                )}
              </div>

              <div className="ah-usage-pop-footer">
                <button type="button" onClick={goSettings}>
                  <span>管理账户…</span>
                  <ChevronRight size={14} />
                </button>
              </div>
            </div>

            {showDisplayOptions && (
              <div
                className="ah-usage-options-flyout"
                role="dialog"
                aria-label="视图与显示选项"
              >
                <div className="ah-options-group">
                  <span className="ah-options-label">视图</span>
                  <div className="ah-seg-group" role="group" aria-label="视图模式">
                    <button
                      type="button"
                      className={`ah-seg-btn${viewMode === "detailed" ? " active" : ""}`}
                      onClick={() => updateViewMode("detailed")}
                    >
                      详细
                    </button>
                    <button
                      type="button"
                      className={`ah-seg-btn${viewMode === "compact" ? " active" : ""}`}
                      onClick={() => updateViewMode("compact")}
                    >
                      精简
                    </button>
                  </div>
                </div>
                <div className="ah-options-group">
                  <span className="ah-options-label">显示</span>
                  <div className="ah-seg-group" role="group" aria-label="百分比显示模式">
                    <button
                      type="button"
                      className={`ah-seg-btn${displayMode === "remaining" ? " active" : ""}`}
                      onClick={() => updateDisplayMode("remaining")}
                    >
                      剩余
                    </button>
                    <button
                      type="button"
                      className={`ah-seg-btn${displayMode === "used" ? " active" : ""}`}
                      onClick={() => updateDisplayMode("used")}
                    >
                      已用
                    </button>
                  </div>
                </div>
                {onToggleGlobalStatusbar && (
                  <div className="ah-options-group">
                    <span className="ah-options-label">显示位置</span>
                    <div className="ah-seg-group" role="group" aria-label="用量条显示位置">
                      <button
                        type="button"
                        className={`ah-seg-btn${showInGlobalStatusbar ? " active" : ""}`}
                        onClick={() => onToggleGlobalStatusbar(true)}
                      >
                        全局底栏
                      </button>
                      <button
                        type="button"
                        className={`ah-seg-btn${!showInGlobalStatusbar ? " active" : ""}`}
                        onClick={() => onToggleGlobalStatusbar(false)}
                      >
                        仅 Agent Hub
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}

            {hoveredConn && !showDisplayOptions && (
              <div
                className="ah-usage-flyout"
                role="region"
                aria-label={`${usageProviderLabel(hoveredConn)} 用量详情`}
              >
                <div className="ah-flyout-head">
                  <span className="ah-flyout-title">
                    <ProviderIcon agentType={hoveredConn.agentType} size={16} />
                    <strong>{usageProviderLabel(hoveredConn)}</strong>
                  </span>
                  <span className="ah-flyout-head-right">
                    {updatedText && (
                      <span className="ah-flyout-updated muted">
                        更新于 {updatedText}
                      </span>
                    )}
                    <button
                      type="button"
                      className="ah-icon-btn"
                      onClick={(e) => {
                        e.stopPropagation();
                        if (onRefreshOne) {
                          onRefreshOne(hoveredConn.id);
                        } else {
                          onRefresh();
                        }
                      }}
                      disabled={isHoveredRefreshing}
                      title={`刷新 ${usageProviderLabel(hoveredConn)} 用量`}
                      aria-label={`刷新 ${usageProviderLabel(hoveredConn)} 用量`}
                    >
                      <RefreshCw
                        size={13}
                        className={isHoveredRefreshing ? "ah-spin" : undefined}
                      />
                    </button>
                  </span>
                </div>

                <div className="ah-flyout-card">
                  <div className="ah-flyout-subhead">
                    <span className="ah-flyout-account">
                      {hoveredConn.accountLabel ||
                        (hoveredConn.kind === "usage_only"
                          ? "仅用量订阅"
                          : "系统默认")}
                    </span>
                    {hoveredQuotaSnaps.length > 0 && (
                      <button
                        type="button"
                        className="ah-mode-toggle"
                        onClick={() =>
                          updateDisplayMode(
                            displayMode === "used" ? "remaining" : "used",
                          )
                        }
                        title="切换显示已用或剩余比例"
                      >
                        <span>{displayMode === "used" ? "已用" : "剩余"}</span>
                        <ArrowUpDown size={11} />
                      </button>
                    )}
                  </div>

                  {hoveredQuotaSnaps.map((s) => {
                    const pct = formatDisplayPercent(
                      s.value ?? 0,
                      displayMode,
                    );
                    const reset = formatResetCountdown(s.resetAt);
                    return (
                      <div key={s.id} className="ah-flyout-metric">
                        <div className="ah-flyout-metric-top">
                          <span className="ah-flyout-metric-label">
                            <strong>{s.windowLabel}</strong>
                            {reset && (
                              <span className="muted"> · {reset}后重置</span>
                            )}
                          </span>
                          <strong className="ah-flyout-metric-val">
                            {pct}%
                          </strong>
                        </div>
                        <div className="ah-flyout-track">
                          <span
                            className={`ah-usage-fill tone-${progressTone(pct, displayMode)}`}
                            style={{
                              width: `${Math.min(100, Math.max(pct > 0 ? 2 : 0, pct))}%`,
                            }}
                          />
                        </div>
                      </div>
                    );
                  })}

                  {hoveredCredits.map((s) => (
                    <div key={s.id} className="ah-flyout-extra">
                      <strong>积分</strong>
                      <span className="muted">
                        可用积分 {Math.floor(s.value ?? 0)}
                      </span>
                    </div>
                  ))}

                  {hoveredBalances.map((s) => (
                    <div key={s.id} className="ah-flyout-extra">
                      <strong>{s.windowLabel}</strong>
                      <span>
                        {s.unit}
                        {(s.value ?? 0).toFixed(2)}
                      </span>
                    </div>
                  ))}

                  {hoveredConn.agentType === "opencode_go" &&
                    hoveredBalances.length === 0 && (
                      <div className="ah-flyout-extra">
                        <strong>Zen 余额</strong>
                        <span className="muted">不可用</span>
                        <span className="ah-flyout-note muted">
                          此用量响应中不包含余额
                        </span>
                      </div>
                    )}

                  {hoveredDaily.map((s) => (
                    <div key={s.id} className="ah-flyout-extra">
                      <strong>今日消费</strong>
                      <span>
                        {s.unit}
                        {(s.value ?? 0) === 0
                          ? "0"
                          : (s.value ?? 0).toFixed(2)}
                      </span>
                    </div>
                  ))}
                </div>

                <div className="ah-flyout-footer">
                  <button type="button" onClick={goSettings}>
                    <span>管理账户…</span>
                    <ChevronRight size={14} />
                  </button>
                </div>
              </div>
            )}
          </Popover.Content>
        </Popover.Portal>
      </Popover.Root>

      <div className="ah-usage-bar-actions">
        {onToggleGlobalStatusbar && (
          <button
            type="button"
            className={`ah-icon-btn${showInGlobalStatusbar ? " active" : ""}`}
            onClick={() => onToggleGlobalStatusbar(!showInGlobalStatusbar)}
            title={
              showInGlobalStatusbar
                ? "移回 Agent Hub 页面底栏"
                : "固定显示到最底部全局状态栏"
            }
            aria-label={
              showInGlobalStatusbar
                ? "移回 Agent Hub 页面底栏"
                : "固定显示到最底部全局状态栏"
            }
          >
            <PanelBottom size={13} />
          </button>
        )}
        <button
          type="button"
          className="ah-icon-btn"
          onClick={onRefresh}
          disabled={refreshing}
          title="刷新只读用量（零推理消耗）"
          aria-label="刷新用量"
        >
          <RefreshCw size={13} className={refreshing ? "ah-spin" : undefined} />
        </button>
      </div>
    </div>
  );
}
