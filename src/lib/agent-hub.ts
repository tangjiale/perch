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

export interface AgentHubGitSnapshot {
  isGit: boolean;
  branch?: string | null;
  head?: string | null;
  statusShort: string;
  diffStat: string;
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
  "glm_coding_plan",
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
): number | null {
  if (!usage || typeof usage !== "object") return null;
  const total = readPositiveNumber(usage, ["totalTokens", "total_tokens"]);
  if (total) return Math.round(total);

  const input =
    readPositiveNumber(usage, ["inputTokens", "input_tokens"]) ?? 0;
  const cached =
    readPositiveNumber(usage, [
      "cachedInputTokens",
      "cached_input_tokens",
      "cache_read_input_tokens",
      "cachedReadTokens",
    ]) ?? 0;
  const cacheCreate =
    readPositiveNumber(usage, [
      "cache_creation_input_tokens",
      "cacheCreationTokens",
    ]) ?? 0;
  const output =
    readPositiveNumber(usage, ["outputTokens", "output_tokens"]) ?? 0;

  const sum = input + cached + cacheCreate + output;
  return sum > 0 ? Math.round(sum) : null;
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
    const tokens = extractRunContextTokens(run.usage);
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
  const draftTokens = estimateTextTokens(draftInput.trim());

  let usedTokens = 0;
  let isEstimatedFromRun = false;
  let sourceNote = "根据当前会话内容估算";

  if (latestRun && latestRunTokens !== null) {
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
  glm_coding_plan: "GLM Coding Plan",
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
  const isExplicitHandoff = currentRun?.handoff?.mode === "handoff";

  if (!isPlanToExec && !isConnChanged && !isModelChanged && !isExplicitHandoff) {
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

  const hasPlan = Boolean(currentRun?.handoff?.hasAcceptedPlan);
  const planVer =
    typeof currentRun?.handoff?.acceptedPlanVersion === "number"
      ? currentRun.handoff.acceptedPlanVersion
      : 0;

  let reason = "跨模型接力 · 已同步上下文";
  if (isPlanToExec) {
    reason = hasPlan && planVer > 0 ? `协作实现 · 已附带批准方案 v${planVer}` : "协作实现";
  } else if (!isConnChanged && !isModelChanged && isExplicitHandoff) {
    reason = "重新同步上下文接力";
  }

  return {
    fromAgentType,
    fromLabel,
    toAgentType,
    toLabel,
    reason,
  };
}
