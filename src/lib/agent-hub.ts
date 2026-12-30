export interface AgentHubCapabilities {
  structuredEvents: boolean;
  sessionResume: boolean;
  modelList: boolean;
  modelSwitch: boolean;
  effort: boolean;
  effortLevels: string[];
  fastMode: boolean;
  permissionCallback: boolean;
  readonly: boolean;
  cancelAndDrain: boolean;
  account: boolean;
  quota: boolean;
  tokenUsage: boolean;
  toolEvents: boolean;
}

export interface AgentHubProject {
  id: string;
  name: string;
  canonicalRoot: string;
  workspaceRoots: string[];
  gitRoot?: string | null;
  linkedProjectId?: string | null;
  defaultRoles: Record<string, unknown>;
  pinned?: boolean;
  pinnedAt?: number | null;
  archived?: boolean;
  createdAt: number;
  updatedAt: number;
}

export function sortPinnedItems<
  T extends { pinned?: boolean; pinnedAt?: number | null; updatedAt: number },
>(items: T[]): T[] {
  return [...items].sort((a, b) => {
    const aPinned = Boolean(a.pinned);
    const bPinned = Boolean(b.pinned);
    if (aPinned !== bPinned) return aPinned ? -1 : 1;
    if (aPinned && bPinned) {
      const diff = (b.pinnedAt ?? 0) - (a.pinnedAt ?? 0);
      if (diff !== 0) return diff;
    }
    return b.updatedAt - a.updatedAt;
  });
}

export function normalizeProjectFolders(paths: string[]): string[] {
  const out: string[] = [];
  const seen = new Set<string>();
  for (const raw of paths) {
    const trimmed = raw.trim();
    if (!trimmed || seen.has(trimmed)) continue;
    seen.add(trimmed);
    out.push(trimmed);
  }
  return out;
}

export function extractFolderName(path: string): string {
  const cleaned = path.trim().replace(/[\\/]+$/, "");
  if (!cleaned) return "";
  const parts = cleaned.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] || cleaned;
}

export interface AgentHubConstraint {
  id: string;
  text: string;
  sourceMsgId?: string | null;
  createdAt: number;
}

export interface AgentHubConversation {
  id: string;
  projectId: string;
  workspacePath: string;
  title: string;
  status: string;
  mode: string;
  permissionMode: string;
  objective: string;
  pinnedConstraints: AgentHubConstraint[];
  acceptedPlanMd?: string | null;
  acceptedPlanVersion: number;
  activeConnectionId?: string | null;
  activeModelId?: string | null;
  activeEffort?: string | null;
  activeFastMode: boolean;
  execConnectionId?: string | null;
  execModelId?: string | null;
  execEffort?: string | null;
  execFastMode?: boolean;
  autoHandoff?: boolean;
  nextSeq: number;
  revision: number;
  pinned?: boolean;
  pinnedAt?: number | null;
  archived: boolean;
  createdAt: number;
  updatedAt: number;
}

export interface AgentHubConversationListItem extends AgentHubConversation {
  pendingPermission: {
    requestId: string;
    runId: string;
    title: string;
    detail: Record<string, unknown>;
  } | null;
  promptSource: {
    id: string;
    content: string;
    toolPayloads: Record<string, unknown>[];
  } | null;
}

export type SidebarConversation = Omit<AgentHubConversationListItem, "promptSource"> & {
  prompt: AgentHubInteractivePrompt | null;
};

export interface AgentHubMessage {
  id: string;
  conversationId: string;
  seq: number;
  role: string;
  connectionId?: string | null;
  agentType?: string | null;
  runId?: string | null;
  content: string;
  messageKind: string;
  metadata: Record<string, unknown>;
  createdAt: number;
}

export interface AgentHubConnection {
  id: string;
  kind: "executor" | "usage_only" | string;
  agentType: string;
  displayName: string;
  binaryPath?: string | null;
  resolvedPath?: string | null;
  detectedVersion?: string | null;
  accountLabel?: string | null;
  hostConnectionId?: string | null;
  capabilities: AgentHubCapabilities;
  config: Record<string, unknown>;
  enabled: boolean;
  visibleInBar: boolean;
  hasSecret: boolean;
  sortOrder: number;
  updatedAt: number;
}

export interface AgentHubModel {
  id: string;
  displayName: string;
  description?: string | null;
  connectionId: string;
  agentType: string;
  providerLabel: string;
  effortLevels: string[];
  supportsFast: boolean;
  isDefault: boolean;
  source: string;
}

export interface AgentHubNativeBinding {
  id: string;
  conversationId: string;
  connectionId: string;
  workspacePath: string;
  generation: number;
  nativeSessionId: string;
  status: string;
  acceptedSeq: number;
  acknowledgedSeq: number;
  modelId?: string | null;
  lastSeenAt: number;
}

export interface AgentHubRun {
  id: string;
  conversationId: string;
  bindingId?: string | null;
  connectionId: string;
  agentType: string;
  nativeTurnId?: string | null;
  dispatchKey: string;
  stage: string;
  status: string;
  requestedModel?: string | null;
  actualModel?: string | null;
  effort?: string | null;
  fastMode: boolean;
  handoff?: Record<string, unknown> | null;
  gitHead?: string | null;
  diffStat?: string | null;
  usage?: Record<string, unknown> | null;
  errorCode?: string | null;
  errorMessage?: string | null;
  startedAt: number;
  endedAt?: number | null;
}

export interface AgentHubEvent {
  id: string;
  conversationId: string;
  runId?: string | null;
  seq: number;
  nativeDedupKey?: string | null;
  eventType: string;
  payload: Record<string, unknown>;
  createdAt: number;
}

export interface AgentHubUsageSnapshot {
  id: string;
  connectionId: string;
  accountKey: string;
  metricKind:
    | "quota_used_percent"
    | "quota_remaining_percent"
    | "credits"
    | "mcp_quota_percent"
    | "balance"
    | "daily_spend"
    | "estimated_cost"
    | "tokens"
    | "context_usage"
    | string;
  windowKey: string;
  windowLabel: string;
  value?: number | null;
  unit: string;
  direction: "used" | "remaining" | string;
  resetAt?: string | null;
  sourceKind: string;
  confidence: string;
  status: "fresh" | "stale" | "unavailable" | "auth_required" | "error" | string;
  observedAt: number;
}

export interface AgentHubGitFileChange {
  path: string;
  oldPath?: string | null;
  status: "modified" | "added" | "deleted" | "renamed" | "copied" | "untracked" | "unmerged" | string;
  staged: boolean;
  unstaged: boolean;
  additions: number;
  deletions: number;
  binary: boolean;
}

export interface AgentHubGitFileDiff {
  path: string;
  status: string;
  additions: number;
  deletions: number;
  binary: boolean;
  truncated: boolean;
  diff: string;
}

export interface AgentHubGitSnapshot {
  isGit: boolean;
  branch?: string | null;
  head?: string | null;
  statusShort: string;
  diffStat: string;
  files?: AgentHubGitFileChange[];
  totalAdditions?: number;
  totalDeletions?: number;
}

export interface AgentHubConversationDetail {
  conversation: AgentHubConversation;
  project: AgentHubProject;
  messages: AgentHubMessage[];
  bindings: AgentHubNativeBinding[];
  runs: AgentHubRun[];
  events: AgentHubEvent[];
  git: AgentHubGitSnapshot;
  activeRunId?: string | null;
  liveText?: string;
  liveSeq?: number;
  liveThinking?: string;
  liveThinkingSeq?: number;
  liveActivity?: string | null;
  liveCompacting?: AgentHubCompactingState | null;
}

export interface AgentHubCompactionRule {
  agentType: string;
  ruleLabel: string;
  thresholdPercent: number;
  thresholdTokens: number;
  nativeSlashCompact: boolean;
  strategyNote: string;
}

export interface AgentHubCompactingState {
  agentType?: string;
  ruleLabel?: string;
  trigger?: string;
  source?: string;
  preTokens?: number;
  startedAt?: number;
}

export interface AgentHubCompactInput {
  conversationId: string;
  connectionId: string;
  modelId?: string;
  focus?: string;
  trigger?: string;
}

export interface AgentHubAttachment {
  id: string;
  name: string;
  path: string;
  mimeType: string;
  size: number;
  isImage: boolean;
  previewUrl?: string;
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export interface AgentHubSendInput {
  conversationId: string;
  clientRequestId: string;
  content: string;
  mode?: string;
  permissionMode?: string;
  connectionId: string;
  modelId?: string;
  effort?: string;
  fastMode?: boolean;
  stage?: string;
  attachments?: AgentHubAttachment[];
}

export interface AgentHubConnectionSaveInput {
  id: string;
  binaryPath?: string | null;
  hostConnectionId?: string | null;
  enabled?: boolean;
  visibleInBar?: boolean;
  accountLabel?: string | null;
  config?: Record<string, unknown>;
  secret?: string;
  clearSecret?: boolean;
}

export interface AgentHubProbeResult {
  connection: AgentHubConnection;
  models: AgentHubModel[];
  ok: boolean;
  message: string;
}

export interface AgentHubStreamEvent {
  conversationId: string;
  runId?: string | null;
  seq: number;
  eventType: string;
  payload: Record<string, unknown>;
  timestamp: number;
}

export interface AgentHubUsagePreferences {
  showInGlobalStatusbar: boolean;
  autoRefreshMinutes: number;
  defaultConnectionId?: string | null;
  defaultModelId?: string | null;
  defaultEffort?: string | null;
  defaultFastMode?: boolean;
  defaultExecConnectionId?: string | null;
  defaultExecModelId?: string | null;
  defaultExecEffort?: string | null;
  defaultExecFastMode?: boolean;
  defaultAutoHandoff?: boolean;
  defaultPermissionMode?: string;
}

export const DEFAULT_USAGE_PREFERENCES: AgentHubUsagePreferences = {
  showInGlobalStatusbar: false,
  autoRefreshMinutes: 15,
  defaultConnectionId: null,
  defaultModelId: null,
  defaultEffort: null,
  defaultFastMode: false,
  defaultExecConnectionId: null,
  defaultExecModelId: null,
  defaultExecEffort: null,
  defaultExecFastMode: false,
  defaultAutoHandoff: false,
  defaultPermissionMode: "default",
};

export const USAGE_AUTO_REFRESH_OPTIONS = [
  { value: "15", label: "每 15 分钟（推荐）" },
  { value: "5", label: "每 5 分钟" },
  { value: "30", label: "每 30 分钟" },
  { value: "60", label: "每 60 分钟" },
  { value: "0", label: "仅手动刷新" },
] as const;

export interface ResolvedModelSelection {
  connectionId: string;
  modelId: string;
  effort: string;
  fastMode: boolean;
}

export function resolveDefaultModelSelection(
  models: AgentHubModel[],
  prefs?: AgentHubUsagePreferences | null,
): ResolvedModelSelection {
  const prefConn = prefs?.defaultConnectionId?.trim() || "";
  const prefModel = prefs?.defaultModelId?.trim() || "";

  if (prefConn && prefModel) {
    const matched = models.find(
      (m) => m.connectionId === prefConn && m.id === prefModel,
    );
    if (matched) {
      const prefEffort = prefs?.defaultEffort?.trim() || "";
      const effort =
        prefEffort && matched.effortLevels.includes(prefEffort)
          ? prefEffort
          : matched.effortLevels.includes("medium")
            ? "medium"
            : matched.effortLevels[0] || "";
      return {
        connectionId: matched.connectionId,
        modelId: matched.id,
        effort,
        fastMode: Boolean(matched.supportsFast && prefs?.defaultFastMode),
      };
    }
    if (models.length === 0) {
      return {
        connectionId: prefConn,
        modelId: prefModel,
        effort: prefs?.defaultEffort?.trim() || "medium",
        fastMode: Boolean(prefs?.defaultFastMode),
      };
    }
  }

  if (models.length > 0) {
    const orderRank = (agentType: string) => {
      const idx = (PICKER_AGENT_ORDER as readonly string[]).indexOf(agentType);
      return idx >= 0 ? idx : 99;
    };
    const ordered = [...models].sort(
      (a, b) => orderRank(a.agentType) - orderRank(b.agentType),
    );
    const fallback = ordered.find((m) => m.isDefault) || ordered[0];
    const effort = fallback.effortLevels.includes("medium")
      ? "medium"
      : fallback.effortLevels[Math.min(1, Math.max(0, fallback.effortLevels.length - 1))] ||
        "";
    return {
      connectionId: fallback.connectionId,
      modelId: fallback.id,
      effort,
      fastMode: false,
    };
  }

  return {
    connectionId: "codex",
    modelId: "",
    effort: "medium",
    fastMode: false,
  };
}

export function resolveDefaultExecModelSelection(
  models: AgentHubModel[],
  prefs?: AgentHubUsagePreferences | null,
): ResolvedModelSelection {
  const execConn = prefs?.defaultExecConnectionId?.trim() || "";
  const execModel = prefs?.defaultExecModelId?.trim() || "";

  if (execConn && execModel) {
    const matched = models.find(
      (m) => m.connectionId === execConn && m.id === execModel,
    );
    if (matched) {
      const prefEffort = prefs?.defaultExecEffort?.trim() || "";
      const effort =
        prefEffort && matched.effortLevels.includes(prefEffort)
          ? prefEffort
          : matched.effortLevels.includes("medium")
            ? "medium"
            : matched.effortLevels[0] || "";
      return {
        connectionId: matched.connectionId,
        modelId: matched.id,
        effort,
        fastMode: Boolean(matched.supportsFast && prefs?.defaultExecFastMode),
      };
    }
    if (models.length === 0) {
      return {
        connectionId: execConn,
        modelId: execModel,
        effort: prefs?.defaultExecEffort?.trim() || "medium",
        fastMode: Boolean(prefs?.defaultExecFastMode),
      };
    }
  }

  return resolveDefaultModelSelection(models, prefs);
}

export const PICKER_AGENT_ORDER = [
  "codex",
  "claude",
  "antigravity",
  "grok",
  "opencode",
  "dsh",
  "kimi",
  "pi",
  "glm_coding_plan",
  "minimax",
] as const;

export const EFFORT_LABELS: Record<string, string> = {
  none: "关闭",
  minimal: "极低",
  low: "低",
  medium: "中",
  high: "高",
  xhigh: "极高",
  max: "最大",
  ultra: "超高",
  persistent: "持续",
};

export const EFFORT_NATIVE_HINTS: Record<string, string> = {
  none: "None",
  minimal: "Minimal",
  low: "Low",
  medium: "Medium",
  high: "High",
  xhigh: "Extra High",
  max: "Max",
  ultra: "Ultra",
  persistent: "Persistent",
};

export function formatEffortLabel(level: string): string {
  return EFFORT_LABELS[level] || level;
}

export function formatEffortTooltip(level: string): string {
  const label = formatEffortLabel(level);
  const hint = EFFORT_NATIVE_HINTS[level];
  return hint ? `${label} (${hint})` : label;
}

export function filterModels(
  models: AgentHubModel[],
  selectedAgent: string | null,
  query: string,
): AgentHubModel[] {
  const q = query.trim().toLowerCase();
  if (q) {
    return models.filter(
      (m) =>
        m.displayName.toLowerCase().includes(q) ||
        m.id.toLowerCase().includes(q) ||
        m.providerLabel.toLowerCase().includes(q) ||
        m.agentType.toLowerCase().includes(q),
    );
  }
  if (!selectedAgent) return models;
  return models.filter((m) => m.agentType === selectedAgent);
}

export function resolvePickerSliderModel(
  models: AgentHubModel[],
  activeAgent: string,
  selectedConnectionId: string,
  selectedModelId: string,
  query: string,
): AgentHubModel | undefined {
  const activeModel =
    models.find(
      (m) =>
        m.connectionId === selectedConnectionId && m.id === selectedModelId,
    ) || models.find((m) => m.connectionId === selectedConnectionId);
  if (query.trim()) {
    const matched = filterModels(models, activeAgent, query);
    return activeModel && matched.some((m) => m.connectionId === activeModel.connectionId && m.id === activeModel.id)
      ? activeModel
      : matched[0] || activeModel;
  }
  if (activeModel && activeModel.agentType === activeAgent) {
    return activeModel;
  }
  const agentModels = models.filter((m) => m.agentType === activeAgent);
  return agentModels.find((m) => m.isDefault) || agentModels[0];
}

export function formatResetCountdown(
  resetAt?: string | null,
  nowMs = Date.now(),
): string {
  if (!resetAt) return "";
  const target = Date.parse(resetAt);
  if (!Number.isFinite(target)) return "";
  const diffMin = Math.max(0, Math.round((target - nowMs) / 60_000));
  if (diffMin <= 0) return "即将重置";
  if (diffMin < 60) return `${diffMin}分钟`;
  const hours = Math.floor(diffMin / 60);
  const mins = diffMin % 60;
  if (hours < 24) return mins > 0 ? `${hours}小时 ${mins}分钟` : `${hours}小时`;
  const days = Math.floor(hours / 24);
  const remHours = hours % 24;
  return remHours > 0 ? `${days}天 ${remHours}小时` : `${days}天`;
}

export function sortUsageSnapshots(
  snapshots: AgentHubUsageSnapshot[],
): AgentHubUsageSnapshot[] {
  const rank = (s: AgentHubUsageSnapshot): number => {
    const k = s.windowKey.toLowerCase();
    if (k === "gemini-5h") return 1;
    if (k === "gemini-weekly") return 2;
    if (k === "primary") return 3;
    if (k === "secondary" || k === "weekly") return 4;
    if (k === "monthly") return 5;
    if (k === "mcp") return 6;
    if (k === "3p-5h") return 7;
    if (k === "3p-weekly") return 8;
    if (s.metricKind === "balance") return 9;
    if (s.metricKind === "credits") return 10;
    if (s.metricKind === "daily_spend") return 11;
    return 20;
  };
  return [...snapshots].sort((a, b) => rank(a) - rank(b));
}

export function formatUsageStatusText(
  status: string,
  _connectionId?: string,
): string {
  if (status === "auth_required") return "需配置 Key";
  if (status === "error") return "查询失败";
  return "不可用";
}

export function hasFreshUsageValue(
  snapshots: AgentHubUsageSnapshot[],
): boolean {
  return snapshots.some(
    (s) =>
      typeof s.value === "number" &&
      Number.isFinite(s.value) &&
      s.status !== "unavailable" &&
      s.status !== "auth_required" &&
      s.status !== "error",
  );
}

export function isConnectionReadyForUsageBar(
  conn: AgentHubConnection,
  snapshots: AgentHubUsageSnapshot[],
): boolean {
  if (!conn.enabled) return false;
  if (conn.kind === "executor") {
    return Boolean(conn.resolvedPath) && hasFreshUsageValue(snapshots);
  }
  return hasFreshUsageValue(snapshots);
}

export function formatRelativeObservedAt(
  observedAt?: number | null,
  nowMs = Date.now(),
): string {
  if (typeof observedAt !== "number" || !Number.isFinite(observedAt) || observedAt <= 0) {
    return "";
  }
  const diff = Math.max(0, nowMs - observedAt);
  if (diff < 60_000) return "刚刚";
  if (diff < 3_600_000) return `${Math.floor(diff / 60_000)}分钟前`;
  if (diff < 86_400_000) return `${Math.floor(diff / 3_600_000)}小时前`;
  return `${Math.floor(diff / 86_400_000)}天前`;
}

export function formatDisplayPercent(
  usedPct: number,
  mode: "used" | "remaining",
): number {
  const clamped = Math.min(100, Math.max(0, usedPct));
  return mode === "remaining" ? Math.round(100 - clamped) : Math.round(clamped);
}

export function formatUsagePrimary(
  snapshots: AgentHubUsageSnapshot[],
): {
  text: string;
  secondary?: string;
  percent?: number;
  resetAt?: string | null;
  status: string;
  label?: string;
  shortWindowTag?: string;
} {
  if (!snapshots.length) return { text: "--", status: "unavailable" };
  const percents = snapshots.filter(
    (s) =>
      (s.metricKind === "quota_used_percent" ||
        s.metricKind === "mcp_quota_percent") &&
      typeof s.value === "number" &&
      s.status === "fresh",
  );
  if (percents.length) {
    // 优先展示最紧张的窗口
    const tightest = [...percents].sort(
      (a, b) => (b.value ?? 0) - (a.value ?? 0),
    )[0];
    const pct = Math.round(tightest.value ?? 0);
    const credits = snapshots.find(
      (s) => s.metricKind === "credits" && typeof s.value === "number",
    );
    const secondary =
      tightest.metricKind === "mcp_quota_percent"
        ? "MCP"
        : credits
          ? `${Math.floor(credits.value ?? 0)} 积分`
          : undefined;
    const shortWindowTag = tightest.windowLabel.includes("Gemini")
      ? "Gemini"
      : tightest.windowLabel.includes("Claude/GPT")
        ? "Claude/GPT"
        : undefined;
    return {
      text: `${pct}%`,
      secondary,
      percent: pct,
      resetAt: tightest.resetAt,
      status: "fresh",
      label: tightest.windowLabel,
      shortWindowTag,
    };
  }
  const balance = snapshots.find(
    (s) => s.metricKind === "balance" && typeof s.value === "number",
  );
  if (balance) {
    return {
      text: `${balance.unit}${(balance.value ?? 0).toFixed(2)}`,
      status: balance.status,
      label: balance.windowLabel,
    };
  }
  const daily = snapshots.find(
    (s) => s.metricKind === "daily_spend" && typeof s.value === "number",
  );
  if (daily) {
    const val = daily.value ?? 0;
    return {
      text: `${daily.unit}${val === 0 ? "0" : val.toFixed(2)}`,
      secondary: "今日",
      status: daily.status,
      label: daily.windowLabel,
    };
  }
  const first = snapshots[0];
  return {
    text: "--",
    status: first?.status || "unavailable",
    label: first?.windowLabel,
  };
}

export interface AgentHubContextUsage {
  usedTokens: number;
  maxTokens: number;
  percent: number;
  usedText: string;
  maxText: string;
  sourceNote: string;
  isEstimatedFromRun: boolean;
  compactionRule: AgentHubCompactionRule;
}

export function resolveAgentCompactionRule(
  agentType?: string | null,
  modelId?: string | null,
  maxTokens = 200_000,
): AgentHubCompactionRule {
  const a = (agentType || "").trim().toLowerCase();
  const m = (modelId || "").trim().toLowerCase();
  const isClaude1m =
    m.includes("claude-opus-4-6") ||
    m.includes("claude-sonnet-4-6") ||
    /claude-[a-z]+-5-5/.test(m);

  let ruleLabel = "通用预算压缩";
  let thresholdPercent = 80;
  let nativeSlashCompact = false;
  let strategyNote = "接近窗口上限时生成摘要检查点";

  if (a === "codex" || m.startsWith("gpt-6") || m.startsWith("gpt-5")) {
    ruleLabel = "Codex 自动压缩";
    thresholdPercent = 90;
    strategyNote = "接近 90% 窗口时自动压缩历史";
  } else if (a === "claude" || m.startsWith("claude")) {
    ruleLabel = "Claude Code 原生压缩";
    thresholdPercent = isClaude1m ? 80 : 83;
    nativeSlashCompact = true;
    strategyNote = "原生 --autocompact auto，手动支持 /compact";
  } else if (a === "antigravity" || m.startsWith("gemini-")) {
    ruleLabel = "Antigravity 自动压缩";
    thresholdPercent = 50;
    strategyNote = "约 50%（~500k）触发原生压缩";
  } else if (a === "grok" || m.startsWith("grok")) {
    ruleLabel = "Grok 自动压缩";
    thresholdPercent = 80;
    strategyNote = "约 80% 窗口自动触发摘要压缩";
  } else if (a === "opencode") {
    ruleLabel = "OpenCode 自动压缩";
    thresholdPercent = 80;
    strategyNote = "约 80% 窗口自动触发摘要压缩";
  } else if (a === "dsh" || a === "deepseek_api" || m.startsWith("deepseek")) {
    ruleLabel = "DeepSeek 紧凑压缩";
    thresholdPercent = 80;
    strategyNote = "128k 紧凑预算，优先保留目标与最近结果";
  } else if (a === "glm_coding_plan" || m.startsWith("glm")) {
    ruleLabel = "GLM Coding Plan 压缩";
    thresholdPercent = 80;
    nativeSlashCompact = true;
    strategyNote = "沿用宿主压缩规则，手动可走 /compact";
  } else if (a === "kimi" || m.startsWith("kimi")) {
    ruleLabel = "Kimi Code 自动压缩";
    thresholdPercent = 80;
    strategyNote = "长窗口约 80% 自动触发摘要压缩";
  } else if (a === "minimax" || m.startsWith("minimax")) {
    ruleLabel = "MiniMax 紧凑压缩";
    thresholdPercent = 80;
    nativeSlashCompact = true;
    strategyNote = "沿用宿主压缩规则，手动可走 /compact";
  } else if (a === "pi") {
    ruleLabel = "Pi 原生压缩";
    thresholdPercent = 80;
    nativeSlashCompact = true;
    strategyNote = "原生 RPC compact 指令，手动支持 /compact";
  }

  return {
    agentType: a || "generic",
    ruleLabel,
    thresholdPercent,
    thresholdTokens: Math.round((maxTokens * thresholdPercent) / 100),
    nativeSlashCompact,
    strategyNote,
  };
}

export function formatCompactTokens(tokens: number): string {
  if (!Number.isFinite(tokens) || tokens <= 0) return "0";
  if (tokens < 1000) return String(Math.round(tokens));
  if (tokens < 1_000_000) {
    const k = tokens / 1000;
    if (k >= 999.95) return "1M";
    return `${k.toFixed(1).replace(/\.0$/, "")}k`;
  }
  return `${(tokens / 1_000_000).toFixed(1).replace(/\.0$/, "")}M`;
}

function readPositiveNumber(
  obj: Record<string, unknown>,
  keys: string[],
): number | null {
  for (const key of keys) {
    const raw = obj[key];
    if (typeof raw === "number" && Number.isFinite(raw) && raw > 0) {
      return raw;
    }
    if (typeof raw === "string") {
      const parsed = Number(raw);
      if (Number.isFinite(parsed) && parsed > 0) return parsed;
    }
  }
  return null;
}

function readNonNegativeNumber(
  obj: Record<string, unknown>,
  keys: string[],
): number | null {
  for (const key of keys) {
    const raw = obj[key];
    if (typeof raw === "number" && Number.isFinite(raw) && raw >= 0) {
      return raw;
    }
    if (typeof raw === "string" && raw.trim() !== "") {
      const parsed = Number(raw);
      if (Number.isFinite(parsed) && parsed >= 0) return parsed;
    }
  }
  return null;
}

export interface AgentHubParsedTokenUsage {
  totalInputTokens: number;
  cachedInputTokens: number | null;
  cacheWriteTokens: number | null;
  outputTokens: number | null;
  thoughtTokens: number | null;
  totalTokens: number;
  costUsd: number | null;
}

export function parseRunTokenUsage(
  usage?: Record<string, unknown> | null,
  agentType?: string | null,
): AgentHubParsedTokenUsage | null {
  if (!usage || typeof usage !== "object") return null;

  const rawInput = readNonNegativeNumber(usage, [
    "inputTokens",
    "input_tokens",
    "promptTokens",
    "prompt_tokens",
    "promptTokenCount",
    "prompt_token_count",
  ]);
  const cacheRead = readNonNegativeNumber(usage, [
    "cache_read_input_tokens",
    "cacheReadInputTokens",
    "cachedInputTokens",
    "cached_input_tokens",
    "cachedReadTokens",
    "cached_read_tokens",
    "cachedContentTokenCount",
    "cached_content_token_count",
    "prompt_cache_hit_tokens",
  ]);
  const cacheWrite = readNonNegativeNumber(usage, [
    "cache_creation_input_tokens",
    "cacheCreationInputTokens",
    "cachedWriteTokens",
    "cached_write_tokens",
    "cacheCreationTokens",
  ]);
  const outputTokens = readNonNegativeNumber(usage, [
    "outputTokens",
    "output_tokens",
    "completionTokens",
    "completion_tokens",
    "candidatesTokenCount",
    "candidates_token_count",
  ]);
  const thoughtTokens = readNonNegativeNumber(usage, [
    "thoughtTokens",
    "thought_tokens",
    "thoughtsTokenCount",
    "reasoningTokens",
    "reasoning_tokens",
  ]);
  const explicitTotal = readPositiveNumber(usage, [
    "totalTokens",
    "total_tokens",
    "totalTokenCount",
    "total_token_count",
    "used",
  ]);
  const costUsd = readPositiveNumber(usage, ["totalCostUsd", "total_cost_usd"]);

  const hasAnthropicCacheKeys =
    "cache_read_input_tokens" in usage ||
    "cacheReadInputTokens" in usage ||
    "cache_creation_input_tokens" in usage ||
    "cacheCreationInputTokens" in usage ||
    (agentType || "").toLowerCase() === "claude";

  let totalInputTokens = 0;
  if (rawInput !== null) {
    if (
      hasAnthropicCacheKeys ||
      (cacheRead !== null && rawInput < cacheRead)
    ) {
      totalInputTokens =
        rawInput + (cacheRead ?? 0) + (cacheWrite ?? 0);
    } else {
      // Codex / OpenAI / Gemini / DeepSeek / ACP: input_tokens 已包含 cached_input_tokens
      totalInputTokens = rawInput;
    }
  } else if (cacheRead !== null || cacheWrite !== null) {
    totalInputTokens = (cacheRead ?? 0) + (cacheWrite ?? 0);
  } else if (explicitTotal !== null) {
    const usedOnly = readPositiveNumber(usage, ["used"]);
    if (usedOnly !== null) {
      totalInputTokens = usedOnly;
    } else {
      const derived =
        explicitTotal - (outputTokens ?? 0) - (thoughtTokens ?? 0);
      totalInputTokens = derived > 0 ? derived : explicitTotal;
    }
  }

  const totalTokens = explicitTotal
    ? Math.round(explicitTotal)
    : Math.round(
        totalInputTokens + (outputTokens ?? 0) + (thoughtTokens ?? 0),
      );

  if (totalInputTokens <= 0 && totalTokens <= 0) return null;

  return {
    totalInputTokens: Math.round(totalInputTokens),
    cachedInputTokens: cacheRead !== null ? Math.round(cacheRead) : null,
    cacheWriteTokens: cacheWrite !== null ? Math.round(cacheWrite) : null,
    outputTokens: outputTokens !== null ? Math.round(outputTokens) : null,
    thoughtTokens: thoughtTokens !== null ? Math.round(thoughtTokens) : null,
    totalTokens,
    costUsd,
  };
}

export function resolveModelContextWindow(
  modelId?: string | null,
  agentType?: string | null,
  runUsage?: Record<string, unknown> | null,
): number {
  if (runUsage && typeof runUsage === "object") {
    const explicit = readPositiveNumber(runUsage, [
      "contextWindow",
      "context_window",
      "maxContextTokens",
      "totalContextTokens",
    ]);
    if (explicit) return explicit;
  }
  const m = (modelId || "").trim().toLowerCase();
  const a = (agentType || "").trim().toLowerCase();

  if (m.startsWith("gpt-6") || m.startsWith("gpt-5") || a === "codex") {
    return 1_000_000;
  }
  if (m.startsWith("gemini-") || a === "antigravity") {
    return 1_000_000;
  }
  if (
    m.includes("claude-opus-4-6") ||
    m.includes("claude-sonnet-4-6") ||
    /claude-[a-z]+-5-5/.test(m)
  ) {
    return 1_000_000;
  }
  if (m.startsWith("claude") || a === "claude") {
    return 200_000;
  }
  if (m.startsWith("grok") || a === "grok") {
    return 256_000;
  }
  if (a === "kimi" || m.startsWith("kimi")) {
    if (m.includes("k3")) return 1_000_000;
    return 256_000;
  }
  if (a === "minimax" || m.startsWith("minimax")) {
    return 204_800;
  }
  if (a === "pi") {
    return 200_000;
  }
  if (
    m.startsWith("deepseek") ||
    a === "dsh" ||
    a === "deepseek_api" ||
    m.startsWith("glm") ||
    a === "glm_coding_plan"
  ) {
    return 128_000;
  }
  return 200_000;
}

export function extractRunContextTokens(
  usage?: Record<string, unknown> | null,
  agentType?: string | null,
): number | null {
  const parsed = parseRunTokenUsage(usage, agentType);
  return parsed && parsed.totalTokens > 0 ? parsed.totalTokens : null;
}

export interface AgentHubInputTokenSummary {
  totalInputTokens: number;
  cachedInputTokens: number | null;
  label: string;
  tooltip: string;
}

export function formatUserInputTokenSummary(
  runUsage?: Record<string, unknown> | null,
  agentType?: string | null,
): AgentHubInputTokenSummary | null {
  const parsed = parseRunTokenUsage(runUsage, agentType);
  if (!parsed || parsed.totalInputTokens <= 0) return null;
  const hitRate =
    parsed.cachedInputTokens !== null
      ? Math.min(
          100,
          Math.round((parsed.cachedInputTokens / parsed.totalInputTokens) * 100),
        )
      : null;
  const cachedText =
    parsed.cachedInputTokens !== null
      ? `${formatCompactTokens(parsed.cachedInputTokens)} (${hitRate}%)`
      : "--";
  const label = `输入 ${formatCompactTokens(parsed.totalInputTokens)} · 缓存 ${cachedText}`;
  const parts = [
    `本轮输入总计 ${parsed.totalInputTokens.toLocaleString()} tokens（含系统提示、工具调用、Skill、MCP 与历史上下文）`,
  ];
  if (parsed.cachedInputTokens !== null && hitRate !== null) {
    parts.push(
      `缓存命中 ${parsed.cachedInputTokens.toLocaleString()} tokens（${hitRate}%）`,
    );
  } else {
    parts.push("未上报缓存 token 明细");
  }
  if (parsed.cacheWriteTokens !== null && parsed.cacheWriteTokens > 0) {
    parts.push(
      `缓存写入 ${parsed.cacheWriteTokens.toLocaleString()} tokens`,
    );
  }
  return {
    totalInputTokens: parsed.totalInputTokens,
    cachedInputTokens: parsed.cachedInputTokens,
    label,
    tooltip: parts.join(" · "),
  };
}

export interface AgentHubReplyTokenSummary {
  totalTokens: number;
  estimated: boolean;
  label: string;
  tooltip: string;
}

export function formatReplyTokenSummary(input: {
  runUsage?: Record<string, unknown> | null;
  messageUsage?: Record<string, unknown> | null;
  agentType?: string | null;
  content?: string;
  thinking?: string;
}): AgentHubReplyTokenSummary | null {
  const usage =
    input.runUsage && typeof input.runUsage === "object"
      ? input.runUsage
      : input.messageUsage && typeof input.messageUsage === "object"
        ? input.messageUsage
        : null;

  const parsed = parseRunTokenUsage(usage, input.agentType);
  if (parsed && parsed.totalTokens > 0) {
    const details: string[] = [];
    if (parsed.totalInputTokens > 0) {
      details.push(`输入 ${formatCompactTokens(parsed.totalInputTokens)}`);
    }
    if (parsed.cachedInputTokens !== null && parsed.cachedInputTokens > 0) {
      details.push(`缓存读取 ${formatCompactTokens(parsed.cachedInputTokens)}`);
    }
    if (parsed.cacheWriteTokens !== null && parsed.cacheWriteTokens > 0) {
      details.push(`缓存写入 ${formatCompactTokens(parsed.cacheWriteTokens)}`);
    }
    if (parsed.outputTokens !== null && parsed.outputTokens > 0) {
      details.push(`输出 ${formatCompactTokens(parsed.outputTokens)}`);
    }
    if (parsed.thoughtTokens !== null && parsed.thoughtTokens > 0) {
      details.push(`思考 ${formatCompactTokens(parsed.thoughtTokens)}`);
    }
    if (parsed.costUsd) {
      details.push(`费用 $${parsed.costUsd.toFixed(4)}`);
    }
    const label = `${formatCompactTokens(parsed.totalTokens)} tokens`;
    const tooltip =
      details.length > 0
        ? `本轮消耗 ${parsed.totalTokens.toLocaleString()} tokens（${details.join(" · ")}）`
        : `本轮消耗 ${parsed.totalTokens.toLocaleString()} tokens`;
    return {
      totalTokens: parsed.totalTokens,
      estimated: false,
      label,
      tooltip,
    };
  }

  const estimated =
    estimateTextTokens((input.content || "").trim()) +
    estimateTextTokens((input.thinking || "").trim());
  if (estimated <= 0) return null;
  return {
    totalTokens: estimated,
    estimated: true,
    label: `约 ${formatCompactTokens(estimated)} tokens`,
    tooltip: `未收到 Agent 用量统计，按回复与思考内容估算约 ${estimated.toLocaleString()} tokens`,
  };
}

export type AgentHubMarkdownImageRef =
  | { kind: "data"; src: string }
  | { kind: "remote"; url: string }
  | { kind: "local"; path: string }
  | { kind: "invalid" };

export function classifyMarkdownImageSrc(
  rawSrc?: string | null,
): AgentHubMarkdownImageRef {
  const trimmed = (rawSrc || "").trim();
  if (!trimmed) return { kind: "invalid" };
  if (/^data:image\/(?:png|jpeg|jpg|gif|webp);base64,[a-z0-9+/=\s]+$/i.test(trimmed)) {
    return { kind: "data", src: trimmed.replace(/\s+/g, "") };
  }
  const lower = trimmed.toLowerCase();
  if (lower.startsWith("data:") || lower.startsWith("javascript:") || lower.startsWith("vbscript:")) {
    return { kind: "invalid" };
  }
  if (lower.startsWith("http://") || lower.startsWith("https://")) {
    try {
      const parsed = new URL(trimmed);
      if (parsed.protocol === "http:" || parsed.protocol === "https:") {
        return { kind: "remote", url: parsed.toString() };
      }
    } catch {
      return { kind: "invalid" };
    }
    return { kind: "invalid" };
  }
  if (lower.startsWith("blob:")) {
    return { kind: "invalid" };
  }
  return { kind: "local", path: trimmed };
}

export interface AgentHubAgentTokenBreakdown {
  connectionId: string;
  agentType: string;
  displayName: string;
  totalTokens: number;
  inputTokens: number;
  cachedInputTokens?: number | null;
  cacheWriteTokens?: number | null;
  outputTokens: number;
  thoughtTokens: number;
  latestContextTokens: number;
  handoffTokens: number;
  costUsd?: number | null;
  sessionCount: number;
  runCount: number;
  source: "native_session" | "run_usage" | "estimated" | string;
}

export interface AgentHubConversationTokenStats {
  conversationId: string;
  totalTokens: number;
  totalInputTokens: number;
  totalCachedTokens?: number | null;
  totalOutputTokens: number;
  totalCostUsd?: number | null;
  handoffOverheadTokens: number;
  activeContextTokens: number;
  agentCount: number;
  byAgent: AgentHubAgentTokenBreakdown[];
  updatedAt: number;
}

export function computeFallbackConversationTokenStats(
  detail: AgentHubConversationDetail,
  connections: AgentHubConnection[] = [],
): AgentHubConversationTokenStats {
  const connMap = new Map(connections.map((c) => [c.id, c]));
  const byKey = new Map<string, AgentHubAgentTokenBreakdown>();
  let handoffOverheadTokens = 0;
  let activeContextTokens = 0;
  let activeContextTs = -1;

  for (const run of detail.runs || []) {
    const key = `${run.connectionId}::${run.agentType}`;
    let entry = byKey.get(key);
    if (!entry) {
      entry = {
        connectionId: run.connectionId,
        agentType: run.agentType,
        displayName: connMap.get(run.connectionId)?.displayName || run.agentType,
        totalTokens: 0,
        inputTokens: 0,
        cachedInputTokens: null,
        cacheWriteTokens: null,
        outputTokens: 0,
        thoughtTokens: 0,
        latestContextTokens: 0,
        handoffTokens: 0,
        costUsd: null,
        sessionCount: 0,
        runCount: 0,
        source: "run_usage",
      };
      byKey.set(key, entry);
    }
    entry.runCount += 1;

    if (
      run.handoff &&
      typeof run.handoff === "object" &&
      run.handoff.mode === "handoff"
    ) {
      const est = readPositiveNumber(run.handoff, ["estimatedTokens"]);
      if (est) {
        const rounded = Math.round(est);
        entry.handoffTokens += rounded;
        handoffOverheadTokens += rounded;
      }
    }

    const parsed = parseRunTokenUsage(run.usage, run.agentType);
    if (!parsed) continue;
    entry.totalTokens += parsed.totalTokens;
    entry.inputTokens += parsed.totalInputTokens;
    if (parsed.cachedInputTokens !== null) {
      entry.cachedInputTokens = (entry.cachedInputTokens ?? 0) + parsed.cachedInputTokens;
    }
    if (parsed.cacheWriteTokens !== null) {
      entry.cacheWriteTokens = (entry.cacheWriteTokens ?? 0) + parsed.cacheWriteTokens;
    }
    entry.outputTokens += parsed.outputTokens ?? 0;
    entry.thoughtTokens += parsed.thoughtTokens ?? 0;
    if (parsed.costUsd) {
      entry.costUsd = (entry.costUsd ?? 0) + parsed.costUsd;
    }
    const ts = run.endedAt ?? run.startedAt;
    if (ts >= activeContextTs) {
      activeContextTs = ts;
      activeContextTokens = parsed.totalTokens;
    }
    if (parsed.totalTokens > entry.latestContextTokens) {
      entry.latestContextTokens = parsed.totalTokens;
    }
  }

  let byAgent = Array.from(byKey.values()).filter((a) => a.totalTokens > 0);
  if (byAgent.length === 0 && detail.messages.length > 0) {
    let msgTotal = 0;
    let inTotal = 0;
    let outTotal = 0;
    for (const m of detail.messages) {
      const t = estimateTextTokens(m.content);
      msgTotal += t;
      if (m.role === "user") inTotal += t;
      else if (m.role === "assistant") outTotal += t;
    }
    if (msgTotal > 0) {
      const lastRun = [...(detail.runs || [])]
        .reverse()
        .find((r) => r.stage !== "compacting");
      const connId = lastRun?.connectionId || detail.conversation.activeConnectionId || "session";
      const agentType = lastRun?.agentType || connMap.get(connId)?.agentType || connId;
      byAgent = [
        {
          connectionId: connId,
          agentType,
          displayName: connMap.get(connId)?.displayName || agentType,
          totalTokens: msgTotal,
          inputTokens: inTotal,
          cachedInputTokens: null,
          cacheWriteTokens: null,
          outputTokens: outTotal,
          thoughtTokens: 0,
          latestContextTokens: msgTotal,
          handoffTokens: 0,
          costUsd: null,
          sessionCount: 0,
          runCount: detail.runs.length,
          source: "estimated",
        },
      ];
      activeContextTokens = msgTotal;
    }
  }

  byAgent.sort((a, b) => b.totalTokens - a.totalTokens);

  const totalTokens = byAgent.reduce((sum, a) => sum + a.totalTokens, 0);
  const totalInputTokens = byAgent.reduce((sum, a) => sum + a.inputTokens, 0);
  const totalOutputTokens = byAgent.reduce((sum, a) => sum + a.outputTokens, 0);
  const cachedItems = byAgent.filter((a) => a.cachedInputTokens !== null);
  const totalCachedTokens =
    cachedItems.length > 0
      ? cachedItems.reduce((sum, a) => sum + (a.cachedInputTokens ?? 0), 0)
      : null;
  const costItems = byAgent.filter((a) => a.costUsd !== null && a.costUsd !== undefined);
  const totalCostUsd =
    costItems.length > 0
      ? costItems.reduce((sum, a) => sum + (a.costUsd ?? 0), 0)
      : null;

  return {
    conversationId: detail.conversation.id,
    totalTokens,
    totalInputTokens,
    totalCachedTokens,
    totalOutputTokens,
    totalCostUsd,
    handoffOverheadTokens,
    activeContextTokens,
    agentCount: byAgent.length,
    byAgent,
    updatedAt: Date.now(),
  };
}

export function estimateTextTokens(text: string): number {
  if (!text) return 0;
  let cjk = 0;
  let other = 0;
  for (const ch of text) {
    const code = ch.codePointAt(0) ?? 0;
    if (
      (code >= 0x4e00 && code <= 0x9fff) ||
      (code >= 0x3000 && code <= 0x303f) ||
      (code >= 0xff00 && code <= 0xffef) ||
      (code >= 0x3400 && code <= 0x4dbf)
    ) {
      cjk += 1;
    } else {
      other += 1;
    }
  }
  return Math.ceil(cjk * 0.7 + other * 0.28);
}

export interface ComputeContextUsageInput {
  runs?: AgentHubRun[];
  messages?: AgentHubMessage[];
  constraints?: AgentHubConstraint[];
  acceptedPlanMd?: string | null;
  draftInput?: string;
  modelId?: string | null;
  agentType?: string | null;
}

export function computeConversationContextUsage({
  runs = [],
  messages = [],
  constraints = [],
  acceptedPlanMd,
  draftInput = "",
  modelId,
  agentType,
}: ComputeContextUsageInput): AgentHubContextUsage {
  let latestRun: AgentHubRun | null = null;
  let latestRunTokens: number | null = null;

  for (const run of runs) {
    const tokens = extractRunContextTokens(run.usage, run.agentType);
    if (tokens === null) continue;
    const runTime = run.endedAt ?? run.startedAt;
    const prevTime = latestRun ? (latestRun.endedAt ?? latestRun.startedAt) : -1;
    if (!latestRun || runTime >= prevTime) {
      latestRun = run;
      latestRunTokens = tokens;
    }
  }

  const maxTokens = resolveModelContextWindow(
    modelId,
    agentType,
    latestRun?.usage,
  );
  const compactionRule = resolveAgentCompactionRule(agentType, modelId, maxTokens);
  const draftTokens = estimateTextTokens(draftInput.trim());

  const lastCompaction = [...messages]
    .reverse()
    .find((m) => m.role === "system" && m.messageKind === "compaction");
  const latestRunTime = latestRun
    ? (latestRun.endedAt ?? latestRun.startedAt)
    : -1;
  const useCompactionCheckpoint = Boolean(
    lastCompaction && lastCompaction.createdAt >= latestRunTime,
  );

  let usedTokens = 0;
  let isEstimatedFromRun = false;
  let sourceNote = "根据当前会话内容估算";

  if (useCompactionCheckpoint && lastCompaction) {
    const metaPost = readPositiveNumber(
      lastCompaction.metadata && typeof lastCompaction.metadata === "object"
        ? (lastCompaction.metadata as Record<string, unknown>)
        : {},
      ["postTokens", "post_tokens"],
    );
    const summaryTokens = metaPost
      ? Math.round(metaPost)
      : estimateTextTokens(lastCompaction.content);
    const trailingMsgTokens = messages
      .filter((m) => m.seq > lastCompaction.seq && (m.role === "user" || m.role === "assistant"))
      .reduce((acc, m) => acc + estimateTextTokens(m.content), 0);
    usedTokens = summaryTokens + trailingMsgTokens + draftTokens;
    sourceNote = "基于上次压缩摘要估算";
  } else if (latestRun && latestRunTokens !== null) {
    const cutoff = latestRun.endedAt ?? latestRun.startedAt;
    const trailingMsgTokens = messages
      .filter((m) => m.runId !== latestRun!.id && m.createdAt > cutoff)
      .reduce((acc, m) => acc + estimateTextTokens(m.content), 0);
    usedTokens = latestRunTokens + trailingMsgTokens + draftTokens;
    isEstimatedFromRun = true;
    sourceNote = "根据上一次响应的估算值";
  } else {
    const msgTokens = messages.reduce(
      (acc, m) => acc + estimateTextTokens(m.content),
      0,
    );
    const constraintTokens = constraints.reduce(
      (acc, c) => acc + estimateTextTokens(c.text),
      0,
    );
    const planTokens = acceptedPlanMd ? estimateTextTokens(acceptedPlanMd) : 0;
    usedTokens = msgTokens + constraintTokens + planTokens + draftTokens;
  }

  const percent =
    usedTokens <= 0
      ? 0
      : Math.min(100, Math.round((usedTokens / maxTokens) * 100));

  return {
    usedTokens,
    maxTokens,
    percent,
    usedText: formatCompactTokens(usedTokens),
    maxText: formatCompactTokens(maxTokens),
    sourceNote,
    isEstimatedFromRun,
    compactionRule,
  };
}

export function formatWorkDuration(ms?: number | null): string {
  if (typeof ms !== "number" || !Number.isFinite(ms) || ms <= 0) return "";
  if (ms < 1000) return "不到 1 秒";
  const totalSec = Math.round(ms / 1000);
  if (totalSec < 60) return `${totalSec} 秒`;
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return secs > 0 ? `${mins} 分 ${secs} 秒` : `${mins} 分钟`;
}

export function formatMessageTimestamp(
  ms?: number | null,
  nowMs: number = Date.now(),
): string {
  if (typeof ms !== "number" || !Number.isFinite(ms) || ms <= 0) return "";
  const d = new Date(ms);
  const now = new Date(nowMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  const base = `${d.getMonth() + 1}月${d.getDate()}日 ${pad(d.getHours())}:${pad(d.getMinutes())}`;
  return d.getFullYear() === now.getFullYear()
    ? base
    : `${d.getFullYear()}年${base}`;
}

export interface AgentHubHandoffNotice {
  fromAgentType: string;
  fromLabel: string;
  toAgentType: string;
  toLabel: string;
  reason: string;
}

const AGENT_FALLBACK_NAMES: Record<string, string> = {
  codex: "Codex",
  claude: "Claude Code",
  antigravity: "Antigravity",
  grok: "Grok",
  opencode: "OpenCode",
  dsh: "DSH Harness",
  kimi: "Kimi Code",
  pi: "Pi",
  glm_coding_plan: "GLM Coding Plan",
  minimax: "MiniMax",
  deepseek_api: "DeepSeek",
};

function resolveFriendlyModelLabel(
  connectionId?: string | null,
  agentType?: string | null,
  modelId?: string | null,
  modelDisplayMap?: Map<string, string>,
): string {
  if (connectionId && modelId && modelDisplayMap) {
    const mapped = modelDisplayMap.get(`${connectionId}::${modelId}`);
    if (mapped) return mapped;
  }
  if (modelId && modelId.trim()) return modelId.trim();
  const key = agentType || connectionId || "";
  return AGENT_FALLBACK_NAMES[key] || key || "Agent";
}

export function detectMessageHandoff(params: {
  currentRun?: AgentHubRun | null;
  prevRun?: AgentHubRun | null;
  currentMsg?: Pick<AgentHubMessage, "connectionId" | "agentType" | "metadata" | "messageKind"> | null;
  prevAssistantMsg?: Pick<AgentHubMessage, "connectionId" | "agentType" | "metadata" | "messageKind"> | null;
  modelDisplayMap?: Map<string, string>;
}): AgentHubHandoffNotice | null {
  const { currentRun, prevRun, currentMsg, prevAssistantMsg, modelDisplayMap } = params;
  if (!prevAssistantMsg) return null;

  const fromConn = prevRun?.connectionId || prevAssistantMsg.connectionId || "";
  const fromAgentType = prevAssistantMsg.agentType || prevRun?.agentType || fromConn || "codex";
  const fromModel =
    prevRun?.actualModel ||
    prevRun?.requestedModel ||
    (typeof prevAssistantMsg.metadata?.model === "string"
      ? prevAssistantMsg.metadata.model
      : null);

  const toConn = currentRun?.connectionId || currentMsg?.connectionId || "";
  const toAgentType = currentMsg?.agentType || currentRun?.agentType || toConn || "codex";
  const toModel =
    currentRun?.actualModel ||
    currentRun?.requestedModel ||
    (typeof currentMsg?.metadata?.model === "string"
      ? currentMsg.metadata.model
      : null);

  const isPlanToExec =
    (currentRun?.stage === "implementing" ||
      currentMsg?.metadata?.stage === "implementing") &&
    (prevAssistantMsg.messageKind === "plan" ||
      prevRun?.stage === "planning" ||
      prevAssistantMsg.metadata?.stage === "planning");

  const isConnChanged = Boolean(fromConn && toConn && fromConn !== toConn);
  const isModelChanged = Boolean(
    fromModel && toModel && fromModel.toLowerCase() !== toModel.toLowerCase(),
  );

  // 未实际切换 Agent 或模型时不显示交接提示，避免出现「从 A 交接至 A」
  if (!isConnChanged && !isModelChanged) {
    return null;
  }

  const fromLabel = resolveFriendlyModelLabel(
    fromConn,
    fromAgentType,
    fromModel,
    modelDisplayMap,
  );
  const toLabel = resolveFriendlyModelLabel(
    toConn,
    toAgentType,
    toModel,
    modelDisplayMap,
  );

  if (
    fromAgentType === toAgentType &&
    fromLabel.toLowerCase() === toLabel.toLowerCase()
  ) {
    return null;
  }

  const hasPlan = Boolean(currentRun?.handoff?.hasAcceptedPlan);
  const planVer =
    typeof currentRun?.handoff?.acceptedPlanVersion === "number"
      ? currentRun.handoff.acceptedPlanVersion
      : 0;

  const reason = isPlanToExec
    ? hasPlan && planVer > 0
      ? `协作实现 · 已附带批准方案 v${planVer}`
      : "协作实现"
    : "跨模型接力 · 已同步上下文";

  return {
    fromAgentType,
    fromLabel,
    toAgentType,
    toLabel,
    reason,
  };
}

export interface AgentHubToolStep {
  id: string;
  name: string;
  phase: "running" | "completed" | "failed";
  startedAt: number;
  endedAt?: number;
  textOffset?: number;
  detail?: Record<string, unknown>;
}

export interface SubagentItemInfo {
  id: string;
  nickname: string;
  role?: string;
  model?: string;
  status: "started" | "completed" | "failed" | "interacted";
  message?: string;
  prompt?: string;
}

export interface SubagentGroupInfo {
  items: SubagentItemInfo[];
  summaryText: string;
  hasRunning: boolean;
}

export interface ToolGroupSummary {
  icon: "edit" | "read" | "command" | "web" | "mcp" | "other";
  summaryText: string;
  isRunning: boolean;
  counts: {
    read: number;
    search: number;
    edit: number;
    command: number;
    mcp: number;
    web: number;
    other: number;
  };
}

export type InterleavedRunBlock =
  | { kind: "text"; text: string }
  | {
      kind: "activity";
      key: string;
      subagentSteps: AgentHubToolStep[];
      toolSteps: AgentHubToolStep[];
    };

export interface AgentHubQueuedMessage {
  id: string;
  conversationId: string;
  content: string;
  attachments: AgentHubAttachment[];
  mode: string;
  permissionMode: string;
  connectionId: string;
  modelId?: string;
  effort?: string;
  fastMode: boolean;
  stage: string;
  createdAt: number;
}

function readEventToolId(ev: AgentHubEvent): string {
  const top = ev.payload?.toolId;
  if (typeof top === "string" && top.trim()) return top.trim();
  const detail = ev.payload?.detail;
  if (detail && typeof detail === "object") {
    const rec = detail as Record<string, unknown>;
    for (const key of ["id", "tool_use_id", "toolCallId"]) {
      const val = rec[key];
      if (typeof val === "string" && val.trim()) return val.trim();
    }
  }
  return ev.id;
}

function isBetterToolName(nextName: string, prevName: string): boolean {
  const cleanNext = nextName.trim();
  const cleanPrev = prevName.trim();
  if (!cleanNext) return false;
  if (!cleanPrev) return true;
  if (cleanNext === cleanPrev) return false;
  const genericPrev =
    cleanPrev === "工具调用" ||
    cleanPrev === "tool" ||
    cleanPrev === "tool_result" ||
    cleanPrev === "执行命令" ||
    cleanPrev === "读取文件" ||
    cleanPrev === "编辑文件" ||
    cleanPrev === "写入文件" ||
    cleanPrev === "修改文件" ||
    cleanPrev === "搜索代码";
  if (genericPrev && cleanNext !== "tool" && cleanNext !== "tool_result") {
    return true;
  }
  return cleanNext.includes(":") && !cleanPrev.includes(":");
}

export function aggregateRunToolSteps(events: AgentHubEvent[]): AgentHubToolStep[] {
  const steps: AgentHubToolStep[] = [];
  const indexById = new Map<string, number>();

  for (const ev of events) {
    if (
      ev.eventType !== "tool.started" &&
      ev.eventType !== "tool.updated" &&
      ev.eventType !== "tool.completed" &&
      ev.eventType !== "tool.failed"
    ) {
      continue;
    }
    const id = readEventToolId(ev);
    const rawName = typeof ev.payload?.name === "string" ? ev.payload.name.trim() : "";
    const detail =
      ev.payload?.detail && typeof ev.payload.detail === "object"
        ? (ev.payload.detail as Record<string, unknown>)
        : undefined;
    const rawOffset = ev.payload?.textOffset;
    const textOffset =
      typeof rawOffset === "number" && Number.isFinite(rawOffset) && rawOffset >= 0
        ? Math.floor(rawOffset)
        : undefined;
    const phase: AgentHubToolStep["phase"] =
      ev.eventType === "tool.failed"
        ? "failed"
        : ev.eventType === "tool.completed"
          ? "completed"
          : "running";

    const existingIdx = indexById.get(id);
    if (existingIdx === undefined) {
      indexById.set(id, steps.length);
      steps.push({
        id,
        name: rawName || "工具调用",
        phase,
        startedAt: ev.createdAt,
        endedAt: phase === "running" ? undefined : ev.createdAt,
        textOffset,
        detail,
      });
      continue;
    }

    const current = steps[existingIdx];
    const nextName =
      rawName &&
      (isBetterToolName(rawName, current.name) ||
        (ev.eventType === "tool.updated" && rawName.length > current.name.length))
        ? rawName
        : current.name;
    // 终态不被晚到的 updated 回退回 running
    const nextPhase: AgentHubToolStep["phase"] =
      current.phase === "running" ? phase : current.phase;
    const nextEndedAt =
      phase === "running"
        ? current.endedAt
        : current.endedAt ?? ev.createdAt;
    const nextDetail =
      current.detail && detail
        ? { ...current.detail, ...detail }
        : detail || current.detail;

    steps[existingIdx] = {
      ...current,
      name: nextName,
      phase: nextPhase,
      startedAt: Math.min(current.startedAt, ev.createdAt),
      endedAt: nextEndedAt,
      textOffset: current.textOffset ?? textOffset,
      detail: nextDetail,
    };
  }

  return steps;
}

export function extractToolDetailPreview(
  detail?: Record<string, unknown>,
  maxChars = 600,
): string | null {
  if (!detail) return null;
  const pickText = (value: unknown): string | null => {
    if (typeof value === "string" && value.trim()) return value.trim();
    if (Array.isArray(value)) {
      const joined = value
        .map((item) => {
          if (typeof item === "string") return item;
          if (item && typeof item === "object" && "text" in item) {
            const t = (item as Record<string, unknown>).text;
            return typeof t === "string" ? t : "";
          }
          if (item && typeof item === "object" && "path" in item) {
            const p = (item as Record<string, unknown>).path;
            return typeof p === "string" ? p : "";
          }
          return "";
        })
        .filter(Boolean)
        .join("\n")
        .trim();
      if (joined) return joined;
    }
    return null;
  };

  const parts: string[] = [];
  const input =
    detail.input && typeof detail.input === "object"
      ? (detail.input as Record<string, unknown>)
      : undefined;
  const rawInput =
    detail.rawInput && typeof detail.rawInput === "object"
      ? (detail.rawInput as Record<string, unknown>)
      : undefined;

  const cmd =
    pickText(detail.command) ||
    pickText(input?.command) ||
    pickText(rawInput?.command);
  if (cmd) parts.push(`$ ${cmd}`);

  const filePath =
    pickText(detail.file_path) ||
    pickText(detail.path) ||
    pickText(input?.file_path) ||
    pickText(input?.path) ||
    pickText(rawInput?.file_path) ||
    pickText(rawInput?.path);
  if (filePath && !cmd) parts.push(filePath);

  const changesText = pickText(detail.changes);
  if (changesText && !cmd) parts.push(changesText);

  const promptText = pickText(detail.prompt) || pickText(input?.prompt);
  if (promptText && !cmd) parts.push(promptText);

  const subagents = Array.isArray(detail._perchSubagents)
    ? detail._perchSubagents
    : null;
  if (subagents && subagents.length > 0) {
    const lines = subagents
      .map((entry) => {
        if (!entry || typeof entry !== "object") return "";
        const rec = entry as Record<string, unknown>;
        const nick = typeof rec.nickname === "string" ? rec.nickname.trim() : "";
        const msg = typeof rec.message === "string" ? rec.message.trim() : "";
        if (nick && msg) return `${nick}: ${msg}`;
        return nick || msg;
      })
      .filter(Boolean);
    if (lines.length > 0) parts.push(lines.join("\n"));
  }

  const output =
    pickText(detail.aggregatedOutput) ||
    pickText(detail.aggregated_output) ||
    pickText(detail.output) ||
    pickText(detail.content) ||
    pickText(detail.result);
  if (output) parts.push(output);

  const errText = pickText(detail.error);
  if (errText) parts.push(`错误: ${errText}`);

  if (parts.length === 0) return null;
  const combined = parts.join("\n\n");
  return combined.length > maxChars
    ? `${combined.slice(0, maxChars).trimEnd()}…`
    : combined;
}

type ToolCategory = "read" | "search" | "edit" | "command" | "mcp" | "web" | "other";

export function classifyToolStep(step: AgentHubToolStep): {
  isSubagent: boolean;
  counts: Partial<Record<ToolCategory, number>>;
} {
  const detail = step.detail || {};
  const itemType = typeof detail.type === "string" ? detail.type.trim() : "";
  const rawName = typeof detail.name === "string" ? detail.name.trim() : "";
  const kind = typeof detail.kind === "string" ? detail.kind.trim().toLowerCase() : "";
  const lowerItemType = itemType.toLowerCase();
  const lowerRawName = rawName.toLowerCase();
  const lowerStepName = step.name.trim().toLowerCase();

  if (
    lowerItemType === "collabagenttoolcall" ||
    lowerItemType === "subagentactivity" ||
    Array.isArray(detail._perchSubagents) ||
    ["agent", "task", "invoke_subagent", "subagent", "dispatch_agent", "define_subagent", "run_workflow", "swarm"].includes(
      lowerRawName,
    ) ||
    lowerStepName.startsWith("子代理:") ||
    lowerStepName.startsWith("启动子代理") ||
    lowerStepName.startsWith("等待子代理") ||
    lowerStepName.startsWith("通知子代理") ||
    lowerStepName.startsWith("恢复子代理") ||
    lowerStepName.startsWith("关闭子代理") ||
    lowerStepName.startsWith("中断子代理") ||
    lowerStepName.startsWith("查看子代理") ||
    lowerStepName.endsWith("开始工作") ||
    lowerStepName.endsWith("已完成") && lowerItemType === "subagentactivity"
  ) {
    return { isSubagent: true, counts: {} };
  }

  if (lowerItemType === "commandexecution") {
    const actions = Array.isArray(detail.commandActions) ? detail.commandActions : [];
    if (actions.length > 0) {
      const counts: Partial<Record<ToolCategory, number>> = {};
      for (const act of actions) {
        const at =
          act && typeof act === "object" && "type" in act
            ? String((act as Record<string, unknown>).type || "").toLowerCase()
            : "";
        if (at === "read" || at === "listfiles") {
          counts.read = (counts.read || 0) + 1;
        } else if (at === "search") {
          counts.search = (counts.search || 0) + 1;
        } else {
          counts.command = (counts.command || 0) + 1;
        }
      }
      return { isSubagent: false, counts };
    }
    return { isSubagent: false, counts: { command: 1 } };
  }

  if (lowerItemType === "filechange") {
    const changes = Array.isArray(detail.changes) ? detail.changes : [];
    return { isSubagent: false, counts: { edit: Math.max(1, changes.length) } };
  }

  if (lowerItemType === "mcptoolcall" || lowerItemType === "dynamictoolcall" || lowerStepName.startsWith("mcp:")) {
    return { isSubagent: false, counts: { mcp: 1 } };
  }

  if (lowerItemType === "websearch" || lowerStepName.startsWith("搜索网页")) {
    return { isSubagent: false, counts: { web: 1 } };
  }

  if (
    ["read", "read_file", "view_file", "list_dir", "listfiles"].includes(lowerRawName) ||
    kind === "read" ||
    lowerStepName.startsWith("读取文件") ||
    lowerStepName.startsWith("查看图片") ||
    lowerItemType === "imageview"
  ) {
    return { isSubagent: false, counts: { read: 1 } };
  }

  if (
    ["grep", "glob", "search", "batch_search", "ripgrep", "find_files"].includes(lowerRawName) ||
    kind === "search" ||
    lowerStepName.startsWith("搜索:") ||
    lowerStepName.startsWith("搜索代码")
  ) {
    return { isSubagent: false, counts: { search: 1 } };
  }

  if (
    ["edit", "edit_file", "multiedit", "apply_patch", "write", "write_file", "create_file"].includes(lowerRawName) ||
    kind === "edit" ||
    lowerStepName.startsWith("编辑文件") ||
    lowerStepName.startsWith("写入文件") ||
    lowerStepName.startsWith("修改文件") ||
    /^修改\s+\d+\s+个文件/.test(step.name.trim())
  ) {
    return { isSubagent: false, counts: { edit: 1 } };
  }

  if (
    ["bash", "shell", "run_command", "execute_command", "terminal"].includes(lowerRawName) ||
    kind === "execute" ||
    lowerStepName.startsWith("执行命令")
  ) {
    return { isSubagent: false, counts: { command: 1 } };
  }

  return { isSubagent: false, counts: { other: 1 } };
}

function normalizeSubagentStatus(
  rawStatus: unknown,
  fallbackPhase: AgentHubToolStep["phase"],
  itemKind?: string,
): SubagentItemInfo["status"] {
  const s = typeof rawStatus === "string" ? rawStatus.trim().toLowerCase() : "";
  if (itemKind === "completed" || ["completed", "done", "succeeded", "shutdown"].includes(s)) {
    return "completed";
  }
  if (itemKind === "interrupted" || ["failed", "error", "errored", "interrupted", "notfound"].includes(s)) {
    return "failed";
  }
  if (itemKind === "interacted") return "interacted";
  if (["running", "pendinginit", "inprogress", "started"].includes(s)) return "started";
  if (fallbackPhase === "completed") return "completed";
  if (fallbackPhase === "failed") return "failed";
  return "started";
}

function joinChineseNames(names: string[]): string {
  if (names.length === 0) return "";
  if (names.length === 1) return names[0];
  if (names.length === 2) return `${names[0]}和${names[1]}`;
  return `${names.slice(0, -1).join("、")}和${names[names.length - 1]}`;
}

export function buildSubagentGroupInfo(steps: AgentHubToolStep[]): SubagentGroupInfo {
  const byId = new Map<string, SubagentItemInfo>();

  for (const step of steps) {
    const detail = step.detail || {};
    const prompt = typeof detail.prompt === "string" && detail.prompt.trim()
      ? detail.prompt.trim()
      : undefined;
    const itemKind = typeof detail.kind === "string" ? detail.kind.trim().toLowerCase() : undefined;
    const subs = Array.isArray(detail._perchSubagents) ? detail._perchSubagents : [];

    if (subs.length > 0) {
      for (const raw of subs) {
        if (!raw || typeof raw !== "object") continue;
        const rec = raw as Record<string, unknown>;
        const id =
          typeof rec.threadId === "string" && rec.threadId.trim()
            ? rec.threadId.trim()
            : step.id;
        const nickname =
          typeof rec.nickname === "string" && rec.nickname.trim()
            ? rec.nickname.trim()
            : typeof rec.role === "string" && rec.role.trim()
              ? rec.role.trim()
              : "子代理";
        const status = normalizeSubagentStatus(rec.status, step.phase, itemKind);
        const prev = byId.get(id);
        byId.set(id, {
          id,
          nickname,
          role: typeof rec.role === "string" && rec.role.trim() ? rec.role.trim() : prev?.role,
          model: typeof rec.model === "string" && rec.model.trim() ? rec.model.trim() : prev?.model,
          status,
          message:
            typeof rec.message === "string" && rec.message.trim()
              ? rec.message.trim()
              : prev?.message,
          prompt: prompt || prev?.prompt,
        });
      }
      continue;
    }

    const input =
      detail.input && typeof detail.input === "object"
        ? (detail.input as Record<string, unknown>)
        : detail.rawInput && typeof detail.rawInput === "object"
          ? (detail.rawInput as Record<string, unknown>)
          : {};
    const cleanedName = (() => {
      for (const v of [input.name, input.Role, input.role, input.subagent_type, input.TypeName]) {
        if (typeof v === "string" && v.trim()) return v.trim();
      }
      return step.name
        .replace(/^(启动子代理|等待子代理|通知子代理|恢复子代理|关闭子代理|中断子代理|子代理)[:：]\s*/, "")
        .replace(/\s*(开始工作|已完成|已中断|协作中)$/, "")
        .trim() || "子代理";
    })();
    const status = normalizeSubagentStatus(detail.status, step.phase, itemKind);
    const prev = byId.get(cleanedName);
    byId.set(cleanedName, {
      id: prev?.id || step.id,
      nickname: cleanedName,
      model: prev?.model,
      status,
      message: prev?.message,
      prompt: prompt || prev?.prompt,
    });
  }

  const items = Array.from(byId.values());
  const startedNames = items.filter((i) => i.status === "started").map((i) => i.nickname);
  const completedNames = items.filter((i) => i.status === "completed").map((i) => i.nickname);
  const interactedNames = items.filter((i) => i.status === "interacted").map((i) => i.nickname);
  const failedNames = items.filter((i) => i.status === "failed").map((i) => i.nickname);

  const segments: string[] = [];
  if (startedNames.length > 0) segments.push(`${joinChineseNames(startedNames)} 开始工作`);
  if (interactedNames.length > 0) segments.push(`与 ${joinChineseNames(interactedNames)} 交互`);
  if (completedNames.length > 0) segments.push(`${joinChineseNames(completedNames)} 已完成`);
  if (failedNames.length > 0) segments.push(`${joinChineseNames(failedNames)} 已中断`);

  return {
    items,
    summaryText: segments.join("，") || "子代理协作",
    hasRunning: startedNames.length > 0 || items.some((i) => i.status === "interacted"),
  };
}

export function buildToolGroupSummary(steps: AgentHubToolStep[]): ToolGroupSummary {
  const counts = {
    read: 0,
    search: 0,
    edit: 0,
    command: 0,
    mcp: 0,
    web: 0,
    other: 0,
  };
  let isRunning = false;

  for (const step of steps) {
    if (step.phase === "running") isRunning = true;
    const classified = classifyToolStep(step);
    for (const [k, v] of Object.entries(classified.counts)) {
      const key = k as keyof typeof counts;
      counts[key] += v || 0;
    }
  }

  const parts: string[] = [];
  if (counts.read > 0) {
    parts.push(`${isRunning && counts.read === steps.length ? "正在读取" : "已读取"} ${counts.read} 个文件`);
  }
  if (counts.search > 0) {
    parts.push(`${isRunning && counts.search === steps.length ? "正在搜索" : "已搜索文件"} ${counts.search} 次`);
  }
  if (counts.edit > 0) {
    parts.push(`${isRunning && counts.edit === steps.length ? "正在编辑" : "已编辑"} ${counts.edit} 个文件`);
  }
  if (counts.command > 0) {
    parts.push(`${isRunning && counts.command === steps.length ? "正在执行" : "已运行"} ${counts.command} 条命令`);
  }
  if (counts.web > 0) {
    parts.push(`已搜索网页 ${counts.web} 次`);
  }
  if (counts.mcp > 0) {
    parts.push(`已调用 ${counts.mcp} 个插件工具`);
  }
  if (counts.other > 0) {
    parts.push(`${isRunning && parts.length === 0 ? "正在执行" : "已执行"} ${counts.other} 项操作`);
  }

  const icon: ToolGroupSummary["icon"] =
    counts.edit > 0
      ? "edit"
      : counts.read > 0 || counts.search > 0
        ? "read"
        : counts.command > 0
          ? "command"
          : counts.web > 0
            ? "web"
            : counts.mcp > 0
              ? "mcp"
              : "other";

  return {
    icon,
    summaryText: parts.join(" · ") || `${isRunning ? "正在执行" : "已执行"} ${steps.length} 步`,
    isRunning,
    counts,
  };
}

export function buildInterleavedRunBlocks(
  content: string,
  steps: AgentHubToolStep[],
): InterleavedRunBlock[] {
  if (steps.length === 0) {
    return content ? [{ kind: "text", text: content }] : [];
  }

  const hasAnyOffset = steps.some((s) => typeof s.textOffset === "number");
  if (!hasAnyOffset) {
    const subagentSteps: AgentHubToolStep[] = [];
    const toolSteps: AgentHubToolStep[] = [];
    for (const s of steps) {
      if (classifyToolStep(s).isSubagent) subagentSteps.push(s);
      else toolSteps.push(s);
    }
    const blocks: InterleavedRunBlock[] = [
      { kind: "activity", key: "all", subagentSteps, toolSteps },
    ];
    if (content) blocks.push({ kind: "text", text: content });
    return blocks;
  }

  const maxLen = content.length;
  const groups: Array<{
    offset: number;
    subagentSteps: AgentHubToolStep[];
    toolSteps: AgentHubToolStep[];
  }> = [];

  let lastKnownOffset = 0;
  for (const step of steps) {
    const rawOffset =
      typeof step.textOffset === "number"
        ? Math.max(0, Math.min(maxLen, step.textOffset))
        : lastKnownOffset;
    const clampedOffset = Math.max(lastKnownOffset, rawOffset);
    lastKnownOffset = clampedOffset;

    const isSub = classifyToolStep(step).isSubagent;
    const prev = groups[groups.length - 1];
    if (prev && content.slice(prev.offset, clampedOffset).trim().length === 0) {
      if (isSub) prev.subagentSteps.push(step);
      else prev.toolSteps.push(step);
    } else {
      groups.push({
        offset: clampedOffset,
        subagentSteps: isSub ? [step] : [],
        toolSteps: isSub ? [] : [step],
      });
    }
  }

  const blocks: InterleavedRunBlock[] = [];
  let cursor = 0;
  for (let i = 0; i < groups.length; i += 1) {
    const g = groups[i];
    if (g.offset > cursor) {
      const slice = content.slice(cursor, g.offset);
      if (slice.trim().length > 0) {
        blocks.push({ kind: "text", text: slice });
      }
    }
    blocks.push({
      kind: "activity",
      key: `act-${i}-${g.offset}`,
      subagentSteps: g.subagentSteps,
      toolSteps: g.toolSteps,
    });
    cursor = g.offset;
  }
  if (cursor < maxLen) {
    const tail = content.slice(cursor);
    if (tail.trim().length > 0) {
      blocks.push({ kind: "text", text: tail });
    }
  }

  return blocks;
}

export function extractLatestThinkingHeadline(thinking: string): string | null {
  const trimmed = thinking.trim();
  if (!trimmed) return null;
  const boldMatches = Array.from(trimmed.matchAll(/\*\*([^*\n]+)\*\*/g));
  if (boldMatches.length > 0) {
    const candidate = boldMatches[boldMatches.length - 1][1].trim();
    if (candidate) {
      return candidate.length > 80 ? `${candidate.slice(0, 80)}…` : candidate;
    }
  }
  const lines = trimmed
    .split(/\r?\n/)
    .map((line) => line.replace(/^\*+|\*+$/g, "").trim())
    .filter(Boolean);
  if (lines.length === 0) return null;
  const last = lines[lines.length - 1];
  return last.length > 80 ? `${last.slice(0, 80)}…` : last;
}

export function enqueueQueuedMessage(
  map: Record<string, AgentHubQueuedMessage[]>,
  item: AgentHubQueuedMessage,
): Record<string, AgentHubQueuedMessage[]> {
  const list = map[item.conversationId] || [];
  return { ...map, [item.conversationId]: [...list, item] };
}

export function prependQueuedMessage(
  map: Record<string, AgentHubQueuedMessage[]>,
  item: AgentHubQueuedMessage,
): Record<string, AgentHubQueuedMessage[]> {
  const list = map[item.conversationId] || [];
  return { ...map, [item.conversationId]: [item, ...list] };
}

export function removeQueuedMessage(
  map: Record<string, AgentHubQueuedMessage[]>,
  conversationId: string,
  itemId: string,
): Record<string, AgentHubQueuedMessage[]> {
  const list = map[conversationId];
  if (!list || list.length === 0) return map;
  const next = list.filter((item) => item.id !== itemId);
  if (next.length === 0) {
    const copy = { ...map };
    delete copy[conversationId];
    return copy;
  }
  return { ...map, [conversationId]: next };
}

export function extractQueuedMessage(
  map: Record<string, AgentHubQueuedMessage[]>,
  conversationId: string,
  itemId: string,
): { item: AgentHubQueuedMessage | null; next: Record<string, AgentHubQueuedMessage[]> } {
  const list = map[conversationId] || [];
  const item = list.find((entry) => entry.id === itemId) ?? null;
  if (!item) return { item: null, next: map };
  return { item, next: removeQueuedMessage(map, conversationId, itemId) };
}

export function shiftQueuedMessage(
  map: Record<string, AgentHubQueuedMessage[]>,
  conversationId: string,
): { item: AgentHubQueuedMessage | null; next: Record<string, AgentHubQueuedMessage[]> } {
  const list = map[conversationId] || [];
  if (list.length === 0) return { item: null, next: map };
  const [first, ...rest] = list;
  if (rest.length === 0) {
    const copy = { ...map };
    delete copy[conversationId];
    return { item: first, next: copy };
  }
  return { item: first, next: { ...map, [conversationId]: rest } };
}

export function moveQueuedMessageUp(
  map: Record<string, AgentHubQueuedMessage[]>,
  conversationId: string,
  itemId: string,
): Record<string, AgentHubQueuedMessage[]> {
  const list = map[conversationId];
  if (!list || list.length < 2) return map;
  const idx = list.findIndex((item) => item.id === itemId);
  if (idx <= 0) return map;
  const next = [...list];
  [next[idx - 1], next[idx]] = [next[idx], next[idx - 1]];
  return { ...map, [conversationId]: next };
}

export interface AgentHubPromptOption {
  id: string;
  key: string;
  label: string;
  description?: string;
  recommended?: boolean;
}

export interface AgentHubPromptQuestion {
  id: string;
  title: string;
  multiSelect?: boolean;
  options: AgentHubPromptOption[];
}

export interface AgentHubInteractivePrompt {
  sourceMessageId: string;
  sourceKind: "tool" | "markdown";
  questions: AgentHubPromptQuestion[];
}

const CHOICE_INTENT_RE =
  /请选择|请确认|哪种方案|哪个方案|哪一种|哪一项|选哪|更倾向|你希望|采用哪|确认以下|确认几个|确认一下|回复编号|回复选项|要不要|是否需要|需要我|选择.*(?:方式|方案|选项|一项|几项)|(?:\b(?:choose|which option|which approach|would you like|pick one|select one|select all)\b)/i;

const MULTI_SELECT_RE =
  /可多选|多选|多个选项|几项都可以|选择多项|select all that apply|multi[- ]?select|multiple choices/i;

const RECOMMENDED_RE =
  /^\s*[（(]?\s*(?:推荐|Recommended)\s*[）)]?\s*|\s*[（(]\s*(?:推荐|Recommended)\s*[）)]\s*$/gi;

const OPTION_KEYS = ["A", "B", "C", "D", "E", "F", "1", "2", "3", "4", "5", "6"];

function stripFencedCodeBlocks(md: string): string {
  return md.replace(/```[\s\S]*?```/g, "\n");
}

function cleanOptionText(raw: string): {
  label: string;
  description?: string;
  recommended: boolean;
} {
  let text = raw.trim();
  const recommended =
    /[（(]\s*(?:推荐|Recommended)\s*[）)]/i.test(text) ||
    /^\s*(?:推荐|Recommended)\s*[:：]/i.test(text);
  text = text.replace(RECOMMENDED_RE, "").trim();
  text = text.replace(/^(?:推荐|Recommended)\s*[:：]\s*/i, "").trim();

  // 优先解析 "**标题**：说明" 或 "**标题** - 说明"
  const boldSplit = text.match(/^\*\*([^*\n]+)\*\*\s*(?:[:：\-—–]\s*([\s\S]+))?$/);
  if (boldSplit) {
    const label = boldSplit[1].replace(RECOMMENDED_RE, "").trim();
    const desc = boldSplit[2]?.trim();
    return {
      label: label || text.replace(/\*\*/g, "").trim(),
      description: desc || undefined,
      recommended,
    };
  }

  const plain = text.replace(/\*\*/g, "").replace(/`/g, "").trim();
  const sepMatch = plain.match(/^([^:：—–]{2,36}?)\s*(?:[:：]|[—–]{1,2})\s+(.+)$/);
  if (sepMatch) {
    return {
      label: sepMatch[1].trim(),
      description: sepMatch[2].trim() || undefined,
      recommended,
    };
  }
  return { label: plain, recommended };
}

function extractToolQuestions(
  runEvents: Pick<AgentHubEvent, "payload">[] | undefined,
  sourceMessageId: string,
): AgentHubInteractivePrompt | null {
  if (!runEvents || runEvents.length === 0) return null;
  const matchedToolNames = new Set([
    "askuserquestion",
    "ask_question",
    "request_user_input",
    "user_question",
    "question",
  ]);
  for (let i = runEvents.length - 1; i >= 0; i -= 1) {
    const ev = runEvents[i];
    const detail =
      ev.payload?.detail && typeof ev.payload.detail === "object"
        ? (ev.payload.detail as Record<string, unknown>)
        : undefined;
    const rawName = String(
      detail?.name || detail?.tool || detail?.title || ev.payload?.name || "",
    )
      .trim()
      .toLowerCase();
    if (!matchedToolNames.has(rawName)) continue;
    const inputObj =
      detail?.input && typeof detail.input === "object"
        ? (detail.input as Record<string, unknown>)
        : detail?.rawInput && typeof detail.rawInput === "object"
          ? (detail.rawInput as Record<string, unknown>)
          : detail;
    const rawQuestions = Array.isArray(inputObj?.questions)
      ? inputObj.questions
      : null;
    if (!rawQuestions || rawQuestions.length === 0) continue;

    const questions: AgentHubPromptQuestion[] = [];
    for (let qi = 0; qi < rawQuestions.length && questions.length < 6; qi += 1) {
      const q = rawQuestions[qi];
      if (!q || typeof q !== "object") continue;
      const qObj = q as Record<string, unknown>;
      const title = String(qObj.question || qObj.title || qObj.header || "").trim();
      const rawOpts = Array.isArray(qObj.options) ? qObj.options : [];
      if (!title || rawOpts.length < 2) continue;

      const options: AgentHubPromptOption[] = [];
      for (let oi = 0; oi < rawOpts.length && options.length < 8; oi += 1) {
        const opt = rawOpts[oi];
        if (typeof opt === "string") {
          const parsed = cleanOptionText(opt);
          if (!parsed.label) continue;
          options.push({
            id: `q${qi}_o${oi}`,
            key: OPTION_KEYS[oi] || String(oi + 1),
            label: parsed.label,
            description: parsed.description,
            recommended: parsed.recommended || undefined,
          });
        } else if (opt && typeof opt === "object") {
          const oObj = opt as Record<string, unknown>;
          const rawLabel = String(oObj.label || oObj.text || oObj.value || "").trim();
          if (!rawLabel) continue;
          const parsed = cleanOptionText(rawLabel);
          const desc =
            typeof oObj.description === "string" && oObj.description.trim()
              ? oObj.description.trim()
              : parsed.description;
          options.push({
            id: `q${qi}_o${oi}`,
            key: OPTION_KEYS[oi] || String(oi + 1),
            label: parsed.label,
            description: desc,
            recommended:
              parsed.recommended || Boolean(oObj.recommended) || undefined,
          });
        }
      }
      if (options.length < 2) continue;
      questions.push({
        id: `q${qi}`,
        title: title.replace(/\*\*/g, "").trim(),
        multiSelect:
          Boolean(qObj.is_multi_select ?? qObj.multiSelect ?? qObj.multi_select) ||
          MULTI_SELECT_RE.test(title),
        options,
      });
    }
    if (questions.length > 0) {
      return {
        sourceMessageId,
        sourceKind: "tool",
        questions,
      };
    }
  }
  return null;
}

function matchQuestionHeader(line: string): string | null {
  const trimmed = line.trim();
  if (!trimmed) return null;
  // 排除纯选项行如 "A. xxx" / "方案 A：xxx"
  if (/^(?:[-*+]\s+)?(?:\*\*)?(?:方案\s*[A-F1-6一二三四五六]|选项\s*[A-F1-61-6]|[A-F][.、)）])\s*/i.test(trimmed)) {
    return null;
  }
  const headingMatch = trimmed.match(
    /^(?:#{1,4}\s*)?(?:\*\*)?(?:问题\s*\d+|Q\d+|\d+\s*[.、)）]|[一二三四五六七八九十]\s*[、.])\s*[:：]?\s*(.+?)(?:\*\*)?$/i,
  );
  if (!headingMatch) return null;
  const body = headingMatch[1].replace(/\*\*/g, "").trim();
  if (!body || body.length > 140) return null;
  const hasQuestionSignal =
    /[？?]/.test(body) ||
    CHOICE_INTENT_RE.test(body) ||
    /^(?:#{1,4}\s*)?(?:问题\s*\d+|Q\d+)/i.test(trimmed);
  return hasQuestionSignal ? body : null;
}

function matchOptionLine(line: string): { key?: string; body: string } | null {
  const trimmed = line.trim();
  if (!trimmed) return null;
  const schemeBullet = trimmed.match(
    /^(?:[-*+]\s+|\d+[.、)）]\s+)?(?:\*\*)?((?:方案|选项|Option)\s*[A-F1-6一二三四五六])(?:\*\*)?\s*(?:[:：\-—–]\s*(.+))?$/i,
  );
  if (schemeBullet) {
    const labelHead = schemeBullet[1].trim();
    const rest = (schemeBullet[2] || "").trim();
    return {
      key: labelHead.replace(/^(?:方案|选项|Option)\s*/i, "").trim().toUpperCase(),
      body: rest ? `**${labelHead}**：${rest}` : labelHead,
    };
  }
  const letterOpt = trimmed.match(/^(?:[-*+]\s+)?([A-Fa-f])[.、)）]\s+(.+)$/);
  if (letterOpt) {
    return { key: letterOpt[1].toUpperCase(), body: letterOpt[2].trim() };
  }
  const numOpt = trimmed.match(/^(\d{1,2})[.、)）]\s+(.+)$/);
  if (numOpt) {
    return { key: numOpt[1], body: numOpt[2].trim() };
  }
  const bulletOpt = trimmed.match(/^[-*+]\s+(.+)$/);
  if (bulletOpt) {
    return { body: bulletOpt[1].trim() };
  }
  return null;
}

function extractMarkdownQuestions(
  content: string,
  sourceMessageId: string,
): AgentHubInteractivePrompt | null {
  const stripped = stripFencedCodeBlocks(content).trim();
  if (!stripped) return null;
  if (!CHOICE_INTENT_RE.test(stripped) && !/[？?]\s*$/.test(stripped)) {
    return null;
  }

  const lines = stripped.split(/\r?\n/);

  // 1) 多题模式：2~6 个问题分组，每个问题下紧跟 ≥2 个子选项
  const multiQuestions: AgentHubPromptQuestion[] = [];
  let i = 0;
  while (i < lines.length && multiQuestions.length < 6) {
    const qTitle = matchQuestionHeader(lines[i]);
    if (!qTitle) {
      i += 1;
      continue;
    }
    const opts: AgentHubPromptOption[] = [];
    let j = i + 1;
    let blankRun = 0;
    while (j < lines.length && opts.length < 6) {
      const rawLine = lines[j];
      if (!rawLine.trim()) {
        blankRun += 1;
        if (blankRun > 1 && opts.length >= 2) break;
        j += 1;
        continue;
      }
      blankRun = 0;
      if (matchQuestionHeader(rawLine)) break;
      const optMatch = matchOptionLine(rawLine);
      if (optMatch) {
        const parsed = cleanOptionText(optMatch.body);
        if (parsed.label) {
          opts.push({
            id: `mq${multiQuestions.length}_o${opts.length}`,
            key: optMatch.key || OPTION_KEYS[opts.length] || String(opts.length + 1),
            label: parsed.label,
            description: parsed.description,
            recommended: parsed.recommended || undefined,
          });
        }
        j += 1;
        continue;
      }
      if (opts.length > 0) break;
      j += 1;
    }
    if (opts.length >= 2) {
      multiQuestions.push({
        id: `mq${multiQuestions.length}`,
        title: qTitle,
        multiSelect: MULTI_SELECT_RE.test(qTitle) || undefined,
        options: opts,
      });
      i = j;
    } else {
      i += 1;
    }
  }
  if (multiQuestions.length >= 2) {
    return {
      sourceMessageId,
      sourceKind: "markdown",
      questions: multiQuestions,
    };
  }

  // 2) 单题多方案模式：提取 2~6 条连续选项，要求紧邻前/后存在选择或确认信号
  const blocks: {
    start: number;
    end: number;
    opts: { key?: string; body: string }[];
  }[] = [];
  let cursor = 0;
  while (cursor < lines.length) {
    const first = matchOptionLine(lines[cursor]);
    if (!first) {
      cursor += 1;
      continue;
    }
    // 纯无序列表（无编号/方案前缀且无粗体标题）不单独作为方案列表，除非紧跟确认语
    const collected: { key?: string; body: string }[] = [first];
    let end = cursor + 1;
    while (end < lines.length && collected.length < 6) {
      const trimmed = lines[end].trim();
      if (!trimmed) {
        if (end + 1 < lines.length && matchOptionLine(lines[end + 1])) {
          end += 1;
          continue;
        }
        break;
      }
      const nextOpt = matchOptionLine(lines[end]);
      if (!nextOpt) break;
      collected.push(nextOpt);
      end += 1;
    }
    if (collected.length >= 2 && collected.length <= 6) {
      blocks.push({ start: cursor, end, opts: collected });
    }
    cursor = end;
  }

  for (let bi = blocks.length - 1; bi >= 0; bi -= 1) {
    const block = blocks[bi];
    const beforeLines = lines
      .slice(Math.max(0, block.start - 4), block.start)
      .map((l) => l.trim())
      .filter(Boolean);
    const afterLines = lines
      .slice(block.end, Math.min(lines.length, block.end + 4))
      .map((l) => l.trim())
      .filter(Boolean);
    const contextBefore = beforeLines.join(" ");
    const contextAfter = afterLines.join(" ");
    const combinedContext = `${contextBefore} ${contextAfter}`;
    const hasNearbyIntent =
      CHOICE_INTENT_RE.test(combinedContext) ||
      /[？?]\s*$/.test(beforeLines[beforeLines.length - 1] || "") ||
      /[？?]\s*$/.test(afterLines[afterLines.length - 1] || "");
    if (!hasNearbyIntent) continue;

    // 至少要有编号/字母/方案/粗体结构，防止普通说明性短 bullet 误触发
    const hasStructuredOptions = block.opts.every(
      (o) => Boolean(o.key) || /^\*\*[^*\n]+\*\*/.test(o.body),
    );
    if (!hasStructuredOptions) continue;

    const titleCandidate =
      beforeLines.reverse().find((l) => /[？?]|请选择|请确认|方案|方式|选择/.test(l)) ||
      afterLines.find((l) => /[？?]|请选择|请确认|方案|方式|选择/.test(l)) ||
      "请选择要执行的方案";
    const cleanTitle = titleCandidate
      .replace(/^#{1,4}\s*/, "")
      .replace(/\*\*/g, "")
      .trim();

    const options: AgentHubPromptOption[] = block.opts
      .map((o, idx) => {
        const parsed = cleanOptionText(o.body);
        if (!parsed.label) return null;
        return {
          id: `sq_o${idx}`,
          key: o.key || OPTION_KEYS[idx] || String(idx + 1),
          label: parsed.label,
          description: parsed.description,
          recommended: parsed.recommended || undefined,
        } as AgentHubPromptOption;
      })
      .filter((x): x is AgentHubPromptOption => Boolean(x));

    if (options.length >= 2) {
      return {
        sourceMessageId,
        sourceKind: "markdown",
        questions: [
          {
            id: "sq0",
            title: cleanTitle.length > 96 ? `${cleanTitle.slice(0, 96)}…` : cleanTitle,
            multiSelect: MULTI_SELECT_RE.test(combinedContext) || undefined,
            options,
          },
        ],
      };
    }
  }

  return null;
}

export function extractInteractiveQuestions(input: {
  latestMessage?: Pick<AgentHubMessage, "id" | "role" | "content"> | AgentHubMessage | null;
  runEvents?: Pick<AgentHubEvent, "payload">[];
}): AgentHubInteractivePrompt | null {
  const { latestMessage, runEvents } = input;
  if (!latestMessage || latestMessage.role !== "assistant") return null;
  const fromTool = extractToolQuestions(runEvents, latestMessage.id);
  if (fromTool) return fromTool;
  return extractMarkdownQuestions(latestMessage.content, latestMessage.id);
}

// 序号未变时原生端省略消息正文，只复用解析结果。审批始终取本次实时快照。
export function sidebarConversation(
  { promptSource, ...conversation }: AgentHubConversationListItem,
  previous?: SidebarConversation,
): SidebarConversation {
  const prompt = promptSource
    ? extractInteractiveQuestions({
        latestMessage: { ...promptSource, role: "assistant" },
        runEvents: promptSource.toolPayloads.map((payload) => ({ payload })),
      })
    : previous?.nextSeq === conversation.nextSeq ? previous.prompt : null;
  return { ...conversation, prompt };
}

export function conversationAttention(
  { pendingPermission, status, prompt }: Pick<SidebarConversation, "pendingPermission" | "status" | "prompt">,
  dismissed: Record<string, boolean>,
  queued: boolean,
) {
  if (pendingPermission) {
    return Array.isArray(pendingPermission.detail?.questions) ? "待确认" : "待审批";
  }
  if (status === "awaiting_plan_approval") return "待确认";
  if (queued || status === "planning" || status === "implementing") return null;
  return prompt && !dismissed[prompt.sourceMessageId] ? "待确认" : null;
}

export function formatInteractivePromptReply(
  prompt: AgentHubInteractivePrompt,
  selections: Record<string, string[]>,
  customInputs: Record<string, string>,
): string {
  const formatOne = (q: AgentHubPromptQuestion): string[] => {
    const pickedIds = selections[q.id] || [];
    const labels = pickedIds
      .map((id) => q.options.find((opt) => opt.id === id))
      .filter((opt): opt is AgentHubPromptOption => Boolean(opt))
      .map((opt) => (opt.key ? `${opt.key}. ${opt.label}` : opt.label));
    const custom = (customInputs[q.id] || "").trim();
    if (custom) {
      labels.push(labels.length > 0 ? `补充说明：${custom}` : custom);
    }
    return labels;
  };

  if (prompt.questions.length === 1) {
    const q = prompt.questions[0];
    const items = formatOne(q);
    if (items.length === 0) return "";
    const pickedIds = selections[q.id] || [];
    const custom = (customInputs[q.id] || "").trim();
    if (pickedIds.length === 0 && custom) {
      return custom;
    }
    if (q.multiSelect || pickedIds.length > 1) {
      return `我选择以下几项：\n${items.map((item) => `- ${item}`).join("\n")}`;
    }
    const primary = items[0];
    if (custom && items.length > 1) {
      return `我选择：${primary}（${items[1]}）`;
    }
    return `我选择：${primary}`;
  }

  const lines: string[] = [];
  for (let i = 0; i < prompt.questions.length; i += 1) {
    const q = prompt.questions[i];
    const items = formatOne(q);
    if (items.length === 0) continue;
    lines.push(`${i + 1}. ${q.title}：${items.join("；")}`);
  }
  if (lines.length === 0) return "";
  return `我的选择如下：\n${lines.join("\n")}`;
}
