import { useEffect, useState } from "react";
import { ChevronDown, ChevronRight, RefreshCw, Eye, EyeOff } from "lucide-react";
import { api, native } from "../../lib/api";
import {
  DEFAULT_USAGE_PREFERENCES,
  USAGE_AUTO_REFRESH_OPTIONS,
  formatResetCountdown,
  formatUsageStatusText,
  resolveDefaultExecModelSelection,
  resolveDefaultModelSelection,
  sortUsageSnapshots,
  type AgentHubConnection,
  type AgentHubModel,
  type AgentHubUsagePreferences,
  type AgentHubUsageSnapshot,
} from "../../lib/agent-hub";
import { subscribeNative } from "../../lib/native-listener";
import GlassSelect from "../../components/GlassSelect";
import ModelAgentPicker from "./ModelAgentPicker";
import { ProviderIcon } from "./ProviderIcons";
import "./agent-hub.css";

interface Props {
  notify: (message: string) => void;
}

function barTone(pct?: number | null): string {
  if (typeof pct !== "number") return "neutral";
  if (pct >= 90) return "danger";
  if (pct >= 70) return "warn";
  return "ok";
}

export default function AgentHubSettings({ notify }: Props) {
  const [connections, setConnections] = useState<AgentHubConnection[]>([]);
  const [models, setModels] = useState<AgentHubModel[]>([]);
  const [refreshingModels, setRefreshingModels] = useState(false);
  const [snapshots, setSnapshots] = useState<AgentHubUsageSnapshot[]>([]);
  const [usagePrefs, setUsagePrefs] = useState<AgentHubUsagePreferences>(
    DEFAULT_USAGE_PREFERENCES,
  );
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [refreshing, setRefreshing] = useState(false);
  const [refreshingOne, setRefreshingOne] = useState<Record<string, boolean>>({});
  const [probing, setProbing] = useState<Record<string, boolean>>({});
  const [saving, setSaving] = useState<Record<string, boolean>>({});
  const [cardFeedback, setCardFeedback] = useState<
    Record<string, { tone: "ok" | "error" | "info"; text: string }>
  >({});
  const [pathDrafts, setPathDrafts] = useState<Record<string, string>>({});
  const [secretDrafts, setSecretDrafts] = useState<Record<string, string>>({});

  async function loadAll() {
    if (!native) return;
    // 先秒开本地 SQLite 账户、用量与偏好，不让模型探测阻塞首屏渲染。
    const [conns, snaps, prefs] = await Promise.all([
      api.agentHubConnectionsList(),
      api.agentHubUsageList(),
      api.agentHubUsagePreferences(),
    ]);
    setConnections(conns);
    setSnapshots(snaps);
    setUsagePrefs(prefs);
    const nextDrafts: Record<string, string> = {};
    for (const c of conns) {
      nextDrafts[c.id] = c.binaryPath || "";
    }
    setPathDrafts(nextDrafts);

    // 模型列表优先走缓存秒回，后台刷新完成后通过事件自动同步。
    void api
      .agentHubModelsList(false)
      .then((modelList) => setModels(modelList))
      .catch(() => {});
  }

  async function refreshModels() {
    if (!native) return;
    setRefreshingModels(true);
    try {
      const modelList = await api.agentHubModelsList(true);
      setModels(modelList);
    } catch (e) {
      notify(String(e));
    } finally {
      setRefreshingModels(false);
    }
  }

  useEffect(() => {
    void loadAll().catch((e) => notify(String(e)));
  }, []);

  useEffect(() => {
    if (!native) return;
    const unsubUsage = subscribeNative<AgentHubUsageSnapshot[]>(
      "agent-hub-usage-updated",
      ({ payload }) => {
        if (Array.isArray(payload)) {
          setSnapshots(payload);
          void api.agentHubConnectionsList().then(setConnections).catch(() => {});
        }
      },
    );
    const unsubPrefs = subscribeNative<AgentHubUsagePreferences>(
      "agent-hub-usage-prefs-updated",
      ({ payload }) => {
        if (payload && typeof payload.showInGlobalStatusbar === "boolean") {
          setUsagePrefs(payload);
        }
      },
    );
    const unsubModels = subscribeNative<AgentHubModel[]>(
      "agent-hub-models-updated",
      ({ payload }) => {
        if (Array.isArray(payload)) {
          setModels(payload);
        }
      },
    );
    return () => {
      unsubUsage();
      unsubPrefs();
      unsubModels();
    };
  }, []);

  async function saveUsagePrefs(patch: Partial<AgentHubUsagePreferences>) {
    try {
      const saved = await api.agentHubUsagePreferencesSave({
        ...usagePrefs,
        ...patch,
      });
      setUsagePrefs(saved);
      notify("已更新用量展示与自动刷新设置");
    } catch (e) {
      notify(String(e));
    }
  }

  async function refreshAll() {
    setRefreshing(true);
    try {
      const snaps = await api.agentHubUsageRefresh();
      setSnapshots(snaps);
      await loadAll();
      notify("已刷新本地 Agent 探测与只读用量");
    } catch (e) {
      notify(String(e));
    } finally {
      setRefreshing(false);
    }
  }

  async function probeOne(id: string) {
    setProbing((p) => ({ ...p, [id]: true }));
    setCardFeedback((f) => ({ ...f, [id]: { tone: "info", text: "正在探测 CLI 与模型…" } }));
    try {
      const res = await api.agentHubProbe(id);
      setCardFeedback((f) => ({
        ...f,
        [id]: { tone: res.ok ? "ok" : "error", text: res.message },
      }));
      notify(res.message);
      await loadAll();
    } catch (e) {
      const text = String(e);
      setCardFeedback((f) => ({ ...f, [id]: { tone: "error", text } }));
      notify(text);
    } finally {
      setProbing((p) => ({ ...p, [id]: false }));
    }
  }

  async function refreshUsageOne(id: string) {
    setRefreshingOne((r) => ({ ...r, [id]: true }));
    setCardFeedback((f) => ({ ...f, [id]: { tone: "info", text: "正在查询最新用量…" } }));
    try {
      const snaps = await api.agentHubUsageRefresh(id);
      setSnapshots(snaps);
      await loadAll();
      setCardFeedback((f) => ({
        ...f,
        [id]: { tone: "ok", text: "✓ 已刷新最新只读用量" },
      }));
    } catch (e) {
      await loadAll().catch(() => {});
      const text = String(e);
      setCardFeedback((f) => ({ ...f, [id]: { tone: "error", text } }));
    } finally {
      setRefreshingOne((r) => ({ ...r, [id]: false }));
    }
  }

  async function savePatch(
    id: string,
    patch: Record<string, unknown>,
    msg: string,
    refreshUsageAfter = false,
  ): Promise<boolean> {
    setSaving((s) => ({ ...s, [id]: true }));
    setCardFeedback((f) => ({
      ...f,
      [id]: {
        tone: "info",
        text: refreshUsageAfter ? "正在保存并查询最新用量…" : "正在保存…",
      },
    }));
    try {
      await api.agentHubConnectionSave({ id, ...patch });
      if (refreshUsageAfter) {
        const snaps = await api.agentHubUsageRefresh(id);
        setSnapshots(snaps);
      }
      await loadAll();
      setCardFeedback((f) => ({ ...f, [id]: { tone: "ok", text: `✓ ${msg}` } }));
      notify(msg);
      return true;
    } catch (e) {
      // 即使刷新远端失败，密钥本身可能已保存，重新拉取一次本地状态。
      await loadAll().catch(() => {});
      const text = String(e);
      setCardFeedback((f) => ({ ...f, [id]: { tone: "error", text } }));
      notify(text);
      return false;
    } finally {
      setSaving((s) => ({ ...s, [id]: false }));
    }
  }

  const hasCustomDefault = Boolean(
    usagePrefs.defaultConnectionId && usagePrefs.defaultModelId,
  );
  const hasCustomExecDefault = Boolean(
    usagePrefs.defaultExecConnectionId && usagePrefs.defaultExecModelId,
  );
  const effectiveDefault = resolveDefaultModelSelection(models, usagePrefs);
  const effectiveExecDefault = resolveDefaultExecModelSelection(
    models,
    usagePrefs,
  );
  const executors = connections.filter((c) => c.kind === "executor");

  return (
    <section className="ah-settings">
      <div className="ah-settings-head">
        <div>
          <h2>AI 提供商账户与本地 Agent</h2>
          <p className="muted">
            连接本机已安装的原生 CLI，只读读取账户额度、积分与余额，绝不复制登录态或将凭证写入交接包。
          </p>
        </div>
        <button
          type="button"
          className="primary"
          onClick={() => void refreshAll()}
          disabled={refreshing || !native}
        >
          <RefreshCw size={14} className={refreshing ? "ah-spin" : undefined} />{" "}
          刷新用量
        </button>
      </div>

      <div className="ah-usage-prefs-bar">
        <div className="ah-usage-prefs-row">
          <label className="ah-usage-prefs-toggle">
            <input
              type="checkbox"
              checked={usagePrefs.showInGlobalStatusbar}
              disabled={!native}
              onChange={(e) =>
                void saveUsagePrefs({ showInGlobalStatusbar: e.target.checked })
              }
            />
            <span>在最底部全局状态栏显示用量（替换“本地工作空间”）</span>
          </label>
          <div className="ah-usage-prefs-interval">
            <span className="muted">自动刷新</span>
            <GlassSelect
              className="ah-refresh-select"
              value={String(usagePrefs.autoRefreshMinutes)}
              options={USAGE_AUTO_REFRESH_OPTIONS.map((o) => ({
                value: o.value,
                label: o.label,
              }))}
              onValueChange={(val) =>
                void saveUsagePrefs({ autoRefreshMinutes: Number(val) })
              }
            />
          </div>
        </div>
        <div className="ah-usage-prefs-divider" />
        <div className="ah-usage-prefs-row">
          <div className="ah-default-model-label">
            <span>默认模型（直跑 / 规划）</span>
            <span className="muted">
              直接执行时用作执行模型，多 Agent 协作模式下用作规划模型
            </span>
          </div>
          <div className="ah-default-model-controls">
            {hasCustomDefault && (
              <button
                type="button"
                className="ah-default-reset-btn"
                disabled={!native}
                onClick={() =>
                  void saveUsagePrefs({
                    defaultConnectionId: null,
                    defaultModelId: null,
                    defaultEffort: null,
                    defaultFastMode: false,
                  })
                }
              >
                恢复自动
              </button>
            )}
            <ModelAgentPicker
              connections={connections}
              models={models}
              selectedConnectionId={effectiveDefault.connectionId}
              selectedModelId={effectiveDefault.modelId}
              effort={effectiveDefault.effort}
              fastMode={effectiveDefault.fastMode}
              disabled={!native}
              refreshing={refreshingModels}
              onSelect={(next) =>
                void saveUsagePrefs({
                  defaultConnectionId: next.connectionId,
                  defaultModelId: next.modelId,
                  defaultEffort: next.effort ?? effectiveDefault.effort,
                  defaultFastMode: next.fastMode ?? false,
                })
              }
              onEffortChange={(nextEffort) => {
                if (!effectiveDefault.modelId) return;
                void saveUsagePrefs({
                  defaultConnectionId: effectiveDefault.connectionId,
                  defaultModelId: effectiveDefault.modelId,
                  defaultEffort: nextEffort,
                  defaultFastMode: effectiveDefault.fastMode,
                });
              }}
              onFastChange={(nextFast) => {
                if (!effectiveDefault.modelId) return;
                void saveUsagePrefs({
                  defaultConnectionId: effectiveDefault.connectionId,
                  defaultModelId: effectiveDefault.modelId,
                  defaultEffort: effectiveDefault.effort,
                  defaultFastMode: nextFast,
                });
              }}
              onRefresh={() => void refreshModels()}
            />
          </div>
        </div>
        <div className="ah-usage-prefs-divider" />
        <div className="ah-usage-prefs-row">
          <div className="ah-default-model-label">
            <span>默认执行模型（协作实现）</span>
            <span className="muted">
              {hasCustomExecDefault
                ? "「规划并实现」模式下，方案批准后默认交接给该模型实现"
                : "未单独指定时跟随默认模型"}
            </span>
          </div>
          <div className="ah-default-model-controls">
            {hasCustomExecDefault && (
              <button
                type="button"
                className="ah-default-reset-btn"
                disabled={!native}
                onClick={() =>
                  void saveUsagePrefs({
                    defaultExecConnectionId: null,
                    defaultExecModelId: null,
                    defaultExecEffort: null,
                    defaultExecFastMode: false,
                  })
                }
              >
                跟随默认
              </button>
            )}
            <ModelAgentPicker
              roleBadge="执行"
              connections={connections}
              models={models}
              selectedConnectionId={effectiveExecDefault.connectionId}
              selectedModelId={effectiveExecDefault.modelId}
              effort={effectiveExecDefault.effort}
              fastMode={effectiveExecDefault.fastMode}
              disabled={!native}
              refreshing={refreshingModels}
              onSelect={(next) =>
                void saveUsagePrefs({
                  defaultExecConnectionId: next.connectionId,
                  defaultExecModelId: next.modelId,
                  defaultExecEffort: next.effort ?? effectiveExecDefault.effort,
                  defaultExecFastMode: next.fastMode ?? false,
                })
              }
              onEffortChange={(nextEffort) => {
                if (!effectiveExecDefault.modelId) return;
                void saveUsagePrefs({
                  defaultExecConnectionId: effectiveExecDefault.connectionId,
                  defaultExecModelId: effectiveExecDefault.modelId,
                  defaultExecEffort: nextEffort,
                  defaultExecFastMode: effectiveExecDefault.fastMode,
                });
              }}
              onFastChange={(nextFast) => {
                if (!effectiveExecDefault.modelId) return;
                void saveUsagePrefs({
                  defaultExecConnectionId: effectiveExecDefault.connectionId,
                  defaultExecModelId: effectiveExecDefault.modelId,
                  defaultExecEffort: effectiveExecDefault.effort,
                  defaultExecFastMode: nextFast,
                });
              }}
              onRefresh={() => void refreshModels()}
            />
          </div>
        </div>
      </div>

      <div className="ah-account-list">
        {connections.map((conn) => {
          const isOpen = Boolean(expanded[conn.id]);
          const connSnaps = sortUsageSnapshots(
            snapshots.filter((s) => s.connectionId === conn.id),
          );
          const quotaSnaps = connSnaps.filter(
            (s) =>
              s.metricKind === "quota_used_percent" ||
              s.metricKind === "mcp_quota_percent",
          );
          const balanceSnap = connSnaps.find(
            (s) => s.metricKind === "balance",
          );
          const dailySnap = connSnaps.find(
            (s) => s.metricKind === "daily_spend" && typeof s.value === "number",
          );
          const creditsSnap = connSnaps.find(
            (s) => s.metricKind === "credits" && typeof s.value === "number",
          );
          const cliReady =
            conn.kind === "executor" ? Boolean(conn.resolvedPath) : true;

          return (
            <div key={conn.id} className="ah-account-card">
              <div
                className="ah-account-summary"
                role="button"
                tabIndex={0}
                onClick={() =>
                  setExpanded((p) => ({ ...p, [conn.id]: !p[conn.id] }))
                }
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    setExpanded((p) => ({ ...p, [conn.id]: !p[conn.id] }));
                  }
                }}
              >
                <div className="ah-account-left">
                  <ProviderIcon agentType={conn.agentType} size={18} />
                  <strong>{conn.displayName}</strong>
                  <span className="ah-tag">
                    {conn.kind === "usage_only" ? "仅用量" : "系统默认"}
                  </span>
                  {conn.kind === "executor" && (
                    <span
                      className="ah-tag"
                      style={{
                        color: cliReady ? "#2f9e66" : "var(--ink-muted, var(--muted))",
                      }}
                    >
                      {cliReady ? "已连接" : "未安装"}
                    </span>
                  )}
                  {conn.accountLabel && (
                    <span className="muted" style={{ fontSize: 12 }}>
                      {conn.accountLabel}
                    </span>
                  )}
                </div>

                <div className="ah-account-metrics">
                  {quotaSnaps.slice(0, 2).map((s) => (
                    <div key={s.id} className="ah-mini-window">
                      <span className="muted">{s.windowLabel}</span>
                      {typeof s.value === "number" ? (
                        <>
                          <span className="ah-usage-track">
                            <span
                              className={`ah-usage-fill tone-${barTone(s.value)}`}
                              style={{
                                width: `${Math.min(100, Math.max(2, Math.round(s.value)))}%`,
                              }}
                            />
                          </span>
                          <strong>已用 {Math.round(s.value)}%</strong>
                        </>
                      ) : (
                        <span className="muted">
                          {formatUsageStatusText(s.status, conn.id)}
                        </span>
                      )}
                    </div>
                  ))}
                  {creditsSnap && typeof creditsSnap.value === "number" && (
                    <span className="ah-tag">
                      {Math.floor(creditsSnap.value)} 积分
                    </span>
                  )}
                  {balanceSnap &&
                    (typeof balanceSnap.value === "number" ? (
                      <strong>
                        {balanceSnap.unit}
                        {balanceSnap.value.toFixed(2)}
                      </strong>
                    ) : (
                      <span className="muted" style={{ fontSize: 12 }}>
                        {formatUsageStatusText(balanceSnap.status, conn.id)}
                      </span>
                    ))}
                  {dailySnap && typeof dailySnap.value === "number" && (
                    <strong>
                      今日 {dailySnap.unit}
                      {dailySnap.value === 0 ? "0" : dailySnap.value.toFixed(2)}
                    </strong>
                  )}
                  <button
                    type="button"
                    className="ah-icon-btn"
                    title={conn.visibleInBar ? "在用量栏与列表中显示" : "已在用量栏与列表中隐藏"}
                    onClick={(e) => {
                      e.stopPropagation();
                      void savePatch(
                        conn.id,
                        { visibleInBar: !conn.visibleInBar },
                        conn.visibleInBar ? "已从用量栏与列表隐藏" : "已在用量栏与列表中显示",
                      );
                    }}
                  >
                    {conn.visibleInBar ? <Eye size={14} /> : <EyeOff size={14} />}
                  </button>
                  {isOpen ? <ChevronDown size={15} /> : <ChevronRight size={15} />}
                </div>
              </div>

              {isOpen && (
                <div className="ah-account-detail">
                  {conn.kind === "executor" ? (
                    <>
                      <div className="ah-detail-row">
                        <span className="muted">探测路径</span>
                        <code>{conn.resolvedPath || "未检测到"}</code>
                        <span className="muted">版本</span>
                        <span>{conn.detectedVersion || "未探测"}</span>
                      </div>
                      <div className="ah-detail-row">
                        <label htmlFor={`ah-path-${conn.id}`}>手动覆盖路径</label>
                        <input
                          id={`ah-path-${conn.id}`}
                          type="text"
                          placeholder="留空自动探测 Homebrew / ~/.local/bin / nvm"
                          value={pathDrafts[conn.id] ?? ""}
                          onChange={(e) =>
                            setPathDrafts((d) => ({
                              ...d,
                              [conn.id]: e.target.value,
                            }))
                          }
                        />
                        <button
                          type="button"
                          disabled={Boolean(saving[conn.id])}
                          onClick={() =>
                            void savePatch(
                              conn.id,
                              { binaryPath: pathDrafts[conn.id] || "" },
                              "已保存路径配置",
                            )
                          }
                        >
                          {saving[conn.id] ? "保存中…" : "保存路径"}
                        </button>
                        <button
                          type="button"
                          disabled={Boolean(probing[conn.id])}
                          onClick={() => void probeOne(conn.id)}
                        >
                          {probing[conn.id] ? "探测中…" : "连接探测"}
                        </button>
                        <button
                          type="button"
                          disabled={Boolean(refreshingOne[conn.id])}
                          onClick={() => void refreshUsageOne(conn.id)}
                        >
                          {refreshingOne[conn.id] ? "查询中…" : "刷新用量"}
                        </button>
                      </div>
                      {conn.agentType === "kimi" && (
                        <>
                          <div className="ah-detail-row">
                            <label>套餐站点</label>
                            <div style={{ minWidth: 220 }}>
                              <GlassSelect
                                value={String(conn.config?.site || "cn")}
                                options={[
                                  {
                                    value: "cn",
                                    label: "国内站 (api.kimi.com)",
                                  },
                                  {
                                    value: "global",
                                    label: "国际站 (api.kimi.ai)",
                                  },
                                ]}
                                onValueChange={(val) =>
                                  void savePatch(
                                    conn.id,
                                    {
                                      config: {
                                        ...(conn.config || {}),
                                        site: val,
                                      },
                                    },
                                    "已切换 Kimi Code 站点",
                                    true,
                                  )
                                }
                              />
                            </div>
                            <span
                              className="muted"
                              style={{ fontSize: 12, flex: 1, minWidth: 180 }}
                            >
                              优先自动读取本机 ~/.kimi-code/config.toml（兼容 ~/.kimi/config.toml），同时支持 Kimi Code 订阅额度与 Moonshot 平台余额。
                            </span>
                          </div>
                          <div className="ah-detail-row">
                            <label htmlFor={`ah-key-${conn.id}`}>
                              可选 Kimi Code 额度 Key（本地 AES-256-GCM 加密）
                            </label>
                            <input
                              id={`ah-key-${conn.id}`}
                              type="password"
                              placeholder={
                                conn.hasSecret
                                  ? "已保存（输入新值覆盖）"
                                  : "留空时自动读取 ~/.kimi-code/config.toml"
                              }
                              value={secretDrafts[conn.id] ?? ""}
                              onChange={(e) =>
                                setSecretDrafts((d) => ({
                                  ...d,
                                  [conn.id]: e.target.value,
                                }))
                              }
                            />
                            <button
                              type="button"
                              className="primary"
                              disabled={Boolean(saving[conn.id])}
                              onClick={() => {
                                const val = (secretDrafts[conn.id] || "").trim();
                                if (!val) {
                                  setCardFeedback((f) => ({
                                    ...f,
                                    [conn.id]: {
                                      tone: "error",
                                      text: "请先输入 API Key",
                                    },
                                  }));
                                  return;
                                }
                                void savePatch(
                                  conn.id,
                                  { secret: val },
                                  "密钥已加密保存并同步最新用量",
                                  true,
                                ).then((ok) => {
                                  if (ok) {
                                    setSecretDrafts((d) => ({
                                      ...d,
                                      [conn.id]: "",
                                    }));
                                  }
                                });
                              }}
                            >
                              {saving[conn.id] ? "保存查询中…" : "保存密钥"}
                            </button>
                            {conn.hasSecret && (
                              <button
                                type="button"
                                disabled={Boolean(saving[conn.id])}
                                onClick={() =>
                                  void savePatch(
                                    conn.id,
                                    { clearSecret: true },
                                    "已清除覆盖密钥",
                                    true,
                                  )
                                }
                              >
                                清除
                              </button>
                            )}
                          </div>
                        </>
                      )}
                    </>
                  ) : (
                    <>
                      {(conn.agentType === "glm_coding_plan" ||
                        conn.agentType === "minimax" ||
                        conn.agentType === "deepseek_api" ||
                        conn.agentType === "opencode_go") && (
                        <div className="ah-detail-row">
                          <label>承载执行工具</label>
                          <div style={{ minWidth: 180 }}>
                            <GlassSelect
                              value={
                                conn.hostConnectionId ||
                                (conn.agentType === "deepseek_api"
                                  ? "dsh"
                                  : conn.agentType === "opencode_go"
                                    ? "opencode"
                                    : "claude")
                              }
                              options={executors.map((ex) => ({
                                value: ex.id,
                                label: ex.displayName,
                              }))}
                              onValueChange={(val) =>
                                void savePatch(
                                  conn.id,
                                  { hostConnectionId: val },
                                  "已更新承载执行工具",
                                )
                              }
                            />
                          </div>
                          {conn.agentType === "glm_coding_plan" ? (
                            <>
                              <label>套餐站点</label>
                              <div style={{ minWidth: 220 }}>
                                <GlassSelect
                                  value={String(conn.config?.site || "bigmodel")}
                                  options={[
                                    {
                                      value: "bigmodel",
                                      label: "智谱 BigModel (open.bigmodel.cn)",
                                    },
                                    {
                                      value: "zai",
                                      label: "Z.AI (api.z.ai)",
                                    },
                                  ]}
                                  onValueChange={(val) =>
                                    void savePatch(
                                      conn.id,
                                      {
                                        config: {
                                          ...(conn.config || {}),
                                          site: val,
                                        },
                                      },
                                      "已切换 GLM 站点并刷新额度",
                                      conn.hasSecret,
                                    )
                                  }
                                />
                              </div>
                            </>
                          ) : conn.agentType === "minimax" ? (
                            <>
                              <label>套餐站点</label>
                              <div style={{ minWidth: 220 }}>
                                <GlassSelect
                                  value={String(conn.config?.site || "minimaxi")}
                                  options={[
                                    {
                                      value: "minimaxi",
                                      label: "国内站 (minimaxi.com)",
                                    },
                                    {
                                      value: "minimax_io",
                                      label: "国际站 (minimax.io)",
                                    },
                                  ]}
                                  onValueChange={(val) =>
                                    void savePatch(
                                      conn.id,
                                      {
                                        config: {
                                          ...(conn.config || {}),
                                          site: val,
                                        },
                                      },
                                      "已切换 MiniMax 站点并刷新额度",
                                      conn.hasSecret,
                                    )
                                  }
                                />
                              </div>
                            </>
                          ) : conn.agentType === "opencode_go" ? (
                            <span
                              className="muted"
                              style={{ fontSize: 12, flex: 1, minWidth: 180 }}
                            >
                              优先自动读取本机 opencode CLI 已登录的 OpenCode Go 额度（无需填写 Key）；仅在未安装或未登录 CLI 时选填下方 Key。
                            </span>
                          ) : (
                            <span
                              className="muted"
                              style={{ fontSize: 12, flex: 1, minWidth: 180 }}
                            >
                              支持选择 DSH Harness 或 Claude Code 作为承载 Agent。
                            </span>
                          )}
                          <button
                            type="button"
                            style={{ marginLeft: "auto", flexShrink: 0 }}
                            disabled={Boolean(refreshingOne[conn.id])}
                            onClick={() => void refreshUsageOne(conn.id)}
                          >
                            {refreshingOne[conn.id] ? "查询中…" : "刷新用量"}
                          </button>
                        </div>
                      )}
                      {conn.agentType === "minimax" && (
                        <div className="ah-detail-row">
                          <span className="muted">mmx CLI</span>
                          <code>{conn.resolvedPath || "未检测到（可选安装 mmx-cli）"}</code>
                          <span className="muted" style={{ fontSize: 12, flex: 1 }}>
                            优先通过本机 mmx quota 读取额度；未安装或未登录时使用下方 API Key 查询 Coding Plan 余量。
                          </span>
                        </div>
                      )}
                      {(conn.agentType === "deepseek_api" ||
                        conn.agentType === "glm_coding_plan" ||
                        conn.agentType === "minimax" ||
                        conn.agentType === "opencode_go") && (
                        <div className="ah-detail-row">
                          <label htmlFor={`ah-key-${conn.id}`}>
                            {conn.agentType === "opencode_go"
                              ? "可选只读用量 Key（未安装 CLI 时使用，AES-256-GCM 加密）"
                              : "只读用量 Key（本地 AES-256-GCM 加密）"}
                          </label>
                          <input
                            id={`ah-key-${conn.id}`}
                            type="password"
                            placeholder={
                              conn.hasSecret
                                ? "已保存（输入新值覆盖）"
                                : conn.agentType === "glm_coding_plan"
                                  ? "填入 GLM Coding Plan API Key"
                                  : conn.agentType === "minimax"
                                    ? "填入 MiniMax Coding Plan API Key"
                                    : conn.agentType === "opencode_go"
                                      ? "填入 OpenCode Go API Key（opencode.ai 控制台获取）"
                                      : "填入 DeepSeek API Key"
                            }
                            value={secretDrafts[conn.id] ?? ""}
                            onChange={(e) =>
                              setSecretDrafts((d) => ({
                                ...d,
                                [conn.id]: e.target.value,
                              }))
                            }
                          />
                          <button
                            type="button"
                            className="primary"
                            disabled={Boolean(saving[conn.id])}
                            onClick={() => {
                              const val = (secretDrafts[conn.id] || "").trim();
                              if (!val) {
                                setCardFeedback((f) => ({
                                  ...f,
                                  [conn.id]: {
                                    tone: "error",
                                    text: "请先输入 API Key",
                                  },
                                }));
                                return;
                              }
                              void savePatch(
                                conn.id,
                                { secret: val },
                                "密钥已加密保存并同步最新用量",
                                true,
                              ).then((ok) => {
                                if (ok) {
                                  setSecretDrafts((d) => ({
                                    ...d,
                                    [conn.id]: "",
                                  }));
                                }
                              });
                            }}
                          >
                            {saving[conn.id] ? "保存查询中…" : "保存密钥"}
                          </button>
                          {conn.hasSecret && (
                            <button
                              type="button"
                              disabled={Boolean(saving[conn.id])}
                              onClick={() =>
                                void savePatch(
                                  conn.id,
                                  { clearSecret: true },
                                  "已清除密钥",
                                  true,
                                )
                              }
                            >
                              清除
                            </button>
                          )}
                        </div>
                      )}
                    </>
                  )}

                  {cardFeedback[conn.id] && (
                    <div
                      role={
                        cardFeedback[conn.id].tone === "error"
                          ? "alert"
                          : "status"
                      }
                      className={`ah-inline-feedback tone-${cardFeedback[conn.id].tone}`}
                    >
                      {cardFeedback[conn.id].text}
                    </div>
                  )}

                  {connSnaps.length > 0 && (
                    <div className="ah-snapshot-grid">
                      {connSnaps.map((s) => (
                        <div key={s.id} className="ah-snapshot-item">
                          <div className="ah-snapshot-top">
                            <span>{s.windowLabel}</span>
                            <strong>
                              {typeof s.value === "number"
                                ? s.metricKind === "balance" ||
                                  s.metricKind === "daily_spend"
                                  ? `${s.unit}${s.value.toFixed(2)}`
                                  : s.metricKind === "credits"
                                    ? `${Math.floor(s.value)} ${s.unit}`
                                    : `${Math.round(s.value)}%`
                                : formatUsageStatusText(s.status, conn.id)}
                            </strong>
                          </div>
                          {s.resetAt && (
                            <span className="muted" style={{ fontSize: 11 }}>
                              重置：{formatResetCountdown(s.resetAt)}
                            </span>
                          )}
                        </div>
                      ))}
                    </div>
                  )}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </section>
  );
}
