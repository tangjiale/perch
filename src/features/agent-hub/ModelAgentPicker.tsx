import { useMemo, useState } from "react";
import * as Popover from "@radix-ui/react-popover";
import { ChevronDown, RefreshCw, Search, Zap, Check } from "lucide-react";
import {
  PICKER_AGENT_ORDER,
  filterModels,
  formatEffortLabel,
  formatEffortTooltip,
  resolvePickerSliderModel,
  type AgentHubConnection,
  type AgentHubModel,
} from "../../lib/agent-hub";
import { AGENT_DISPLAY_NAMES, ProviderIcon } from "./ProviderIcons";

interface Props {
  connections: AgentHubConnection[];
  models: AgentHubModel[];
  selectedConnectionId: string;
  selectedModelId: string;
  effort: string;
  fastMode: boolean;
  disabled?: boolean;
  refreshing?: boolean;
  variant?: "pill" | "inline";
  roleBadge?: string;
  side?: "top" | "bottom";
  onSelect: (next: {
    connectionId: string;
    modelId: string;
    effort?: string;
    fastMode?: boolean;
  }) => void;
  onEffortChange: (effort: string) => void;
  onFastChange: (fast: boolean) => void;
  onRefresh: () => void;
}

export default function ModelAgentPicker({
  connections,
  models,
  selectedConnectionId,
  selectedModelId,
  effort,
  fastMode,
  disabled = false,
  refreshing = false,
  variant = "pill",
  roleBadge,
  side = "top",
  onSelect,
  onEffortChange,
  onFastChange,
  onRefresh,
}: Props) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const currentConn = connections.find((c) => c.id === selectedConnectionId);
  const [activeAgent, setActiveAgent] = useState<string>(
    currentConn?.agentType || "codex",
  );

  const activeModel = useMemo(
    () =>
      models.find(
        (m) =>
          m.connectionId === selectedConnectionId && m.id === selectedModelId,
      ) || models.find((m) => m.connectionId === selectedConnectionId),
    [models, selectedConnectionId, selectedModelId],
  );

  const visibleModels = useMemo(
    () => filterModels(models, activeAgent, query),
    [models, activeAgent, query],
  );

  const effortLevels =
    activeModel !== undefined
      ? activeModel.effortLevels
      : currentConn?.capabilities?.effortLevels || [];

  const effectiveEffortIndex = Math.max(
    0,
    effortLevels.indexOf(effort) >= 0
      ? effortLevels.indexOf(effort)
      : Math.min(1, Math.max(0, effortLevels.length - 1)),
  );
  const currentEffortValue = effortLevels[effectiveEffortIndex] || effort;

  const sliderModel = useMemo(
    () =>
      resolvePickerSliderModel(
        models,
        activeAgent,
        selectedConnectionId,
        selectedModelId,
        query,
      ),
    [models, activeAgent, selectedConnectionId, selectedModelId, query],
  );
  const sliderConn = sliderModel
    ? connections.find((c) => c.id === sliderModel.connectionId)
    : connections.find((c) => c.agentType === activeAgent);
  const sliderEffortLevels =
    sliderModel !== undefined
      ? sliderModel.effortLevels
      : sliderConn?.capabilities?.effortLevels || [];
  const isSliderOnSelected = Boolean(
    sliderModel &&
      activeModel &&
      sliderModel.connectionId === activeModel.connectionId &&
      sliderModel.id === activeModel.id,
  );
  const sliderEffortIndex = Math.max(
    0,
    isSliderOnSelected && sliderEffortLevels.indexOf(effort) >= 0
      ? sliderEffortLevels.indexOf(effort)
      : sliderEffortLevels.indexOf("medium") >= 0
        ? sliderEffortLevels.indexOf("medium")
        : Math.min(1, Math.max(0, sliderEffortLevels.length - 1)),
  );
  const sliderEffortValue =
    sliderEffortLevels[sliderEffortIndex] || sliderEffortLevels[0] || effort;

  const triggerLabel =
    activeModel?.displayName ||
    selectedModelId ||
    currentConn?.displayName ||
    "选择模型";

  return (
    <Popover.Root
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
        if (next) {
          setActiveAgent(currentConn?.agentType || "codex");
          setQuery("");
        }
      }}
    >
      <Popover.Trigger asChild>
        <button
          type="button"
          className={`ah-picker-trigger${variant === "inline" ? " inline" : ""}`}
          disabled={disabled}
          aria-label="切换智能体与模型"
        >
          {roleBadge && (
            <span
              className={`ah-picker-role-badge${roleBadge === "执行" ? " is-exec" : ""}`}
            >
              {roleBadge}
            </span>
          )}
          <ProviderIcon
            agentType={currentConn?.agentType || "codex"}
            size={14}
          />
          <span className="ah-picker-trigger-name">{triggerLabel}</span>
          {effortLevels.length > 0 && currentEffortValue && (
            <span className="ah-picker-trigger-effort">
              {formatEffortLabel(currentEffortValue)}
            </span>
          )}
          {activeModel?.supportsFast && fastMode && (
            <Zap size={12} aria-label="Fast 加速已开启" />
          )}
          <ChevronDown size={13} />
        </button>
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Content
          className="ah-picker-popover"
          side={side}
          align="end"
          sideOffset={8}
        >
          <div className="ah-picker-search">
            <Search size={14} className="muted" />
            <input
              type="text"
              placeholder="搜索所有模型和智能体…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              autoFocus
            />
            <button
              type="button"
              className="ah-icon-btn"
              onClick={onRefresh}
              disabled={refreshing}
              title="刷新可用模型目录（不触发推理）"
              aria-label="刷新可用模型目录"
            >
              <RefreshCw
                size={13}
                className={refreshing ? "ah-spin" : undefined}
              />
            </button>
          </div>

          <div className="ah-picker-body">
            <div
              className="ah-picker-rail"
              role="tablist"
              aria-label="智能体分类"
            >
              {PICKER_AGENT_ORDER.map((agentType) => {
                const conn = connections.find((c) => c.agentType === agentType);
                const available =
                  agentType === "glm_coding_plan" || agentType === "minimax"
                    ? Boolean(conn?.hostConnectionId)
                    : Boolean(conn?.resolvedPath);
                const selected = !query.trim() && activeAgent === agentType;
                return (
                  <button
                    key={agentType}
                    type="button"
                    role="tab"
                    aria-selected={selected}
                    className={`ah-picker-rail-btn ${selected ? "active" : ""} ${available ? "" : "unavailable"}`}
                    title={`${AGENT_DISPLAY_NAMES[agentType] || agentType}${available ? "" : "（未检测到 CLI）"}`}
                    onClick={() => {
                      setQuery("");
                      setActiveAgent(agentType);
                    }}
                  >
                    <ProviderIcon agentType={agentType} size={17} />
                    <span
                      className={`ah-status-dot ${available ? "ok" : "off"}`}
                    />
                  </button>
                );
              })}
            </div>

            <div className="ah-picker-list" role="listbox">
              {visibleModels.length === 0 ? (
                <div className="ah-picker-empty">
                  <p>暂无已探测到的模型</p>
                  <span className="muted">
                    请点击右上角刷新，或在「设置 → AI 提供商账户」中检查 CLI 路径。
                  </span>
                </div>
              ) : (
                visibleModels.map((m) => {
                  const isCurrent =
                    m.connectionId === selectedConnectionId &&
                    m.id === selectedModelId;
                  return (
                    <button
                      key={`${m.connectionId}:${m.id}`}
                      type="button"
                      role="option"
                      aria-selected={isCurrent}
                      className={`ah-picker-item ${isCurrent ? "active" : ""}`}
                      onClick={() => {
                        const nextEffort =
                          m.effortLevels.length > 0
                            ? m.effortLevels.includes(effort)
                              ? effort
                              : m.effortLevels[Math.min(1, m.effortLevels.length - 1)]
                            : undefined;
                        onSelect({
                          connectionId: m.connectionId,
                          modelId: m.id,
                          effort: nextEffort,
                          fastMode: m.supportsFast ? fastMode : false,
                        });
                        setOpen(false);
                      }}
                    >
                      <span className="ah-picker-item-main">
                        {query.trim() && (
                          <ProviderIcon agentType={m.agentType} size={14} />
                        )}
                        <span className="ah-picker-item-title">
                          {m.displayName}
                        </span>
                      </span>
                      <span className="ah-picker-item-meta">
                        {query.trim() && (
                          <span className="ah-tag">{m.providerLabel}</span>
                        )}
                        {m.isDefault && <span className="ah-tag">默认</span>}
                        {isCurrent && <Check size={13} />}
                      </span>
                    </button>
                  );
                })
              )}
            </div>
          </div>

          <div className="ah-picker-footer">
            {sliderEffortLevels.length > 0 ? (
              <div className="ah-effort-control">
                <span
                  className="ah-effort-label"
                  title={formatEffortTooltip(sliderEffortValue)}
                >
                  {formatEffortLabel(sliderEffortValue)}
                </span>
                <div className="ah-effort-slider">
                  <div className="ah-effort-track">
                    <div
                      className="ah-effort-fill"
                      style={{
                        width:
                          sliderEffortLevels.length <= 1
                            ? "100%"
                            : `calc(12px + (100% - 24px) * ${sliderEffortIndex / (sliderEffortLevels.length - 1)} + 12px)`,
                      }}
                    />
                    {sliderEffortLevels.map((lv, idx) => {
                      const ratio =
                        sliderEffortLevels.length <= 1
                          ? 0
                          : idx / (sliderEffortLevels.length - 1);
                      return (
                        <span
                          key={lv}
                          className={`ah-effort-dot${idx <= sliderEffortIndex ? " filled" : ""}`}
                          style={{
                            left: `calc(12px + (100% - 24px) * ${ratio})`,
                          }}
                        />
                      );
                    })}
                    <span
                      className="ah-effort-thumb"
                      style={{
                        left:
                          sliderEffortLevels.length <= 1
                            ? "12px"
                            : `calc(12px + (100% - 24px) * ${sliderEffortIndex / (sliderEffortLevels.length - 1)})`,
                      }}
                    />
                  </div>
                  <input
                    type="range"
                    className="ah-effort-native-input"
                    aria-label="思考强度档位"
                    aria-valuetext={formatEffortTooltip(sliderEffortValue)}
                    min={0}
                    max={Math.max(0, sliderEffortLevels.length - 1)}
                    step={1}
                    value={sliderEffortIndex}
                    onChange={(e) => {
                      const idx = Number(e.target.value);
                      const next = sliderEffortLevels[idx];
                      if (!next) return;
                      if (sliderModel && !isSliderOnSelected) {
                        onSelect({
                          connectionId: sliderModel.connectionId,
                          modelId: sliderModel.id,
                          effort: next,
                          fastMode: sliderModel.supportsFast ? fastMode : false,
                        });
                      } else {
                        onEffortChange(next);
                      }
                    }}
                  />
                </div>
              </div>
            ) : (
              <span className="muted" style={{ fontSize: 12 }}>
                当前模型不支持推理档位调节
              </span>
            )}
            {sliderModel?.supportsFast && (
              <button
                type="button"
                className={`ah-fast-toggle ${isSliderOnSelected && fastMode ? "active" : ""}`}
                title="切换 Fast 加速模式（Codex service_tier=fast）"
                onClick={() => {
                  if (sliderModel && !isSliderOnSelected) {
                    onSelect({
                      connectionId: sliderModel.connectionId,
                      modelId: sliderModel.id,
                      effort: sliderEffortValue,
                      fastMode: true,
                    });
                  } else {
                    onFastChange(!fastMode);
                  }
                }}
              >
                <Zap size={12} /> Fast
              </button>
            )}
          </div>
        </Popover.Content>
      </Popover.Portal>
    </Popover.Root>
  );
}
