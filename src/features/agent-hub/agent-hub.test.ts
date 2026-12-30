import { describe, expect, it } from "vitest";
import {
  PICKER_AGENT_ORDER,
  USAGE_AUTO_REFRESH_OPTIONS,
  aggregateRunToolSteps,
  buildInterleavedRunBlocks,
  buildSubagentGroupInfo,
  buildToolGroupSummary,
  classifyMarkdownImageSrc,
  classifyToolStep,
  computeConversationContextUsage,
  computeFallbackConversationTokenStats,
  conversationAttention,
  detectMessageHandoff,
  enqueueQueuedMessage,
  extractFolderName,
  extractInteractiveQuestions,
  extractLatestThinkingHeadline,
  extractQueuedMessage,
  extractToolDetailPreview,
  filterModels,
  formatCompactTokens,
  formatDisplayPercent,
  formatEffortLabel,
  formatEffortTooltip,
  formatFileSize,
  formatInteractivePromptReply,
  formatMessageTimestamp,
  formatRelativeObservedAt,
  formatReplyTokenSummary,
  formatResetCountdown,
  formatUsagePrimary,
  formatUsageStatusText,
  formatUserInputTokenSummary,
  formatWorkDuration,
  isConnectionReadyForUsageBar,
  moveQueuedMessageUp,
  normalizeProjectFolders,
  removeQueuedMessage,
  resolveAgentCompactionRule,
  resolveDefaultExecModelSelection,
  resolveDefaultModelSelection,
  resolveModelContextWindow,
  resolvePickerSliderModel,
  shiftQueuedMessage,
  sidebarConversation,
  sortPinnedItems,
  sortUsageSnapshots,
  type AgentHubConnection,
  type AgentHubConversationListItem,
  type AgentHubEvent,
  type AgentHubMessage,
  type AgentHubModel,
  type AgentHubQueuedMessage,
  type AgentHubRun,
  type AgentHubUsageSnapshot,
} from "../../lib/agent-hub";

import {
  buildCodexDiffRows,
  buildGitFileTree,
  collectGitDirPaths,
  parseUnifiedDiff,
} from "./GitChangesPanel";

describe("Agent Hub 跨会话提醒", () => {
  const row: AgentHubConversationListItem = {
    id: "c1", projectId: "p1", workspacePath: "/tmp/demo", title: "开发",
    status: "ready", mode: "direct", permissionMode: "default", objective: "",
    pinnedConstraints: [], acceptedPlanVersion: 0, activeFastMode: false,
    nextSeq: 3, revision: 1, archived: false, createdAt: 1, updatedAt: 2,
    pendingPermission: null,
    promptSource: {
      id: "m1", content: "请选择哪种方案？\nA. 桌面端\nB. 移动端", toolPayloads: [],
    },
  };

  it("同一消息只复用选项，审批和解决以各自会话的快照为准", () => {
    const first = sidebarConversation(row);
    const pending = { runId: "r2", requestId: "r2:1", title: "执行命令", detail: {} };
    const other = { ...row, id: "c2", status: "implementing", promptSource: null };
    const second = sidebarConversation({ ...other, pendingPermission: pending });
    expect(conversationAttention(second, {}, true)).toBe("待审批");
    expect(conversationAttention(sidebarConversation(other, second), {}, false)).toBeNull();
    expect(conversationAttention(first, {}, false)).toBe("待确认");
    const cached = sidebarConversation({ ...row, promptSource: null }, first);
    expect(cached.prompt).toBe(first.prompt);
    expect(conversationAttention(cached, { m1: true }, false)).toBeNull();
    expect(conversationAttention(cached, {}, true)).toBeNull();
    const replied = sidebarConversation({ ...row, nextSeq: 4, promptSource: null }, cached);
    expect(conversationAttention(replied, {}, false)).toBeNull();
  });

  it("原生提问、工具选项和方案确认分别显示，普通回复不显示", () => {
    const questions = [{ question: "选哪个？", options: ["甲", "乙"] }];
    const tool = sidebarConversation({
      ...row,
      promptSource: { id: "m2", content: "收到", toolPayloads: [{ name: "question", detail: { questions } }] },
    });
    expect(tool.prompt?.sourceKind).toBe("tool");
    expect(conversationAttention(tool, { m1: true }, false)).toBe("待确认");
    const normal = sidebarConversation({
      ...row, promptSource: { id: "m3", content: "处理完成", toolPayloads: [] },
    });
    expect(conversationAttention(normal, {}, false)).toBeNull();
    expect(conversationAttention({ ...normal, status: "awaiting_plan_approval" }, {}, false)).toBe("待确认");
    const pendingPermission = { runId: "r", requestId: "r:1", title: "提问", detail: { questions } };
    expect(conversationAttention({ ...normal, pendingPermission }, {}, false)).toBe("待确认");
  });
});

describe("agent-hub helpers", () => {
  const models: AgentHubModel[] = [
    {
      id: "gpt-6.3-astra",
      displayName: "GPT-6.3-Astra",
      connectionId: "codex",
      agentType: "codex",
      providerLabel: "Codex",
      effortLevels: ["low", "medium", "high"],
      supportsFast: false,
      isDefault: true,
      source: "codex app-server",
    },
    {
      id: "grok-4.7-build-fast",
      displayName: "grok-4.7-build-fast",
      connectionId: "grok",
      agentType: "grok",
      providerLabel: "Grok",
      effortLevels: ["low", "medium", "high"],
      supportsFast: true,
      isDefault: false,
      source: "grok models",
    },
    {
      id: "glm-5",
      displayName: "GLM Coding Plan（经 claude）",
      connectionId: "glm_coding_plan",
      agentType: "glm_coding_plan",
      providerLabel: "GLM Coding Plan",
      effortLevels: ["low", "medium", "high"],
      supportsFast: false,
      isDefault: false,
      source: "subscription-alias",
    },
  ];

  it("按智能体分类过滤，输入关键词时跨智能体全局搜索", () => {
    expect(filterModels(models, "codex", "").map((m) => m.id)).toEqual([
      "gpt-6.3-astra",
    ]);
    expect(filterModels(models, "codex", "grok").map((m) => m.id)).toEqual([
      "grok-4.7-build-fast",
    ]);
    expect(filterModels(models, "codex", "glm").map((m) => m.id)).toEqual([
      "glm-5",
    ]);
  });

  it("正确格式化最紧张窗口、积分、MCP 额度、余额，未知不显示为 0%", () => {
    const base: Omit<AgentHubUsageSnapshot, "id" | "metricKind" | "windowKey" | "windowLabel" | "value" | "unit" | "direction" | "status"> = {
      connectionId: "codex",
      accountKey: "default",
      sourceKind: "codex app-server",
      confidence: "official",
      observedAt: 1,
    };

    expect(formatUsagePrimary([]).text).toBe("--");
    expect(
      formatUsagePrimary([
        {
          ...base,
          id: "u1",
          metricKind: "quota_used_percent",
          windowKey: "primary",
          windowLabel: "5h",
          value: null,
          unit: "%",
          direction: "used",
          status: "unavailable",
        },
      ]).text,
    ).toBe("--");

    const codex = formatUsagePrimary([
      {
        ...base,
        id: "c1",
        metricKind: "quota_used_percent",
        windowKey: "primary",
        windowLabel: "5h",
        value: 100,
        unit: "%",
        direction: "used",
        status: "fresh",
      },
      {
        ...base,
        id: "c2",
        metricKind: "quota_used_percent",
        windowKey: "secondary",
        windowLabel: "每周",
        value: 16,
        unit: "%",
        direction: "used",
        status: "fresh",
      },
      {
        ...base,
        id: "c3",
        metricKind: "credits",
        windowKey: "balance",
        windowLabel: "积分",
        value: 970.5,
        unit: "积分",
        direction: "remaining",
        status: "fresh",
      },
    ]);
    expect(codex.text).toBe("100%");
    expect(codex.secondary).toBe("970 积分");

    const glm = formatUsagePrimary([
      {
        ...base,
        id: "g1",
        connectionId: "glm_coding_plan",
        metricKind: "mcp_quota_percent",
        windowKey: "5h",
        windowLabel: "5h / MCP",
        value: 13,
        unit: "%",
        direction: "used",
        status: "fresh",
      },
    ]);
    expect(glm.text).toBe("13%");
    expect(glm.secondary).toBe("MCP");

    const ds = formatUsagePrimary([
      {
        ...base,
        id: "d1",
        connectionId: "deepseek_api",
        metricKind: "balance",
        windowKey: "CNY",
        windowLabel: "余额",
        value: 78.34,
        unit: "¥",
        direction: "remaining",
        status: "fresh",
      },
    ]);
    expect(ds.text).toBe("¥78.34");
  });

  it("格式化重置倒计时", () => {
    const now = Date.parse("2026-12-28T06:00:00Z");
    expect(formatResetCountdown("2026-12-28T06:53:00Z", now)).toBe("53分钟");
    expect(formatResetCountdown("2026-12-30T10:00:00Z", now)).toBe("2天 4小时");
    expect(formatResetCountdown(null, now)).toBe("");
  });

  it("Antigravity 窗口优先展示 Gemini，区分 auth_required 状态文案", () => {
    const base = {
      connectionId: "antigravity",
      accountKey: "default",
      metricKind: "quota_used_percent",
      value: 10,
      unit: "%",
      direction: "used",
      sourceKind: "agy usage",
      confidence: "official",
      status: "fresh",
      observedAt: 1,
    };
    const sorted = sortUsageSnapshots([
      { ...base, id: "1", windowKey: "3p-5h", windowLabel: "Claude/GPT 5h" },
      { ...base, id: "2", windowKey: "gemini-weekly", windowLabel: "Gemini 周" },
      { ...base, id: "3", windowKey: "gemini-5h", windowLabel: "Gemini 5h" },
      { ...base, id: "4", windowKey: "monthly", windowLabel: "每月" },
      { ...base, id: "5", windowKey: "secondary", windowLabel: "每周" },
      { ...base, id: "6", windowKey: "primary", windowLabel: "5h" },
      { ...base, id: "7", windowKey: "mcp", windowLabel: "MCP" },
    ]);
    expect(sorted.map((s) => s.windowKey)).toEqual([
      "gemini-5h",
      "gemini-weekly",
      "primary",
      "secondary",
      "monthly",
      "mcp",
      "3p-5h",
    ]);
    expect(formatUsageStatusText("auth_required", "deepseek_api")).toBe("需配置 Key");
    expect(formatUsageStatusText("auth_required", "opencode_go")).toBe("需配置 Key");
    expect(formatUsageStatusText("error", "glm_coding_plan")).toBe("查询失败");
    expect(formatUsageStatusText("unavailable", "grok")).toBe("不可用");
  });

  it("过滤未连接或无有效用量的 agent，并格式化相对时间与已用/剩余比例", () => {
    const connBase: AgentHubConnection = {
      id: "codex",
      kind: "executor",
      agentType: "codex",
      displayName: "Codex",
      resolvedPath: "/opt/homebrew/bin/codex",
      capabilities: {
        structuredEvents: true,
        sessionResume: true,
        modelList: true,
        modelSwitch: true,
        effort: true,
        effortLevels: [],
        fastMode: false,
        permissionCallback: false,
        readonly: false,
        cancelAndDrain: true,
        account: true,
        quota: true,
        tokenUsage: true,
        toolEvents: true,
      },
      config: {},
      enabled: true,
      visibleInBar: true,
      hasSecret: false,
      sortOrder: 1,
      updatedAt: 1,
    };
    const snapBase: AgentHubUsageSnapshot = {
      id: "s1",
      connectionId: "codex",
      accountKey: "default",
      metricKind: "quota_used_percent",
      windowKey: "primary",
      windowLabel: "5h",
      value: 20,
      unit: "%",
      direction: "used",
      sourceKind: "test",
      confidence: "official",
      status: "fresh",
      observedAt: 1,
    };

    expect(isConnectionReadyForUsageBar(connBase, [snapBase])).toBe(true);
    expect(
      isConnectionReadyForUsageBar({ ...connBase, resolvedPath: null }, [snapBase]),
    ).toBe(false);
    expect(
      isConnectionReadyForUsageBar(
        { ...connBase, id: "grok", agentType: "grok" },
        [{ ...snapBase, value: null, status: "unavailable" }],
      ),
    ).toBe(false);
    expect(
      isConnectionReadyForUsageBar(
        { ...connBase, id: "opencode_go", kind: "usage_only", resolvedPath: null },
        [{ ...snapBase, value: null, status: "auth_required" }],
      ),
    ).toBe(false);
    expect(
      isConnectionReadyForUsageBar(
        { ...connBase, id: "opencode_go", kind: "usage_only", resolvedPath: null },
        [snapBase],
      ),
    ).toBe(true);

    const now = Date.parse("2026-12-28T08:00:00Z");
    expect(formatRelativeObservedAt(now - 20_000, now)).toBe("刚刚");
    expect(formatRelativeObservedAt(now - 5 * 60_000, now)).toBe("5分钟前");
    expect(formatRelativeObservedAt(now - 2 * 3_600_000, now)).toBe("2小时前");

    expect(formatDisplayPercent(16, "used")).toBe(16);
    expect(formatDisplayPercent(16, "remaining")).toBe(84);
    expect(formatDisplayPercent(120, "remaining")).toBe(0);
  });

  it("准确映射各 Agent 原生思考档位中文名与悬停提示", () => {
    expect(formatEffortLabel("minimal")).toBe("极低");
    expect(formatEffortLabel("xhigh")).toBe("极高");
    expect(formatEffortLabel("max")).toBe("最大");
    expect(formatEffortLabel("ultra")).toBe("超高");
    expect(formatEffortLabel("persistent")).toBe("持续");
    expect(formatEffortTooltip("persistent")).toBe("持续 (Persistent)");
    expect(formatEffortTooltip("xhigh")).toBe("极高 (Extra High)");
    expect(formatEffortLabel("custom-level")).toBe("custom-level");
  });

  it("格式化附件大小", () => {
    expect(formatFileSize(512)).toBe("512 B");
    expect(formatFileSize(2048)).toBe("2 KB");
    expect(formatFileSize(2 * 1024 * 1024 + 512 * 1024)).toBe("2.5 MB");
  });

  it("切换左侧智能体标签时滑块跟随展示目标 Agent 的原生思考档位", () => {
    const list: AgentHubModel[] = [
      {
        id: "gpt-6.3-astra",
        displayName: "GPT-6.3-Astra",
        connectionId: "codex",
        agentType: "codex",
        providerLabel: "Codex",
        effortLevels: ["low", "medium", "high", "xhigh", "max", "ultra", "persistent"],
        supportsFast: false,
        isDefault: true,
        source: "codex",
      },
      {
        id: "glm-5",
        displayName: "GLM-5",
        connectionId: "glm_coding_plan",
        agentType: "glm_coding_plan",
        providerLabel: "GLM Coding Plan",
        effortLevels: ["low", "medium", "high"],
        supportsFast: false,
        isDefault: true,
        source: "glm",
      },
      {
        id: "openai/gpt-5.4",
        displayName: "openai/gpt-5.4",
        connectionId: "opencode",
        agentType: "opencode",
        providerLabel: "OpenCode",
        effortLevels: [],
        supportsFast: false,
        isDefault: true,
        source: "opencode",
      },
    ];
    // 当前选中的是 GLM（3 档），切到左侧 Codex 应显示 Codex 的 7 档
    const onCodex = resolvePickerSliderModel(list, "codex", "glm_coding_plan", "glm-5", "");
    expect(onCodex?.id).toBe("gpt-6.3-astra");
    expect(onCodex?.effortLevels).toHaveLength(7);

    // 切到 OpenCode 应返回无档位模型
    const onOpenCode = resolvePickerSliderModel(list, "opencode", "glm_coding_plan", "glm-5", "");
    expect(onOpenCode?.id).toBe("openai/gpt-5.4");
    expect(onOpenCode?.effortLevels).toEqual([]);
  });

  it("格式化 token 与解析各模型上下文窗口", () => {
    expect(formatCompactTokens(0)).toBe("0");
    expect(formatCompactTokens(842)).toBe("842");
    expect(formatCompactTokens(256_000)).toBe("256k");
    expect(formatCompactTokens(298_420)).toBe("298.4k");
    expect(formatCompactTokens(1_000_000)).toBe("1M");
    expect(formatCompactTokens(1_250_000)).toBe("1.3M");

    expect(resolveModelContextWindow("gpt-6.2-sol", "codex")).toBe(1_000_000);
    expect(resolveModelContextWindow("gemini-2.5-pro", "antigravity")).toBe(1_000_000);
    expect(resolveModelContextWindow("claude-opus-4-6", "claude")).toBe(1_000_000);
    expect(resolveModelContextWindow("claude-sonnet-4", "claude")).toBe(200_000);
    expect(resolveModelContextWindow("grok-4.7-build-fast", "grok")).toBe(256_000);
    expect(resolveModelContextWindow("deepseek-flash", "dsh")).toBe(128_000);
    expect(resolveModelContextWindow("glm-5", "glm_coding_plan")).toBe(128_000);
    expect(
      resolveModelContextWindow("glm-5", "glm_coding_plan", {
        context_window: 200_000,
      }),
    ).toBe(200_000);
  });

  it("基于最近运行 usage 或会话内容估算上下文占用", () => {
    const runWithUsage: AgentHubRun = {
      id: "r1",
      conversationId: "c1",
      connectionId: "codex",
      agentType: "codex",
      dispatchKey: "d1",
      stage: "execute",
      status: "completed",
      fastMode: false,
      usage: {
        input_tokens: 200_000,
        cached_input_tokens: 80_000,
        output_tokens: 18_400,
      },
      startedAt: 1000,
      endedAt: 2000,
    };
    const msgAfterRun: AgentHubMessage = {
      id: "m2",
      conversationId: "c1",
      seq: 2,
      role: "user",
      content: "继续优化",
      messageKind: "text",
      metadata: {},
      createdAt: 3000,
    };
    const msgSameRun: AgentHubMessage = {
      id: "m1",
      conversationId: "c1",
      seq: 1,
      role: "assistant",
      runId: "r1",
      content: "a".repeat(1000),
      messageKind: "text",
      metadata: {},
      createdAt: 2500,
    };

    const fromRun = computeConversationContextUsage({
      runs: [runWithUsage],
      messages: [msgSameRun, msgAfterRun],
      draftInput: "",
      modelId: "gpt-6.2-sol",
      agentType: "codex",
    });
    expect(fromRun.isEstimatedFromRun).toBe(true);
    expect(fromRun.sourceNote).toBe("根据上一次响应的估算值");
    expect(fromRun.maxTokens).toBe(1_000_000);
    // Codex 口径：input_tokens(200000) 已包含 cached_input_tokens(80000)
    // 200000 + 18400 + 3 (ceil(4 * 0.7)) = 218403
    expect(fromRun.usedTokens).toBe(218_403);
    expect(fromRun.percent).toBe(22);
    expect(fromRun.usedText).toBe("218.4k");
    expect(fromRun.maxText).toBe("1M");

    const fromDraft = computeConversationContextUsage({
      runs: [],
      messages: [
        {
          id: "m0",
          conversationId: "c1",
          seq: 1,
          role: "user",
          content: "你好世界",
          messageKind: "text",
          metadata: {},
          createdAt: 100,
        },
      ],
      constraints: [
        { id: "k1", text: "保持简洁", createdAt: 50 },
      ],
      acceptedPlanMd: "# Plan",
      draftInput: "hello",
      modelId: "deepseek-flash",
      agentType: "dsh",
    });
    expect(fromDraft.isEstimatedFromRun).toBe(false);
    expect(fromDraft.sourceNote).toBe("根据当前会话内容估算");
    expect(fromDraft.maxTokens).toBe(128_000);
    expect(fromDraft.usedTokens).toBeGreaterThan(0);
    expect(fromDraft.percent).toBe(0);
  });

  it("规范化多文件夹列表并提取目录名", () => {
    expect(
      normalizeProjectFolders([
        " /Users/dev/app ",
        "",
        "/Users/dev/shared",
        "/Users/dev/app",
        "   ",
      ]),
    ).toEqual(["/Users/dev/app", "/Users/dev/shared"]);

    expect(extractFolderName("/Users/dev/self-workbench/")).toBe("self-workbench");
    expect(extractFolderName("C:\\Code\\demo\\")).toBe("demo");
    expect(extractFolderName("  ")).toBe("");
  });

  it("按置顶状态与置顶时间排序，未置顶保持按更新时间倒序", () => {
    const sorted = sortPinnedItems([
      { id: "a", pinned: false, pinnedAt: null, updatedAt: 300 },
      { id: "b", pinned: true, pinnedAt: 100, updatedAt: 100 },
      { id: "c", pinned: false, pinnedAt: null, updatedAt: 500 },
      { id: "d", pinned: true, pinnedAt: 250, updatedAt: 50 },
    ]);
    expect(sorted.map((x) => x.id)).toEqual(["d", "b", "c", "a"]);
  });

  it("优先使用设置的默认模型，失效或未配置时回退至主执行器默认模型", () => {
    expect(USAGE_AUTO_REFRESH_OPTIONS[0].label).toBe("每 15 分钟（推荐）");
    expect(
      USAGE_AUTO_REFRESH_OPTIONS.some((o) => o.label.includes("Orca")),
    ).toBe(false);

    // 未配置时优先 Codex 而非 GLM-5
    const autoPick = resolveDefaultModelSelection([models[2], models[0]]);
    expect(autoPick.connectionId).toBe("codex");
    expect(autoPick.modelId).toBe("gpt-6.3-astra");
    expect(autoPick.effort).toBe("medium");

    // 已配置有效默认模型时按设置生效
    const customPick = resolveDefaultModelSelection(models, {
      showInGlobalStatusbar: false,
      autoRefreshMinutes: 15,
      defaultConnectionId: "grok",
      defaultModelId: "grok-4.7-build-fast",
      defaultEffort: "high",
      defaultFastMode: true,
    });
    expect(customPick).toEqual({
      connectionId: "grok",
      modelId: "grok-4.7-build-fast",
      effort: "high",
      fastMode: true,
    });

    // 配置的模型已不可用时自动回退至 Codex
    const fallbackPick = resolveDefaultModelSelection(models, {
      showInGlobalStatusbar: false,
      autoRefreshMinutes: 15,
      defaultConnectionId: "glm_coding_plan",
      defaultModelId: "missing-model",
      defaultEffort: "low",
      defaultFastMode: true,
    });
    expect(fallbackPick.connectionId).toBe("codex");
    expect(fallbackPick.modelId).toBe("gpt-6.3-astra");
    expect(fallbackPick.fastMode).toBe(false);

    // 未指定默认执行模型时跟随默认模型
    const execFallback = resolveDefaultExecModelSelection(models, {
      showInGlobalStatusbar: false,
      autoRefreshMinutes: 15,
      defaultConnectionId: "grok",
      defaultModelId: "grok-4.7-build-fast",
      defaultEffort: "high",
      defaultFastMode: false,
    });
    expect(execFallback.connectionId).toBe("grok");
    expect(execFallback.modelId).toBe("grok-4.7-build-fast");

    // 独立指定默认执行模型时生效
    const execCustom = resolveDefaultExecModelSelection(models, {
      showInGlobalStatusbar: false,
      autoRefreshMinutes: 15,
      defaultConnectionId: "codex",
      defaultModelId: "gpt-6.3-astra",
      defaultExecConnectionId: "glm_coding_plan",
      defaultExecModelId: "glm-5",
      defaultExecEffort: "high",
      defaultExecFastMode: true,
    });
    expect(execCustom).toEqual({
      connectionId: "glm_coding_plan",
      modelId: "glm-5",
      effort: "high",
      fastMode: false,
    });
  });

  it("格式化工作耗时、消息时间并识别跨模型/协作交接提示", () => {
    expect(formatWorkDuration(0)).toBe("");
    expect(formatWorkDuration(450)).toBe("不到 1 秒");
    expect(formatWorkDuration(28_400)).toBe("28 秒");
    expect(formatWorkDuration(120_000)).toBe("2 分钟");
    expect(formatWorkDuration(223_000)).toBe("3 分 43 秒");

    const now = new Date(2026, 11, 28, 20, 30).getTime();
    const sameYear = new Date(2026, 11, 19, 10, 42).getTime();
    expect(formatMessageTimestamp(sameYear, now)).toBe("12月19日 10:42");

    const displayMap = new Map<string, string>([
      ["glm_coding_plan::glm-5", "GLM-5"],
      ["codex::gpt-6.3-astra", "GPT-6.3-Astra"],
    ]);

    const prevRun: AgentHubRun = {
      id: "r1",
      conversationId: "c1",
      connectionId: "glm_coding_plan",
      agentType: "glm_coding_plan",
      dispatchKey: "k1",
      stage: "planning",
      status: "succeeded",
      requestedModel: "glm-5",
      fastMode: false,
      startedAt: 1000,
      endedAt: 2000,
    };
    const nextRun: AgentHubRun = {
      id: "r2",
      conversationId: "c1",
      connectionId: "codex",
      agentType: "codex",
      dispatchKey: "k2",
      stage: "implementing",
      status: "succeeded",
      requestedModel: "gpt-6.3-astra",
      fastMode: false,
      handoff: { hasAcceptedPlan: true, acceptedPlanVersion: 2 },
      startedAt: 3000,
      endedAt: 15000,
    };

    const notice = detectMessageHandoff({
      currentRun: nextRun,
      prevRun,
      currentMsg: {
        connectionId: "codex",
        agentType: "codex",
        messageKind: "text",
        metadata: { stage: "implementing", model: "gpt-6.3-astra" },
      },
      prevAssistantMsg: {
        connectionId: "glm_coding_plan",
        agentType: "glm_coding_plan",
        messageKind: "plan",
        metadata: { stage: "planning", model: "glm-5" },
      },
      modelDisplayMap: displayMap,
    });
    expect(notice).toEqual({
      fromAgentType: "glm_coding_plan",
      fromLabel: "GLM-5",
      toAgentType: "codex",
      toLabel: "GPT-6.3-Astra",
      reason: "协作实现 · 已附带批准方案 v2",
    });

    // 同模型正常续接不应误报交接
    const sameModelNotice = detectMessageHandoff({
      currentRun: { ...prevRun, id: "r3", stage: "implementing" },
      prevRun: { ...prevRun, stage: "implementing" },
      currentMsg: {
        connectionId: "glm_coding_plan",
        agentType: "glm_coding_plan",
        messageKind: "text",
        metadata: { model: "glm-5" },
      },
      prevAssistantMsg: {
        connectionId: "glm_coding_plan",
        agentType: "glm_coding_plan",
        messageKind: "text",
        metadata: { model: "glm-5" },
      },
      modelDisplayMap: displayMap,
    });
    expect(sameModelNotice).toBeNull();

    // 同模型「规划 -> 协作实现」与显式 handoff 模式也不应显示「从 A 交接至 A」
    const sameModelPlanToExec = detectMessageHandoff({
      currentRun: {
        ...nextRun,
        id: "r4",
        connectionId: "codex",
        agentType: "codex",
        stage: "implementing",
        requestedModel: "gpt-6.3-astra",
        handoff: { mode: "handoff", hasAcceptedPlan: true, acceptedPlanVersion: 3 },
      },
      prevRun: {
        ...prevRun,
        connectionId: "codex",
        agentType: "codex",
        stage: "planning",
        requestedModel: "gpt-6.3-astra",
      },
      currentMsg: {
        connectionId: "codex",
        agentType: "codex",
        messageKind: "text",
        metadata: { stage: "implementing", model: "gpt-6.3-astra" },
      },
      prevAssistantMsg: {
        connectionId: "codex",
        agentType: "codex",
        messageKind: "plan",
        metadata: { stage: "planning", model: "gpt-6.3-astra" },
      },
      modelDisplayMap: displayMap,
    });
    expect(sameModelPlanToExec).toBeNull();

    const sameModelExplicitHandoff = detectMessageHandoff({
      currentRun: {
        ...nextRun,
        id: "r5",
        connectionId: "codex",
        agentType: "codex",
        stage: "implementing",
        requestedModel: "gpt-6.3-astra",
        handoff: { mode: "handoff" },
      },
      prevRun: {
        ...prevRun,
        connectionId: "codex",
        agentType: "codex",
        stage: "implementing",
        requestedModel: "gpt-6.3-astra",
      },
      currentMsg: {
        connectionId: "codex",
        agentType: "codex",
        messageKind: "text",
        metadata: { model: "gpt-6.3-astra" },
      },
      prevAssistantMsg: {
        connectionId: "codex",
        agentType: "codex",
        messageKind: "text",
        metadata: { model: "gpt-6.3-astra" },
      },
      modelDisplayMap: displayMap,
    });
    expect(sameModelExplicitHandoff).toBeNull();
  });

  it("aggregateRunToolSteps 按 toolId 合并开始/更新/完成并保留最佳名称与耗时", () => {
    const events: AgentHubEvent[] = [
      {
        id: "e1",
        conversationId: "c1",
        runId: "r1",
        seq: 1,
        eventType: "tool.started",
        payload: { toolId: "tu-1", name: "执行命令", detail: { id: "tu-1" } },
        createdAt: 1000,
      },
      {
        id: "e2",
        conversationId: "c1",
        runId: "r1",
        seq: 0,
        eventType: "tool.updated",
        payload: {
          toolId: "tu-1",
          name: "执行命令: git status --short",
          detail: { id: "tu-1", command: "git status --short" },
        },
        createdAt: 2000,
      },
      {
        id: "e3",
        conversationId: "c1",
        runId: "r1",
        seq: 2,
        eventType: "tool.completed",
        payload: {
          toolId: "tu-1",
          name: "执行命令: git status --short",
          detail: { id: "tu-1", command: "git status --short", aggregated_output: "M a.ts" },
        },
        createdAt: 5000,
      },
      {
        id: "e4",
        conversationId: "c1",
        runId: "r1",
        seq: 3,
        eventType: "tool.failed",
        payload: { toolId: "tu-2", name: "读取文件: missing.ts", detail: { error: "not found" } },
        createdAt: 6000,
      },
    ];
    const steps = aggregateRunToolSteps(events);
    expect(steps).toHaveLength(2);
    expect(steps[0]).toMatchObject({
      id: "tu-1",
      name: "执行命令: git status --short",
      phase: "completed",
      startedAt: 1000,
      endedAt: 5000,
    });
    expect(extractToolDetailPreview(steps[0].detail)).toContain("$ git status --short");
    expect(extractToolDetailPreview(steps[0].detail)).toContain("M a.ts");
    expect(steps[1]).toMatchObject({
      id: "tu-2",
      name: "读取文件: missing.ts",
      phase: "failed",
    });
  });

  it("extractLatestThinkingHeadline 提取最新标题或末行摘要", () => {
    expect(extractLatestThinkingHeadline("先阅读\n\n**Inspecting stream parser**\n细节")).toBe(
      "Inspecting stream parser",
    );
    expect(extractLatestThinkingHeadline("正在核对队列状态机")).toBe("正在核对队列状态机");
    expect(extractLatestThinkingHeadline("   ")).toBeNull();
  });

  it("队列辅助函数支持按会话入队、出队、插入抽出与移除", () => {
    const mk = (id: string, conv = "c1"): AgentHubQueuedMessage => ({
      id,
      conversationId: conv,
      content: `msg-${id}`,
      attachments: [],
      mode: "direct",
      permissionMode: "default",
      connectionId: "codex",
      fastMode: false,
      stage: "implementing",
      createdAt: 1,
    });
    let map: Record<string, AgentHubQueuedMessage[]> = {};
    map = enqueueQueuedMessage(map, mk("1"));
    map = enqueueQueuedMessage(map, mk("2"));
    map = enqueueQueuedMessage(map, mk("3"));
    map = enqueueQueuedMessage(map, mk("x", "c2"));

    const extracted = extractQueuedMessage(map, "c1", "2");
    expect(extracted.item?.id).toBe("2");
    expect(extracted.next.c1.map((i) => i.id)).toEqual(["1", "3"]);

    const shifted = shiftQueuedMessage(extracted.next, "c1");
    expect(shifted.item?.id).toBe("1");
    expect(shifted.next.c1.map((i) => i.id)).toEqual(["3"]);

    const removed = removeQueuedMessage(shifted.next, "c1", "3");
    expect(removed.c1).toBeUndefined();
    expect(removed.c2.map((i) => i.id)).toEqual(["x"]);

    const moved = moveQueuedMessageUp(
      enqueueQueuedMessage(enqueueQueuedMessage({}, mk("a")), mk("b")),
      "c1",
      "b",
    );
    expect(moved.c1.map((i) => i.id)).toEqual(["b", "a"]);
  });

  it("extractInteractiveQuestions 支持原生工具载荷与 Markdown 方案/连续多题解析", () => {
    const baseMsg: AgentHubMessage = {
      id: "m-1",
      conversationId: "c1",
      seq: 2,
      role: "assistant",
      content: "已完成检查。",
      messageKind: "text",
      metadata: {},
      createdAt: 1000,
    };

    // 1) 原生 AskUserQuestion 工具载荷
    const toolEv: AgentHubEvent = {
      id: "e-ask",
      conversationId: "c1",
      runId: "r-1",
      seq: 1,
      eventType: "tool.started",
      payload: {
        name: "AskUserQuestion",
        detail: {
          name: "AskUserQuestion",
          input: {
            questions: [
              {
                question: "发布方式选择哪一种？",
                options: [
                  { label: "热更新（推荐）", description: "不重启应用" },
                  { label: "完整安装包", description: "重新构建 DMG" },
                ],
              },
              {
                question: "需要包含哪些模块？（可多选）",
                is_multi_select: true,
                options: [
                  { label: "桌面端" },
                  { label: "移动端" },
                ],
              },
            ],
          },
        },
      },
      createdAt: 900,
    };
    const fromTool = extractInteractiveQuestions({
      latestMessage: baseMsg,
      runEvents: [toolEv],
    });
    expect(fromTool?.sourceKind).toBe("tool");
    expect(fromTool?.questions).toHaveLength(2);
    expect(fromTool?.questions[0].options[0]).toMatchObject({
      label: "热更新",
      recommended: true,
      description: "不重启应用",
    });
    expect(fromTool?.questions[1].multiSelect).toBe(true);

    // 2) Markdown 单题多方案
    const singleMd = extractInteractiveQuestions({
      latestMessage: {
        ...baseMsg,
        id: "m-single",
        content: [
          "目前有两种实现方式，请选择哪种方案：",
          "- **方案 A**：保持现有结构，局部微调（推荐）",
          "- **方案 B**：拆分为独立模块，便于后续扩展",
        ].join("\n"),
      },
    });
    expect(singleMd?.sourceKind).toBe("markdown");
    expect(singleMd?.questions).toHaveLength(1);
    expect(singleMd?.questions[0].options).toHaveLength(2);
    expect(singleMd?.questions[0].options[0].recommended).toBe(true);

    // 3) Markdown 连续多题（含单选 + 多选）
    const multiMd = extractInteractiveQuestions({
      latestMessage: {
        ...baseMsg,
        id: "m-multi",
        content: [
          "动手前请确认以下两点：",
          "",
          "1. 弹窗样式采用哪种？",
          "A. 贴合输入框顶部（推荐）",
          "B. 独立居中弹窗",
          "",
          "2. 还要一并处理哪些细节？（可多选）",
          "A. 增大图标间距",
          "B. 支持键盘回车",
        ].join("\n"),
      },
    });
    expect(multiMd?.questions).toHaveLength(2);
    expect(multiMd?.questions[1].multiSelect).toBe(true);

    // 4) 负例：普通完成总结与代码块中的列表不应误识别
    expect(
      extractInteractiveQuestions({
        latestMessage: {
          ...baseMsg,
          id: "m-summary",
          content: "已完成以下修改：\n1. 修复样式问题\n2. 通过单元测试\n3. 更新打包配置",
        },
      }),
    ).toBeNull();
    expect(
      extractInteractiveQuestions({
        latestMessage: {
          ...baseMsg,
          id: "m-code",
          content: "请选择查看示例：\n```md\n1. Foo\n2. Bar\n```",
        },
      }),
    ).toBeNull();
  });

  it("formatInteractivePromptReply 正确格式化单选、多选与多题回复", () => {
    const promptSingle = extractInteractiveQuestions({
      latestMessage: {
        id: "m-f1",
        conversationId: "c1",
        seq: 1,
        role: "assistant",
        content: "请选择哪种方案：\nA. 轻量方案\nB. 完整方案",
        messageKind: "text",
        metadata: {},
        createdAt: 1,
      },
    })!;
    expect(
      formatInteractivePromptReply(promptSingle, { sq0: ["sq_o0"] }, {}),
    ).toBe("我选择：A. 轻量方案");
    expect(
      formatInteractivePromptReply(promptSingle, { sq0: ["sq_o0"] }, { sq0: "先保留兼容" }),
    ).toBe("我选择：A. 轻量方案（补充说明：先保留兼容）");

    const promptMulti = extractInteractiveQuestions({
      latestMessage: {
        id: "m-f2",
        conversationId: "c1",
        seq: 1,
        role: "assistant",
        content: "请确认以下两点：\n1. 方向？\nA. 左\nB. 右\n2. 内容？（可多选）\nA. 文案\nB. 间距",
        messageKind: "text",
        metadata: {},
        createdAt: 1,
      },
    })!;
    expect(
      formatInteractivePromptReply(
        promptMulti,
        { mq0: ["mq0_o0"], mq1: ["mq1_o0", "mq1_o1"] },
        {},
      ),
    ).toBe("我的选择如下：\n1. 方向？：A. 左\n2. 内容？（可多选）：A. 文案；B. 间距");
  });

  it("resolveAgentCompactionRule 与压缩检查点正确回落上下文占比", () => {
    const codexRule = resolveAgentCompactionRule("codex", "gpt-6.3-astra", 1_000_000);
    const claudeRule = resolveAgentCompactionRule("claude", "claude-haiku-4-5", 200_000);
    const agyRule = resolveAgentCompactionRule("antigravity", "gemini-4-pro", 1_000_000);
    const dshRule = resolveAgentCompactionRule("dsh", "deepseek-v4-pro", 128_000);
    expect(codexRule.thresholdPercent).toBe(90);
    expect(claudeRule.thresholdPercent).toBe(83);
    expect(claudeRule.nativeSlashCompact).toBe(true);
    expect(agyRule.thresholdPercent).toBe(50);
    expect(dshRule.thresholdTokens).toBe(102_400);

    const run: AgentHubRun = {
      id: "r1",
      conversationId: "c1",
      connectionId: "codex",
      agentType: "codex",
      dispatchKey: "k1",
      stage: "implementing",
      status: "succeeded",
      fastMode: false,
      usage: { inputTokens: 160_000, outputTokens: 20_000 },
      startedAt: 1000,
      endedAt: 2000,
    };
    const compactionMsg: AgentHubMessage = {
      id: "m-cmp",
      conversationId: "c1",
      seq: 3,
      role: "system",
      connectionId: "codex",
      agentType: "codex",
      content: "压缩摘要",
      messageKind: "compaction",
      metadata: { preTokens: 180_000, postTokens: 2_500 },
      createdAt: 3000,
    };
    const usage = computeConversationContextUsage({
      runs: [run],
      messages: [compactionMsg],
      modelId: "claude-haiku-4-5",
      agentType: "claude",
    });
    expect(usage.usedTokens).toBe(2_500);
    expect(usage.sourceNote).toBe("基于上次压缩摘要估算");
    expect(usage.percent).toBe(1);
    expect(usage.compactionRule.ruleLabel).toBe("Claude Code 原生压缩");
  });

  it("formatReplyTokenSummary 展示实测总 token 与明细，无用量时回退估算", () => {
    const measured = formatReplyTokenSummary({
      runUsage: {
        input_tokens: 1200,
        cache_read_input_tokens: 8000,
        output_tokens: 650,
        totalCostUsd: 0.0123,
      },
      content: "回复正文",
    });
    expect(measured).toMatchObject({
      totalTokens: 9850,
      estimated: false,
      label: "9.8k tokens",
    });
    expect(measured?.tooltip).toContain("输入 9.2k");
    expect(measured?.tooltip).toContain("缓存读取 8k");
    expect(measured?.tooltip).toContain("输出 650");
    expect(measured?.tooltip).toContain("$0.0123");

    const totalOnly = formatReplyTokenSummary({
      messageUsage: { totalTokens: 4200 },
      content: "hi",
    });
    expect(totalOnly).toMatchObject({
      totalTokens: 4200,
      estimated: false,
      label: "4.2k tokens",
    });

    const fallback = formatReplyTokenSummary({
      content: "这是一段用于估算 token 的中文回复",
      thinking: "思考内容",
    });
    expect(fallback?.estimated).toBe(true);
    expect(fallback?.label).toMatch(/^约 \d/);
    expect(fallback?.tooltip).toContain("估算");

    expect(formatReplyTokenSummary({ content: "   " })).toBeNull();
  });

  it("classifyMarkdownImageSrc 安全区分 data 位图、本地路径、远程链接与危险协议", () => {
    expect(
      classifyMarkdownImageSrc("data:image/png;base64,iVBORw0KGgo="),
    ).toEqual({
      kind: "data",
      src: "data:image/png;base64,iVBORw0KGgo=",
    });
    expect(classifyMarkdownImageSrc("file:///tmp/demo.png")).toEqual({
      kind: "local",
      path: "file:///tmp/demo.png",
    });
    expect(classifyMarkdownImageSrc("./docs/shot.webp")).toEqual({
      kind: "local",
      path: "./docs/shot.webp",
    });
    expect(classifyMarkdownImageSrc("https://example.com/a.jpg")).toEqual({
      kind: "remote",
      url: "https://example.com/a.jpg",
    });
    expect(classifyMarkdownImageSrc("data:image/svg+xml;base64,abc")).toEqual({
      kind: "invalid",
    });
    expect(classifyMarkdownImageSrc("javascript:alert(1)")).toEqual({
      kind: "invalid",
    });
  });

  it("formatUserInputTokenSummary 按各 Agent 口径正确展示输入总 token 与缓存 token", () => {
    // Codex: input_tokens 已含 cached_input_tokens，不可重复累加
    const codex = formatUserInputTokenSummary(
      {
        input_tokens: 45_600,
        cached_input_tokens: 42_000,
        output_tokens: 1_200,
      },
      "codex",
    );
    expect(codex).toMatchObject({
      totalInputTokens: 45_600,
      cachedInputTokens: 42_000,
      label: "输入 45.6k · 缓存 42k (92%)",
    });
    expect(codex?.tooltip).toContain("45,600");
    expect(codex?.tooltip).toContain("92%");

    // Claude: input_tokens 不含 cache_read_input_tokens / cache_creation_input_tokens
    const claude = formatUserInputTokenSummary(
      {
        input_tokens: 1_200,
        cache_read_input_tokens: 80_000,
        cache_creation_input_tokens: 3_800,
        output_tokens: 500,
      },
      "claude",
    );
    expect(claude).toMatchObject({
      totalInputTokens: 85_000,
      cachedInputTokens: 80_000,
      label: "输入 85k · 缓存 80k (94%)",
    });
    expect(claude?.tooltip).toContain("缓存写入 3,800");

    // Gemini / ACP: promptTokenCount + cachedContentTokenCount
    const agy = formatUserInputTokenSummary(
      {
        promptTokenCount: 64_000,
        cachedContentTokenCount: 50_000,
        candidatesTokenCount: 900,
      },
      "antigravity",
    );
    expect(agy).toMatchObject({
      totalInputTokens: 64_000,
      cachedInputTokens: 50_000,
      label: "输入 64k · 缓存 50k (78%)",
    });

    // 显式 0 缓存与无缓存明细区分
    expect(
      formatUserInputTokenSummary({ input_tokens: 12_000, cached_input_tokens: 0 }, "codex")?.label,
    ).toBe("输入 12k · 缓存 0 (0%)");
    expect(
      formatUserInputTokenSummary({ input_tokens: 12_000 }, "opencode")?.label,
    ).toBe("输入 12k · 缓存 --");

    // 未上报实测用量时返回 null（绝不用用户那几句话估算）
    expect(formatUserInputTokenSummary(null, "antigravity")).toBeNull();
    expect(formatUserInputTokenSummary({}, "codex")).toBeNull();
  });

  it("computeFallbackConversationTokenStats 汇总多 Agent 消耗与切换携带上下文", () => {
    const detail = {
      conversation: {
        id: "c1",
        projectId: "p1",
        workspacePath: "/ws",
        title: "t",
        status: "ready",
        mode: "direct",
        permissionMode: "default",
        objective: "",
        pinnedConstraints: [],
        acceptedPlanVersion: 0,
        activeFastMode: false,
        execFastMode: false,
        autoHandoff: false,
        nextSeq: 3,
        revision: 1,
        pinned: false,
        archived: false,
        createdAt: 1,
        updatedAt: 2,
      },
      project: {
        id: "p1",
        name: "p",
        canonicalRoot: "/ws",
        workspaceRoots: ["/ws"],
        defaultRoles: {},
        pinned: false,
        archived: false,
        createdAt: 1,
        updatedAt: 2,
      },
      messages: [],
      bindings: [],
      runs: [
        {
          id: "r1",
          conversationId: "c1",
          connectionId: "codex",
          agentType: "codex",
          dispatchKey: "d1",
          stage: "planning",
          status: "succeeded",
          fastMode: false,
          usage: { input_tokens: 20_000, cached_input_tokens: 15_000, output_tokens: 1_000 },
          startedAt: 100,
          endedAt: 200,
        },
        {
          id: "r2",
          conversationId: "c1",
          connectionId: "claude",
          agentType: "claude",
          dispatchKey: "d2",
          stage: "implementing",
          status: "succeeded",
          fastMode: false,
          handoff: { mode: "handoff", estimatedTokens: 4_500 },
          usage: { input_tokens: 800, cache_read_input_tokens: 10_000, output_tokens: 600 },
          startedAt: 300,
          endedAt: 400,
        },
      ],
      events: [],
      git: { isGit: false, statusShort: "", diffStat: "" },
    };
    const stats = computeFallbackConversationTokenStats(detail, []);
    expect(stats.agentCount).toBe(2);
    expect(stats.totalTokens).toBe(21_000 + 11_400);
    expect(stats.totalCachedTokens).toBe(25_000);
    expect(stats.handoffOverheadTokens).toBe(4_500);
    expect(stats.byAgent.map((a) => a.agentType)).toEqual(["codex", "claude"]);
  });

  it("支持 Kimi Code、MiniMax 与 Pi 的分类顺序、上下文窗口、压缩规则与滑块解析", () => {
    expect(PICKER_AGENT_ORDER).toContain("kimi");
    expect(PICKER_AGENT_ORDER).toContain("pi");
    expect(PICKER_AGENT_ORDER).toContain("minimax");

    expect(resolveModelContextWindow("kimi-for-coding", "kimi")).toBe(256_000);
    expect(resolveModelContextWindow("k3", "kimi")).toBe(1_000_000);
    expect(resolveModelContextWindow("MiniMax-M2.7", "minimax")).toBe(204_800);
    expect(resolveModelContextWindow("anthropic/claude-sonnet-4-5", "pi")).toBe(200_000);

    expect(resolveAgentCompactionRule("kimi", "kimi-for-coding", 256_000).ruleLabel).toBe(
      "Kimi Code 自动压缩",
    );
    expect(resolveAgentCompactionRule("minimax", "MiniMax-M2.7", 204_800).nativeSlashCompact).toBe(
      true,
    );
    expect(resolveAgentCompactionRule("pi", "anthropic/claude-sonnet-4-5", 200_000).nativeSlashCompact).toBe(
      true,
    );

    const list: AgentHubModel[] = [
      {
        id: "kimi-for-coding",
        displayName: "Kimi For Coding",
        connectionId: "kimi",
        agentType: "kimi",
        providerLabel: "Kimi Code",
        effortLevels: ["low", "medium", "high"],
        supportsFast: false,
        isDefault: true,
        source: "kimi",
      },
      {
        id: "anthropic/claude-sonnet-4-5",
        displayName: "Claude Sonnet 4.5 (anthropic)",
        connectionId: "pi",
        agentType: "pi",
        providerLabel: "Pi",
        effortLevels: ["none", "minimal", "low", "medium", "high", "xhigh"],
        supportsFast: false,
        isDefault: true,
        source: "pi rpc",
      },
      {
        id: "MiniMax-M2.7",
        displayName: "MiniMax M2.7",
        connectionId: "minimax",
        agentType: "minimax",
        providerLabel: "MiniMax",
        effortLevels: ["low", "medium", "high"],
        supportsFast: false,
        isDefault: true,
        source: "minimax",
      },
    ];
    expect(resolvePickerSliderModel(list, "kimi", "pi", "anthropic/claude-sonnet-4-5", "")?.id).toBe(
      "kimi-for-coding",
    );
    expect(resolvePickerSliderModel(list, "pi", "kimi", "kimi-for-coding", "")?.effortLevels).toHaveLength(6);
    expect(resolvePickerSliderModel(list, "minimax", "kimi", "kimi-for-coding", "")?.id).toBe(
      "MiniMax-M2.7",
    );
  });

  it("构建压缩单子目录的 Git 文件树并累计目录变更数", () => {
    const tree = buildGitFileTree([
      {
        path: "src-tauri/src/agent_hub/mod.rs",
        status: "modified",
        staged: false,
        unstaged: true,
        additions: 12,
        deletions: 3,
        binary: false,
      },
      {
        path: "src-tauri/src/agent_hub/context.rs",
        status: "added",
        staged: true,
        unstaged: false,
        additions: 40,
        deletions: 0,
        binary: false,
      },
      {
        path: "README.md",
        status: "modified",
        staged: false,
        unstaged: true,
        additions: 2,
        deletions: 1,
        binary: false,
      },
    ]);

    expect(tree).toHaveLength(2);
    expect(tree[0].kind).toBe("dir");
    expect(tree[0].name).toBe("src-tauri/src/agent_hub");
    expect(tree[0].fileCount).toBe(2);
    expect(tree[0].additions).toBe(52);
    expect(tree[0].deletions).toBe(3);
    expect(tree[0].children.map((c) => c.name)).toEqual(["context.rs", "mod.rs"]);
    expect(tree[1].kind).toBe("file");
    expect(tree[1].name).toBe("README.md");
    expect(collectGitDirPaths(tree)).toEqual(["src-tauri/src/agent_hub"]);
  });

  it("解析 unified diff 的 hunk 行号与增删上下文", () => {
    const parsed = parseUnifiedDiff(
      [
        "diff --git a/demo.ts b/demo.ts",
        "--- a/demo.ts",
        "+++ b/demo.ts",
        "@@ -10,3 +10,3 @@ export function demo() {",
        " const a = 1;",
        "-const b = 2;",
        "+const b = 20;",
        " return a + b;",
      ].join("\n"),
    );

    expect(parsed.map((l) => l.kind)).toEqual([
      "meta",
      "meta",
      "meta",
      "hunk",
      "context",
      "del",
      "add",
      "context",
    ]);
    expect(parsed[4]).toEqual({ kind: "context", oldLine: 10, newLine: 10, content: "const a = 1;" });
    expect(parsed[5]).toEqual({ kind: "del", oldLine: 11, content: "const b = 2;" });
    expect(parsed[6]).toEqual({ kind: "add", newLine: 11, content: "const b = 20;" });
    expect(parsed[7]).toEqual({ kind: "context", oldLine: 12, newLine: 12, content: "return a + b;" });
  });

  it("将 diff 转换为 Codex 风格行列表并合并未修改行分隔条", () => {
    const parsed = parseUnifiedDiff(
      [
        "diff --git a/a.swift b/a.swift",
        "index 111..222 100644",
        "--- a/a.swift",
        "+++ b/a.swift",
        "@@ -7,2 +7,3 @@ struct S {",
        " let a = 1;",
        "+let b = 2;",
        " let c = 3;",
        "@@ -27,2 +28,2 @@ func f() {",
        "-old();",
        "+new();",
        " done();",
      ].join("\n"),
    );
    const rows = buildCodexDiffRows(parsed);
    expect(rows).toEqual([
      { kind: "sep", hiddenCount: 6, position: "top" },
      { kind: "context", lineNo: 7, content: "let a = 1;" },
      { kind: "add", lineNo: 8, content: "let b = 2;" },
      { kind: "context", lineNo: 9, content: "let c = 3;" },
      { kind: "sep", hiddenCount: 18, position: "between" },
      { kind: "del", lineNo: 27, content: "old();" },
      { kind: "add", lineNo: 28, content: "new();" },
      { kind: "context", lineNo: 29, content: "done();" },
    ]);
  });
});

describe("穿插式工具摘要与子代理状态行", () => {
  it("按 Codex commandActions 与 fileChange 精确分类并聚合摘要", () => {
    const readSearchCmd = {
      id: "c1",
      name: "执行命令: rg foo && cat a.ts",
      phase: "completed" as const,
      startedAt: 10,
      endedAt: 20,
      detail: {
        type: "commandExecution",
        commandActions: [
          { type: "read", command: "cat a.ts", name: "a.ts", path: "a.ts" },
          { type: "listFiles", command: "ls src" },
          { type: "search", command: "rg foo", query: "foo" },
          { type: "unknown", command: "npm test" },
        ],
        aggregatedOutput: "ok",
      },
    };
    expect(classifyToolStep(readSearchCmd)).toEqual({
      isSubagent: false,
      counts: { read: 2, search: 1, command: 1 },
    });
    expect(extractToolDetailPreview(readSearchCmd.detail)).toContain("ok");

    const fileEdit = {
      id: "f1",
      name: "修改 3 个文件",
      phase: "completed" as const,
      startedAt: 25,
      endedAt: 30,
      detail: {
        type: "fileChange",
        changes: [{ path: "a.ts" }, { path: "b.ts" }, { path: "c.ts" }],
      },
    };
    expect(buildToolGroupSummary([readSearchCmd, fileEdit]).summaryText).toBe(
      "已读取 2 个文件 · 已搜索文件 1 次 · 已编辑 3 个文件 · 已运行 1 条命令",
    );
    expect(buildToolGroupSummary([readSearchCmd, fileEdit]).icon).toBe("edit");

    const runningCmd = {
      id: "r1",
      name: "执行命令: cargo test",
      phase: "running" as const,
      startedAt: 40,
      detail: { type: "commandExecution", command: "cargo test" },
    };
    expect(buildToolGroupSummary([runningCmd]).summaryText).toBe("正在执行 1 条命令");
    expect(buildToolGroupSummary([runningCmd]).isRunning).toBe(true);
  });

  it("识别多子代理并生成紧凑中文状态行", () => {
    const step = {
      id: "col-1",
      name: "子代理协作",
      phase: "running" as const,
      startedAt: 1,
      detail: {
        type: "collabAgentToolCall",
        _perchSubagents: [
          { threadId: "t1", nickname: "Euclid", status: "running" },
          { threadId: "t2", nickname: "Sagan", status: "running" },
          { threadId: "t3", nickname: "Faraday", status: "completed" },
        ],
      },
    };
    expect(classifyToolStep(step).isSubagent).toBe(true);
    const info = buildSubagentGroupInfo([step]);
    expect(info.summaryText).toBe("Euclid和Sagan 开始工作，Faraday 已完成");
    expect(info.hasRunning).toBe(true);

    expect(
      classifyToolStep({
        id: "ag-1",
        name: "子代理: Explore",
        phase: "completed",
        startedAt: 1,
        detail: { name: "Agent", input: { subagent_type: "Explore" } },
      }).isSubagent,
    ).toBe(true);
    expect(
      classifyToolStep({
        id: "agy-1",
        name: "子代理: Codebase Researcher",
        phase: "completed",
        startedAt: 1,
        detail: { name: "invoke_subagent", input: { Role: "Codebase Researcher" } },
      }).isSubagent,
    ).toBe(true);
  });

  it("按 textOffset 穿插正文与活动行，相邻空白合并且兼容无 offset 历史数据", () => {
    const content = "第一段说明。\n\n第二段结论。";
    const steps = [
      { id: "s1", name: "Sagan 开始工作", phase: "completed" as const, startedAt: 1, textOffset: 6, detail: { type: "subAgentActivity", kind: "started", _perchSubagents: [{ threadId: "t1", nickname: "Sagan", status: "running" }] } },
      { id: "s2", name: "读取文件: a.ts", phase: "completed" as const, startedAt: 2, textOffset: 7, detail: { name: "Read" } },
      { id: "s3", name: "执行命令: ls", phase: "completed" as const, startedAt: 3, textOffset: content.length, detail: { type: "commandExecution" } },
    ];
    const blocks = buildInterleavedRunBlocks(content, steps);
    expect(blocks.map((b) => b.kind)).toEqual(["text", "activity", "text", "activity"]);
    if (blocks[1].kind === "activity") {
      expect(blocks[1].subagentSteps).toHaveLength(1);
      expect(blocks[1].toolSteps).toHaveLength(1);
    }

    const legacy = buildInterleavedRunBlocks("历史回复", [
      { id: "l1", name: "执行命令: git status", phase: "completed", startedAt: 1 },
    ]);
    expect(legacy.map((b) => b.kind)).toEqual(["activity", "text"]);
  });

  it("aggregateRunToolSteps 保留首个 textOffset 并合并 detail 字段", () => {
    const events: AgentHubEvent[] = [
      {
        id: "e1",
        conversationId: "c1",
        runId: "r1",
        seq: 1,
        eventType: "tool.started",
        createdAt: 100,
        payload: {
          toolId: "t1",
          name: "Agent",
          textOffset: 12,
          detail: { id: "t1", name: "Agent", input: { name: "Sagan" } },
        },
      },
      {
        id: "e2",
        conversationId: "c1",
        runId: "r1",
        seq: 2,
        eventType: "tool.completed",
        createdAt: 200,
        payload: {
          toolId: "t1",
          name: "工具调用",
          textOffset: 48,
          detail: { tool_use_id: "t1", content: "done" },
        },
      },
    ];
    const aggregated = aggregateRunToolSteps(events);
    expect(aggregated).toHaveLength(1);
    expect(aggregated[0].textOffset).toBe(12);
    expect(aggregated[0].detail?.name).toBe("Agent");
    expect(aggregated[0].detail?.content).toBe("done");
  });
});
