import { isValidElement, useEffect, useEffectEvent, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import * as Popover from "@radix-ui/react-popover";
import ReactMarkdown from "react-markdown";
import remarkGfm from "remark-gfm";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useSearchParams } from "react-router-dom";
import {
  Archive,
  ArchiveRestore,
  ArrowRightLeft,
  ArrowUp,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  ChevronsDownUp,
  ChevronsUpDown,
  Coins,
  Copy,
  CornerDownLeft,
  CornerDownRight,
  Eye,
  FileText,
  Folder,
  FolderInput,
  FolderOpen,
  FolderPlus,
  GitBranch,
  Hand,
  Image as ImageIcon,
  Loader2,
  Maximize2,
  Minimize2,
  MoreHorizontal,
  PanelRight,
  Pencil,
  Pin,
  PinOff,
  Plus,
  RefreshCw,
  Reply,
  ShieldAlert,
  ShieldCheck,
  Square,
  Terminal,
  Trash2,
  Upload,
  X,
  XCircle,
} from "lucide-react";
import { api, native } from "../lib/api";
import { subscribeNative } from "../lib/native-listener";
import {
  DEFAULT_USAGE_PREFERENCES,
  aggregateRunToolSteps,
  buildInterleavedRunBlocks,
  classifyMarkdownImageSrc,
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
  formatCompactTokens,
  formatFileSize,
  formatMessageTimestamp,
  formatReplyTokenSummary,
  formatUserInputTokenSummary,
  formatWorkDuration,
  moveQueuedMessageUp,
  normalizeProjectFolders,
  prependQueuedMessage,
  removeQueuedMessage,
  resolveDefaultExecModelSelection,
  resolveDefaultModelSelection,
  shiftQueuedMessage,
  sidebarConversation,
  sortPinnedItems,
  type AgentHubAttachment,
  type AgentHubCompactingState,
  type AgentHubConnection,
  type AgentHubConversation,
  type AgentHubConversationDetail,
  type AgentHubConversationTokenStats,
  type AgentHubEvent,
  type AgentHubMessage,
  type AgentHubModel,
  type AgentHubProject,
  type AgentHubQueuedMessage,
  type AgentHubRun,
  type AgentHubStreamEvent,
  type AgentHubUsagePreferences,
  type AgentHubUsageSnapshot,
  type SidebarConversation,
} from "../lib/agent-hub";
import Modal from "../components/Modal";
import ImageViewer from "../components/ImageViewer";
import ModelAgentPicker from "./agent-hub/ModelAgentPicker";
import InteractiveChoiceCard from "./agent-hub/InteractiveChoiceCard";
import RunActivityTimeline from "./agent-hub/RunActivityTimeline";
import UsageBar from "./agent-hub/UsageBar";
import { AGENT_DISPLAY_NAMES, ProviderIcon } from "./agent-hub/ProviderIcons";
import {
  GitDiffModal,
  GitFileTree,
  buildGitFileTree,
  collectGitDirPaths,
} from "./agent-hub/GitChangesPanel";
import "./agent-hub/agent-hub.css";

interface Props {
  notify: (message: string) => void;
}

function safeExternalHref(href?: string): string | undefined {
  if (!href) return undefined;
  try {
    const u = new URL(href);
    if (u.protocol === "http:" || u.protocol === "https:" || u.protocol === "mailto:") {
      return u.toString();
    }
  } catch {
    return undefined;
  }
  return undefined;
}

function OrcaCodeBlock({ children }: { children?: ReactNode }) {
  const [copied, setCopied] = useState(false);
  let lang = "";
  let rawText = "";
  if (isValidElement<{ className?: string; children?: ReactNode }>(children)) {
    const cls = children.props.className || "";
    const match = /language-([a-zA-Z0-9_+-]+)/.exec(cls);
    if (match) lang = match[1];
    rawText = String(children.props.children ?? "").replace(/\n$/, "");
  } else {
    rawText = String(children ?? "").replace(/\n$/, "");
  }

  return (
    <div className="ah-code-block">
      <div className="ah-code-head">
        <span className="ah-code-lang">{lang || "code"}</span>
        <button
          type="button"
          className="ah-code-copy-btn"
          aria-label="复制代码"
          onClick={() => {
            void navigator.clipboard?.writeText(rawText).then(() => {
              setCopied(true);
              window.setTimeout(() => setCopied(false), 1400);
            });
          }}
        >
          {copied ? <Check size={12} /> : <Copy size={12} />}
          <span>{copied ? "已复制" : "复制"}</span>
        </button>
      </div>
      <pre>{children}</pre>
    </div>
  );
}

const LOCAL_IMAGE_CACHE_MAX = 80;
const localImageCache = new Map<string, string>();

function setLocalImageCache(key: string, dataUrl: string) {
  if (localImageCache.size >= LOCAL_IMAGE_CACHE_MAX) {
    const oldestKey = localImageCache.keys().next().value;
    if (oldestKey) localImageCache.delete(oldestKey);
  }
  localImageCache.set(key, dataUrl);
}

function imageNameFromRef(raw: string): string {
  const clean = raw.split(/[?#]/)[0] || raw;
  const parts = clean.split(/[/\\]/).filter(Boolean);
  const last = parts[parts.length - 1] || clean;
  try {
    return decodeURIComponent(last);
  } catch {
    return last;
  }
}

function OrcaImage({
  src,
  alt,
  conversationId,
  onPreview,
}: {
  src?: string;
  alt?: string;
  conversationId?: string;
  onPreview?: (dataUrl: string, alt: string) => void;
}) {
  const refInfo = useMemo(() => classifyMarkdownImageSrc(src), [src]);
  const cacheKey =
    refInfo.kind === "local" && conversationId
      ? `${conversationId}::${refInfo.path}`
      : "";
  const [resolved, setResolved] = useState<string>(() => {
    if (refInfo.kind === "data") return refInfo.src;
    if (cacheKey) return localImageCache.get(cacheKey) || "";
    return "";
  });
  const [errorMsg, setErrorMsg] = useState<string>("");

  useEffect(() => {
    if (refInfo.kind === "data") {
      setResolved(refInfo.src);
      setErrorMsg("");
      return;
    }
    if (refInfo.kind !== "local" || !conversationId) {
      setResolved("");
      setErrorMsg("");
      return;
    }
    if (!native) {
      setResolved("");
      setErrorMsg("预览模式不支持读取本地图片");
      return;
    }
    const cached = localImageCache.get(cacheKey);
    if (cached) {
      setResolved(cached);
      setErrorMsg("");
      return;
    }
    let cancelled = false;
    setResolved("");
    setErrorMsg("");
    void api
      .agentHubReadLocalImage(conversationId, refInfo.path)
      .then((dataUrl) => {
        if (cancelled) return;
        setLocalImageCache(cacheKey, dataUrl);
        setResolved(dataUrl);
      })
      .catch((err) => {
        if (cancelled) return;
        setErrorMsg(String(err));
      });
    return () => {
      cancelled = true;
    };
  }, [refInfo, conversationId, cacheKey]);

  const label = (alt || "").trim() || (refInfo.kind === "local" ? imageNameFromRef(refInfo.path) : "图片");

  if (refInfo.kind === "remote") {
    return (
      <a
        href={refInfo.url}
        className="ah-md-img-remote"
        target="_blank"
        rel="noreferrer noopener"
        title={`在系统浏览器中打开外部图片：${refInfo.url}`}
      >
        <ImageIcon size={13} />
        <span>{label}</span>
      </a>
    );
  }

  if (refInfo.kind === "invalid") {
    return null;
  }

  if (errorMsg) {
    return (
      <span className="ah-md-img-fallback" title={`${refInfo.kind === "local" ? refInfo.path : ""}\n${errorMsg}`}>
        <ImageIcon size={13} />
        <span>{label}（{errorMsg}）</span>
      </span>
    );
  }

  if (!resolved) {
    return (
      <span className="ah-md-img-loading">
        <Loader2 size={13} className="ah-spin" />
        <span>正在加载图片 {label}…</span>
      </span>
    );
  }

  return (
    <img
      src={resolved}
      alt={label}
      className="ah-md-img"
      loading="lazy"
      title="点击放大查看"
      onClick={() => onPreview?.(resolved, label)}
    />
  );
}

function orcaUrlTransform(url: string, key: string): string {
  const trimmed = url.trim();
  if (key === "src") {
    const info = classifyMarkdownImageSrc(trimmed);
    if (info.kind === "data") return info.src;
    if (info.kind === "remote") return info.url;
    if (info.kind === "local") return info.path;
    return "";
  }
  return safeExternalHref(trimmed) || "";
}

function OrcaMarkdown({
  content,
  conversationId,
  onPreviewImage,
}: {
  content: string;
  conversationId?: string;
  onPreviewImage?: (src: string, alt: string) => void;
}) {
  return (
    <ReactMarkdown
      remarkPlugins={[remarkGfm]}
      urlTransform={orcaUrlTransform}
      components={{
        pre: ({ children }) => <OrcaCodeBlock>{children}</OrcaCodeBlock>,
        a: ({ href, children }) => {
          const safe = safeExternalHref(href);
          if (!safe) return <span>{children}</span>;
          return (
            <a href={safe} target="_blank" rel="noreferrer noopener">
              {children}
            </a>
          );
        },
        img: ({ src, alt }) => (
          <OrcaImage
            src={typeof src === "string" ? src : undefined}
            alt={typeof alt === "string" ? alt : undefined}
            conversationId={conversationId}
            onPreview={onPreviewImage}
          />
        ),
      }}
    >
      {content}
    </ReactMarkdown>
  );
}

function AttachmentLabel({ file }: { file: AgentHubAttachment }) {
  return (
    <>
      <span className="ah-attach-name" title={file.name}>{file.name}</span>
      <span className="ah-attach-size">{formatFileSize(file.size)}</span>
    </>
  );
}

type SidebarContextMenu =
  | {
      kind: "conversation";
      conv: AgentHubConversation;
      project: AgentHubProject;
      x: number;
      y: number;
    }
  | {
      kind: "project";
      project: AgentHubProject;
      x: number;
      y: number;
    };

type DeleteConfirmTarget =
  | { kind: "conversation"; conv: AgentHubConversation }
  | { kind: "project"; project: AgentHubProject; convCount: number };

const MODE_OPTIONS = [
  { value: "direct", label: "直接执行" },
  { value: "plan_only", label: "先规划" },
  { value: "plan_and_implement", label: "规划并实现" },
];

const PERM_MENU_ITEMS = [
  { value: "default", label: "请求批准", danger: false },
  { value: "acceptEdits", label: "替我批准", danger: false },
  { value: "bypassPermissions", label: "完全访问", danger: true },
  { value: "plan", label: "只读规划", danger: false },
] as const;

function readFileAsDataUrl(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result || ""));
    reader.onerror = () => reject(new Error(`读取文件失败：${file.name}`));
    reader.readAsDataURL(file);
  });
}

function fileNameFromPath(path: string): string {
  const parts = path.split(/[/\\]/);
  return parts[parts.length - 1] || "attachment";
}

function revokeAttachmentPreviews(list: AgentHubAttachment[]): void {
  for (const att of list) {
    if (att.previewUrl && att.previewUrl.startsWith("blob:")) {
      URL.revokeObjectURL(att.previewUrl);
    }
  }
}

// 切入运行中的会话时，详情快照可能已包含等待期间收到的前几个完整片段。
export function restoreLiveText(
  text: string,
  seq: number,
  chunks: { seq: number; text: string }[],
) {
  for (const chunk of chunks) {
    if (chunk.seq <= seq) continue;
    text += chunk.text;
    seq = chunk.seq;
  }
  return { text, seq };
}

export default function AgentHub({ notify }: Props) {
  const [params, setParams] = useSearchParams();
  const [projects, setProjects] = useState<AgentHubProject[]>([]);
  const [conversations, setConversations] = useState<SidebarConversation[]>([]);
  const [connections, setConnections] = useState<AgentHubConnection[]>([]);
  const [models, setModels] = useState<AgentHubModel[]>([]);
  const [usage, setUsage] = useState<AgentHubUsageSnapshot[]>([]);
  const [usagePrefs, setUsagePrefs] = useState<AgentHubUsagePreferences>(
    DEFAULT_USAGE_PREFERENCES,
  );
  const [selectedId, setSelectedId] = useState<string>(params.get("c") || "");
  const [detail, setDetail] = useState<AgentHubConversationDetail | null>(null);
  const [showInspector, setShowInspector] = useState(false);
  const [inspectorTab, setInspectorTab] = useState<"changes" | "info">("changes");
  const [diffModalPath, setDiffModalPath] = useState<string | null>(null);
  const [collapsedGitDirs, setCollapsedGitDirs] = useState<Set<string>>(() => new Set());
  const [refreshingGit, setRefreshingGit] = useState(false);

  useEffect(() => {
    setDiffModalPath(null);
    setCollapsedGitDirs(new Set());
  }, [selectedId]);

  const gitFiles = useMemo(() => detail?.git.files ?? [], [detail?.git.files]);
  const gitTree = useMemo(() => buildGitFileTree(gitFiles), [gitFiles]);
  const gitDirPaths = useMemo(() => collectGitDirPaths(gitTree), [gitTree]);
  const gitTotalAdd = useMemo(
    () => detail?.git.totalAdditions ?? gitFiles.reduce((s, f) => s + f.additions, 0),
    [detail?.git.totalAdditions, gitFiles],
  );
  const gitTotalDel = useMemo(
    () => detail?.git.totalDeletions ?? gitFiles.reduce((s, f) => s + f.deletions, 0),
    [detail?.git.totalDeletions, gitFiles],
  );
  const gitAllCollapsed =
    gitDirPaths.length > 0 && gitDirPaths.every((p) => collapsedGitDirs.has(p));

  const [input, setInput] = useState("");
  const [mode, setMode] = useState("direct");
  const [permMode, setPermMode] = useState("default");
  const [connectionId, setConnectionId] = useState("codex");
  const [modelId, setModelId] = useState("");
  const [effort, setEffort] = useState("medium");
  const [fastMode, setFastMode] = useState(false);
  const [execConnectionId, setExecConnectionId] = useState("codex");
  const [execModelId, setExecModelId] = useState("");
  const [execEffort, setExecEffort] = useState("medium");
  const [execFastMode, setExecFastMode] = useState(false);
  const [autoHandoff, setAutoHandoff] = useState(false);

  const [streamingText, setStreamingText] = useState("");
  const [streamingThinking, setStreamingThinking] = useState("");
  const [liveActivity, setLiveActivity] = useState<string | null>(null);
  const [liveCompacting, setLiveCompacting] =
    useState<AgentHubCompactingState | null>(null);
  const [expandedCompactionMsgIds, setExpandedCompactionMsgIds] = useState<
    Record<string, boolean>
  >({});
  const [liveToolEventsByRun, setLiveToolEventsByRun] = useState<
    Record<string, AgentHubEvent[]>
  >({});
  const [activeRunId, setActiveRunId] = useState<string | null>(null);
  const [activeRunStartedAt, setActiveRunStartedAt] = useState<number | null>(null);
  const [nowTickMs, setNowTickMs] = useState<number>(() => Date.now());
  const selectedConversation = conversations.find((c) => c.id === selectedId);
  const pendingPerm = selectedConversation?.pendingPermission?.runId === activeRunId
    ? selectedConversation?.pendingPermission
    : null;
  const [queuedByConv, setQueuedByConv] = useState<
    Record<string, AgentHubQueuedMessage[]>
  >({});
  const [insertingConvIds, setInsertingConvIds] = useState<
    Record<string, boolean>
  >({});
  const [openQueueMenuId, setOpenQueueMenuId] = useState<string | null>(null);
  const [dismissedPromptMsgIds, setDismissedPromptMsgIds] = useState<
    Record<string, boolean>
  >({});
  const [submittingPromptId, setSubmittingPromptId] = useState<string | null>(null);
  const [refreshingModels, setRefreshingModels] = useState(false);
  const [refreshingUsage, setRefreshingUsage] = useState(false);
  const [refreshingUsageId, setRefreshingUsageId] = useState<string | null>(null);
  const [newConvProject, setNewConvProject] = useState<AgentHubProject | null>(null);
  const [newConvTitle, setNewConvTitle] = useState("");
  const [showArchived, setShowArchived] = useState(false);
  const [collapsedProjects, setCollapsedProjects] = useState<
    Record<string, boolean>
  >(() => {
    try {
      const raw = localStorage.getItem("perch_agent_hub_collapsed_projects");
      if (raw) {
        const parsed = JSON.parse(raw);
        if (parsed && typeof parsed === "object") {
          return parsed as Record<string, boolean>;
        }
      }
    } catch {
      // ignore
    }
    return {};
  });
  const [contextMenu, setContextMenu] = useState<SidebarContextMenu | null>(null);
  const [moveSubmenuOpen, setMoveSubmenuOpen] = useState(false);
  const [renamingConv, setRenamingConv] = useState<AgentHubConversation | null>(null);
  const [renameTitleInput, setRenameTitleInput] = useState("");
  const [deleteConfirm, setDeleteConfirm] = useState<DeleteConfirmTarget | null>(null);
  const [deletingTarget, setDeletingTarget] = useState(false);
  const [projectModalOpen, setProjectModalOpen] = useState(false);
  const [editingProjectId, setEditingProjectId] = useState<string | null>(null);
  const [projectNameInput, setProjectNameInput] = useState("");
  const [projectFolders, setProjectFolders] = useState<string[]>([]);
  const [savingProject, setSavingProject] = useState(false);
  const [attachments, setAttachments] = useState<AgentHubAttachment[]>([]);
  const [uploadingAttachment, setUploadingAttachment] = useState(false);
  const [dragOverComposer, setDragOverComposer] = useState(false);
  const [permPopoverOpen, setPermPopoverOpen] = useState(false);
  const [contextPopoverOpen, setContextPopoverOpen] = useState(false);
  const [convTokenStats, setConvTokenStats] =
    useState<AgentHubConversationTokenStats | null>(null);
  const [loadingTokenStats, setLoadingTokenStats] = useState(false);
  const [tokenPopoverOpen, setTokenPopoverOpen] = useState(false);
  const tokenStatsRequestRef = useRef(0);
  const [expandedRunTools, setExpandedRunTools] = useState<Record<string, boolean>>({});
  const [expandedStepIds, setExpandedStepIds] = useState<Record<string, boolean>>({});
  const [liveProgressExpanded, setLiveProgressExpanded] = useState(false);
  const [handledPlanMsgIds, setHandledPlanMsgIds] = useState<
    Record<string, "handed_off" | "approved">
  >({});
  const [copiedMsgId, setCopiedMsgId] = useState<string | null>(null);
  const [previewImage, setPreviewImage] = useState<{
    src: string;
    alt: string;
  } | null>(null);
  const [liveElapsedSec, setLiveElapsedSec] = useState(0);
  const contextHoverTimerRef = useRef<number | null>(null);
  const timelineRef = useRef<HTMLDivElement>(null);
  const timelineInnerRef = useRef<HTMLDivElement>(null);
  const isNearBottomRef = useRef(true);
  const lastScrollTopRef = useRef(0);
  const scrollRafRef = useRef<number | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const connectionIdRef = useRef(connectionId);
  const modelIdRef = useRef(modelId);
  const execConnectionIdRef = useRef(execConnectionId);
  const execModelIdRef = useRef(execModelId);
  const execEffortRef = useRef(execEffort);
  const execFastModeRef = useRef(execFastMode);
  const modeRef = useRef(mode);
  const autoHandoffRef = useRef(autoHandoff);
  const autoHandoffRunIdsRef = useRef<Set<string>>(new Set());
  const modelsRef = useRef(models);
  const showArchivedRef = useRef(showArchived);
  const listRequestRef = useRef(0);
  const detailRequestRef = useRef(0);
  const selectedIdRef = useRef(selectedId);
  // undefined 表示刚切换、尚未获取详情，null 表示已确认空闲。
  const runIdRef = useRef<string | null | undefined>(undefined);
  const lastSeq = useRef(0);
  const earlyDeltasRef = useRef<{ runId: string; seq: number; text: string }[]>([]);
  const lastThinkingSeq = useRef(0);
  const earlyThinkingRef = useRef<{ runId: string; seq: number; text: string }[]>([]);
  const queuedByConvRef = useRef<Record<string, AgentHubQueuedMessage[]>>({});
  const pendingInsertByConvRef = useRef<Record<string, AgentHubQueuedMessage>>({});
  const manualStoppedRunIdsRef = useRef<Set<string>>(new Set());
  const usagePrefsRef = useRef(usagePrefs);
  const contextMenuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    connectionIdRef.current = connectionId;
  }, [connectionId]);

  useEffect(() => {
    modelIdRef.current = modelId;
  }, [modelId]);

  useEffect(() => {
    execConnectionIdRef.current = execConnectionId;
  }, [execConnectionId]);

  useEffect(() => {
    execModelIdRef.current = execModelId;
  }, [execModelId]);

  useEffect(() => {
    execEffortRef.current = execEffort;
  }, [execEffort]);

  useEffect(() => {
    execFastModeRef.current = execFastMode;
  }, [execFastMode]);

  useEffect(() => {
    modeRef.current = mode;
  }, [mode]);

  useEffect(() => {
    autoHandoffRef.current = autoHandoff;
  }, [autoHandoff]);

  useEffect(() => {
    modelsRef.current = models;
  }, [models]);

  useEffect(() => {
    showArchivedRef.current = showArchived;
  }, [showArchived]);

  useEffect(() => {
    usagePrefsRef.current = usagePrefs;
  }, [usagePrefs]);

  useEffect(() => {
    if (!contextMenu) return;
    const handlePointerDown = (e: PointerEvent) => {
      if (
        contextMenuRef.current &&
        contextMenuRef.current.contains(e.target as Node)
      ) {
        return;
      }
      setContextMenu(null);
      setMoveSubmenuOpen(false);
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setContextMenu(null);
        setMoveSubmenuOpen(false);
      }
    };
    const closeMenu = () => {
      setContextMenu(null);
      setMoveSubmenuOpen(false);
    };
    window.addEventListener("pointerdown", handlePointerDown);
    window.addEventListener("keydown", handleKeyDown);
    window.addEventListener("resize", closeMenu);
    return () => {
      window.removeEventListener("pointerdown", handlePointerDown);
      window.removeEventListener("keydown", handleKeyDown);
      window.removeEventListener("resize", closeMenu);
    };
  }, [contextMenu]);

  useEffect(() => {
    return () => {
      if (contextHoverTimerRef.current !== null) {
        window.clearTimeout(contextHoverTimerRef.current);
      }
    };
  }, []);

  async function refreshConversations(includeArchived = showArchivedRef.current) {
    const request = ++listRequestRef.current;
    const previous = new Map(conversations.map((c) => [c.id, c]));
    const knownSeqs = Object.fromEntries(conversations.map((c) => [c.id, c.nextSeq]));
    const rows = await api.agentHubConversationsList(undefined, includeArchived, knownSeqs);
    const list = rows.map((row) => sidebarConversation(row, previous.get(row.id)));
    if (request === listRequestRef.current) setConversations(list);
    return list;
  }

  async function bootstrap(includeArchivedOverride?: boolean) {
    if (!native) return;
    const includeArchived =
      includeArchivedOverride !== undefined
        ? includeArchivedOverride
        : showArchivedRef.current;
    const [projs, convs, conns, snaps, prefs] = await Promise.all([
      api.agentHubProjectsList(includeArchived),
      refreshConversations(includeArchived),
      api.agentHubConnectionsList(),
      api.agentHubUsageList(),
      api.agentHubUsagePreferences(),
    ]);
    setProjects(projs);
    setConnections(conns);
    setUsage(snaps);
    usagePrefsRef.current = prefs;
    setUsagePrefs(prefs);
    setPermMode(prefs.defaultPermissionMode || "default");
    const activeConvs = convs.filter((c) => !c.archived);
    const preferred =
      params.get("c") ||
      (selectedId && convs.some((c) => c.id === selectedId) ? selectedId : "") ||
      activeConvs[0]?.id ||
      convs[0]?.id ||
      "";
    if (preferred && preferred !== selectedId && selectedIdRef.current === selectedId) {
      setSelectedId(preferred);
    }
  }

  async function loadModels(forceRefresh = false) {
    if (!native) return;
    if (forceRefresh) setRefreshingModels(true);
    try {
      const list = await api.agentHubModelsList(forceRefresh);
      setModels(list);
      const currentModelId = modelIdRef.current;
      if (!currentModelId && list.length > 0) {
        const chosen = resolveDefaultModelSelection(list, usagePrefsRef.current);
        connectionIdRef.current = chosen.connectionId;
        modelIdRef.current = chosen.modelId;
        setConnectionId(chosen.connectionId);
        setModelId(chosen.modelId);
        if (chosen.effort) {
          setEffort(chosen.effort);
        }
        setFastMode(chosen.fastMode);
      }
      if (!execModelIdRef.current && list.length > 0) {
        const execChosen = resolveDefaultExecModelSelection(
          list,
          usagePrefsRef.current,
        );
        execConnectionIdRef.current = execChosen.connectionId;
        execModelIdRef.current = execChosen.modelId;
        execEffortRef.current = execChosen.effort;
        execFastModeRef.current = execChosen.fastMode;
        setExecConnectionId(execChosen.connectionId);
        setExecModelId(execChosen.modelId);
        if (execChosen.effort) setExecEffort(execChosen.effort);
        setExecFastMode(execChosen.fastMode);
      }
    } catch (e) {
      notify(String(e));
    } finally {
      if (forceRefresh) setRefreshingModels(false);
    }
  }

  async function loadConversationTokenStats(id: string) {
    if (!native || !id) {
      setConvTokenStats(null);
      return;
    }
    const reqId = ++tokenStatsRequestRef.current;
    setLoadingTokenStats(true);
    try {
      const stats = await api.agentHubConversationTokenStats(id);
      if (reqId === tokenStatsRequestRef.current && id === selectedIdRef.current) {
        setConvTokenStats(stats);
      }
    } catch {
      // 拉取失败时保持 fallback 计算值
    } finally {
      if (reqId === tokenStatsRequestRef.current) {
        setLoadingTokenStats(false);
      }
    }
  }

  async function loadDetail(id: string) {
    if (!native || !id || id !== selectedIdRef.current) return false;
    const request = ++detailRequestRef.current;
    try {
      const d: AgentHubConversationDetail =
        await api.agentHubConversationGet(id);
      if (request !== detailRequestRef.current) return false;
      const runId = d.activeRunId || null;
      if (runId !== runIdRef.current || (runId && (d.liveSeq ?? 0) > lastSeq.current)) {
        const restored = restoreLiveText(
          d.liveText || "",
          d.liveSeq ?? 0,
          earlyDeltasRef.current.filter((chunk) => chunk.runId === runId),
        );
        lastSeq.current = restored.seq;
        setStreamingText(runId ? restored.text : "");
      }
      if (
        runId !== runIdRef.current ||
        (runId && (d.liveThinkingSeq ?? 0) > lastThinkingSeq.current)
      ) {
        const restoredThinking = restoreLiveText(
          d.liveThinking || "",
          d.liveThinkingSeq ?? 0,
          earlyThinkingRef.current.filter((chunk) => chunk.runId === runId),
        );
        lastThinkingSeq.current = restoredThinking.seq;
        setStreamingThinking(runId ? restoredThinking.text : "");
      }
      if (!runId) {
        setLiveActivity(null);
        setLiveCompacting(null);
        setActiveRunStartedAt(null);
      } else {
        if (d.liveActivity) {
          setLiveActivity((prev) => prev || d.liveActivity || null);
        }
        setLiveCompacting(d.liveCompacting || null);
      }
      if (runId) {
        const runRow = d.runs.find((r) => r.id === runId);
        if (runRow?.startedAt) {
          setActiveRunStartedAt(runRow.startedAt);
        }
      }
      earlyDeltasRef.current = [];
      earlyThinkingRef.current = [];
      runIdRef.current = runId;
      setDetail(d);
      setActiveRunId(runId);
      void loadConversationTokenStats(id);
      setMode(d.conversation.mode || "direct");
      if (d.conversation.activeConnectionId) {
        connectionIdRef.current = d.conversation.activeConnectionId;
        setConnectionId(d.conversation.activeConnectionId);
      }
      if (d.conversation.activeModelId) {
        modelIdRef.current = d.conversation.activeModelId;
        setModelId(d.conversation.activeModelId);
      }
      if (d.conversation.activeEffort) {
        setEffort(d.conversation.activeEffort);
      }
      setFastMode(Boolean(d.conversation.activeFastMode));
      if (d.conversation.execConnectionId && d.conversation.execModelId) {
        execConnectionIdRef.current = d.conversation.execConnectionId;
        execModelIdRef.current = d.conversation.execModelId;
        setExecConnectionId(d.conversation.execConnectionId);
        setExecModelId(d.conversation.execModelId);
        setExecEffort(d.conversation.execEffort || "medium");
        setExecFastMode(Boolean(d.conversation.execFastMode));
      } else if (modelsRef.current.length > 0) {
        const execChosen = resolveDefaultExecModelSelection(
          modelsRef.current,
          usagePrefsRef.current,
        );
        execConnectionIdRef.current = execChosen.connectionId;
        execModelIdRef.current = execChosen.modelId;
        setExecConnectionId(execChosen.connectionId);
        setExecModelId(execChosen.modelId);
        if (execChosen.effort) setExecEffort(execChosen.effort);
        setExecFastMode(execChosen.fastMode);
      }
      setAutoHandoff(Boolean(d.conversation.autoHandoff));
      autoHandoffRef.current = Boolean(d.conversation.autoHandoff);
      return true;
    } catch (e) {
      if (request === detailRequestRef.current) notify(String(e));
      return false;
    }
  }

  useEffect(() => {
    void bootstrap().catch((e) => notify(String(e)));
    void loadModels();
  }, []);

  useEffect(() => {
    if (!native) return;
    const unsubUsage = subscribeNative<AgentHubUsageSnapshot[]>(
      "agent-hub-usage-updated",
      ({ payload }) => {
        if (Array.isArray(payload)) {
          setUsage(payload);
          void api.agentHubConnectionsList().then(setConnections).catch(() => {});
        }
      },
    );
    const unsubPrefs = subscribeNative<AgentHubUsagePreferences>(
      "agent-hub-usage-prefs-updated",
      ({ payload }) => {
        if (payload && typeof payload.showInGlobalStatusbar === "boolean") {
          usagePrefsRef.current = payload;
          setUsagePrefs(payload);
          setPermMode(payload.defaultPermissionMode || "default");
        }
      },
    );
    const unsubConns = subscribeNative<AgentHubConnection>(
      "agent-hub-connections-updated",
      () => {
        void api.agentHubConnectionsList().then(setConnections).catch(() => {});
      },
    );
    const unsubModels = subscribeNative<AgentHubModel[]>(
      "agent-hub-models-updated",
      ({ payload }) => {
        if (Array.isArray(payload)) {
          setModels(payload);
          if (!modelIdRef.current && payload.length > 0) {
            const chosen = resolveDefaultModelSelection(
              payload,
              usagePrefsRef.current,
            );
            connectionIdRef.current = chosen.connectionId;
            modelIdRef.current = chosen.modelId;
            setConnectionId(chosen.connectionId);
            setModelId(chosen.modelId);
            if (chosen.effort) {
              setEffort(chosen.effort);
            }
            setFastMode(chosen.fastMode);
          }
          if (!execModelIdRef.current && payload.length > 0) {
            const execChosen = resolveDefaultExecModelSelection(
              payload,
              usagePrefsRef.current,
            );
            execConnectionIdRef.current = execChosen.connectionId;
            execModelIdRef.current = execChosen.modelId;
            setExecConnectionId(execChosen.connectionId);
            setExecModelId(execChosen.modelId);
            if (execChosen.effort) setExecEffort(execChosen.effort);
            setExecFastMode(execChosen.fastMode);
          }
        }
      },
    );
    return () => {
      unsubUsage();
      unsubPrefs();
      unsubConns();
      unsubModels();
    };
  }, []);

  useEffect(() => {
    const fromUrl = params.get("c");
    if (fromUrl && fromUrl !== selectedId) {
      setSelectedId(fromUrl);
    }
  }, [params]);

  useLayoutEffect(() => {
    selectedIdRef.current = selectedId;
    runIdRef.current = undefined;
    lastSeq.current = 0;
    earlyDeltasRef.current = [];
    lastThinkingSeq.current = 0;
    earlyThinkingRef.current = [];
    setDetail(null);
    setConvTokenStats(null);
    setTokenPopoverOpen(false);
    setActiveRunId(null);
    setActiveRunStartedAt(null);
    setStreamingText("");
    setStreamingThinking("");
    setLiveActivity(null);
    setLiveCompacting(null);
    setLiveProgressExpanded(false);
    setAttachments((prev) => {
      revokeAttachmentPreviews(prev);
      return [];
    });
    void loadDetail(selectedId);
    return () => {
      selectedIdRef.current = "";
      detailRequestRef.current++;
    };
  }, [selectedId]);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(180, Math.max(42, el.scrollHeight))}px`;
  }, [input, detail?.conversation.id]);

  const onMobileChange = useEffectEvent(async (id: string) => {
    const list = await refreshConversations();
    if (id !== selectedIdRef.current) return;
    if (list.some((c) => c.id === id)) {
      await loadDetail(id);
    } else {
      setSelectedId(list.find((c) => !c.archived)?.id || "");
    }
  });

  const onConversationsChanged = useEffectEvent(() => {
    void refreshConversations().catch((e) => notify(String(e)));
  });

  const updateQueuedByConv = (
    updater: (
      prev: Record<string, AgentHubQueuedMessage[]>,
    ) => Record<string, AgentHubQueuedMessage[]>,
  ) => {
    const next = updater(queuedByConvRef.current);
    queuedByConvRef.current = next;
    setQueuedByConv(next);
  };

  const setConvInserting = (convId: string, flag: boolean) => {
    setInsertingConvIds((prev) => {
      if (flag) return { ...prev, [convId]: true };
      if (!prev[convId]) return prev;
      const copy = { ...prev };
      delete copy[convId];
      return copy;
    });
  };

  const onStreamEvent = useEffectEvent((payload: AgentHubStreamEvent) => {
    const { conversationId, eventType, runId } = payload;
    const finished =
      eventType === "run.completed" ||
      eventType === "run.failed" ||
      eventType === "run.cancelled";
    // 在筛选当前会话之前同步所有项目，审批以原生等待通道为准。
    if (
      eventType === "run.started" || finished ||
      eventType === "permission.requested" || eventType === "permission.resolved"
    ) onConversationsChanged();

    const completedStage = finished ? String(payload.payload.stage || "") : "";
    const completedPlan =
      finished && typeof payload.payload.planText === "string"
        ? payload.payload.planText
        : "";
    const shouldAutoHandoff =
      eventType === "run.completed" &&
      detail?.conversation.id === conversationId &&
      completedStage === "planning" &&
      completedPlan.trim().length > 0 &&
      modeRef.current === "plan_and_implement" &&
      autoHandoffRef.current &&
      Boolean(payload.runId) &&
      !autoHandoffRunIdsRef.current.has(String(payload.runId));

    // 先处理跨会话的「插入」与「队列等候」调度，避免切换会话后漏发排队消息
    let dispatchedInsert = false;
    if (finished) {
      const pendingInsert = pendingInsertByConvRef.current[conversationId];
      if (pendingInsert) {
        delete pendingInsertByConvRef.current[conversationId];
        setConvInserting(conversationId, false);
        if (runId) manualStoppedRunIdsRef.current.delete(runId);
        dispatchedInsert = true;
        void dispatchQueuedMessage(pendingInsert);
      } else if (
        eventType === "run.cancelled" &&
        runId &&
        manualStoppedRunIdsRef.current.has(runId)
      ) {
        manualStoppedRunIdsRef.current.delete(runId);
      } else if (eventType === "run.completed" && !shouldAutoHandoff) {
        const shifted = shiftQueuedMessage(queuedByConvRef.current, conversationId);
        if (shifted.item) {
          queuedByConvRef.current = shifted.next;
          setQueuedByConv(shifted.next);
          void dispatchQueuedMessage(shifted.item);
        }
      }
    }

    if (conversationId !== selectedId) return;

    if (eventType === "run.started") {
      runIdRef.current = runId || null;
      lastSeq.current = 0;
      earlyDeltasRef.current = [];
      lastThinkingSeq.current = 0;
      earlyThinkingRef.current = [];
      setActiveRunId(runId || null);
      setActiveRunStartedAt(payload.timestamp || Date.now());
      setStreamingText("");
      setStreamingThinking("");
      setLiveActivity("正在连接 Agent…");
      setLiveCompacting(
        payload.payload.stage === "compacting"
          ? {
              agentType: String(payload.payload.agentType || ""),
              ruleLabel: contextUsage.compactionRule.ruleLabel,
              trigger: "manual",
              startedAt: payload.timestamp || Date.now(),
            }
          : null,
      );
      setLiveProgressExpanded(false);
      isNearBottomRef.current = true;
      scrollTimelineToBottom(true);
      // 先显示已入库的发言，避免等待详情中的 Git 快照。
      const msg = payload.payload.userMessage as AgentHubMessage | undefined;
      if (msg?.conversationId === conversationId && msg.role === "user") {
        setDetail((prev) =>
          prev?.conversation.id === conversationId && !prev.messages.some((m) => m.id === msg.id)
            ? { ...prev, messages: [...prev.messages, msg] }
            : prev,
        );
      }
      void loadDetail(conversationId);
      return;
    }

    if (runIdRef.current && runId && runId !== runIdRef.current) return;
    // 详情读取期间任务可能刚好结束，仍需用终态事件重新获取落库消息。
    if (runIdRef.current === null && !finished) return;
    if (eventType === "message.delta") {
      const text = String(payload.payload.text || "");
      if (runIdRef.current === undefined && runId) {
        earlyDeltasRef.current.push({ runId, seq: payload.seq, text });
      } else if (payload.seq > lastSeq.current) {
        lastSeq.current = payload.seq;
        setStreamingText((prev) => prev + text);
      }
    } else if (eventType === "thinking.delta") {
      const text = String(payload.payload.text || "");
      if (runIdRef.current === undefined && runId) {
        earlyThinkingRef.current.push({ runId, seq: payload.seq, text });
      } else if (payload.seq > lastThinkingSeq.current) {
        lastThinkingSeq.current = payload.seq;
        setStreamingThinking((prev) => prev + text);
      }
    } else if (eventType === "activity.updated") {
      const summary = String(payload.payload.summary || "").trim();
      if (summary) setLiveActivity(summary);
    } else if (eventType === "context.compacting") {
      setLiveCompacting({
        agentType:
          typeof payload.payload.agentType === "string"
            ? payload.payload.agentType
            : undefined,
        ruleLabel:
          typeof payload.payload.ruleLabel === "string"
            ? payload.payload.ruleLabel
            : undefined,
        trigger:
          typeof payload.payload.trigger === "string"
            ? payload.payload.trigger
            : undefined,
        source:
          typeof payload.payload.source === "string"
            ? payload.payload.source
            : undefined,
        preTokens:
          typeof payload.payload.preTokens === "number"
            ? payload.payload.preTokens
            : undefined,
        startedAt:
          typeof payload.payload.startedAt === "number"
            ? payload.payload.startedAt
            : payload.timestamp || Date.now(),
      });
      const ruleText =
        typeof payload.payload.ruleLabel === "string"
          ? payload.payload.ruleLabel
          : "上下文压缩";
      setLiveActivity(`正在按 ${ruleText} 压缩上下文…`);
    } else if (eventType === "context.compacted") {
      setLiveCompacting(null);
      const compactEv: AgentHubEvent = {
        id: `live-compact-${runId || "x"}-${payload.seq}-${payload.timestamp}`,
        conversationId,
        runId: runId || null,
        seq: payload.seq,
        eventType: "context.compacted",
        payload: payload.payload,
        createdAt: payload.timestamp || Date.now(),
      };
      setDetail((prev) =>
        prev && prev.conversation.id === conversationId
          ? { ...prev, events: [...prev.events, compactEv] }
          : prev,
      );
      if (runId && payload.payload.trigger === "auto") {
        notify(
          `已自动压缩上下文（${String(payload.payload.ruleLabel || "按 Agent 规则")}）`,
        );
      }
    } else if (
      eventType === "tool.started" ||
      eventType === "tool.updated" ||
      eventType === "tool.completed" ||
      eventType === "tool.failed"
    ) {
      if (runId) {
        const liveEv: AgentHubEvent = {
          id: `live-${runId}-${eventType}-${payload.seq}-${payload.timestamp}-${Math.random().toString(36).slice(2, 6)}`,
          conversationId,
          runId,
          seq: payload.seq,
          eventType,
          payload: payload.payload,
          createdAt: payload.timestamp || Date.now(),
        };
        setLiveToolEventsByRun((prev) => ({
          ...prev,
          [runId]: [...(prev[runId] || []), liveEv],
        }));
      }
      const toolName = String(payload.payload.name || "").trim();
      if (toolName) {
        if (eventType === "tool.completed" || eventType === "tool.failed") {
          setLiveActivity("正在整理结果并继续思考…");
        } else {
          setLiveActivity(toolName);
        }
      }
    } else if (finished) {
      runIdRef.current = null;
      lastSeq.current = 0;
      earlyDeltasRef.current = [];
      lastThinkingSeq.current = 0;
      earlyThinkingRef.current = [];
      setActiveRunId(null);
      setActiveRunStartedAt(null);
      setStreamingText("");
      setStreamingThinking("");
      setLiveActivity(null);
      setLiveCompacting(null);
      if (runId) {
        setLiveToolEventsByRun((prev) => {
          if (!prev[runId]) return prev;
          const copy = { ...prev };
          delete copy[runId];
          return copy;
        });
      }
      if (payload.eventType === "run.failed" && payload.payload.errorMessage) {
        notify(String(payload.payload.errorMessage));
      }
      void loadDetail(conversationId).then((loaded) => {
        if (loaded && !dispatchedInsert && shouldAutoHandoff && payload.runId) {
          autoHandoffRunIdsRef.current.add(String(payload.runId));
          void approveAndRunExecutor(completedPlan, { auto: true });
        }
      });
    }
  });

  useEffect(() => {
    if (!native) return;
    const unsubStream = subscribeNative<AgentHubStreamEvent>(
      "agent-hub-event",
      ({ payload }) => onStreamEvent(payload),
    );
    const unsubList = subscribeNative<string>(
      "agent-hub-conversations-changed",
      ({ payload }) => void onMobileChange(payload).catch((e) => notify(String(e))),
    );
    return () => {
      unsubStream();
      unsubList();
    };
  }, []);

  function scrollTimelineToBottom(force = false) {
    if (!force && !isNearBottomRef.current) return;
    const apply = () => {
      const el = timelineRef.current;
      if (!el) return;
      if (force) {
        isNearBottomRef.current = true;
      } else if (!isNearBottomRef.current) {
        return;
      }
      el.scrollTop = el.scrollHeight;
      lastScrollTopRef.current = el.scrollTop;
    };
    apply();
    if (scrollRafRef.current !== null) {
      window.cancelAnimationFrame(scrollRafRef.current);
    }
    scrollRafRef.current = window.requestAnimationFrame(() => {
      scrollRafRef.current = null;
      apply();
    });
  }

  function handleTimelineScroll() {
    const el = timelineRef.current;
    if (!el) return;
    const gap = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (gap <= 80) {
      isNearBottomRef.current = true;
    } else if (el.scrollTop < lastScrollTopRef.current - 4) {
      isNearBottomRef.current = false;
    }
    lastScrollTopRef.current = el.scrollTop;
  }

  const liveToolCount = activeRunId
    ? (liveToolEventsByRun[activeRunId]?.length ?? 0)
    : 0;

  useEffect(() => {
    isNearBottomRef.current = true;
    scrollTimelineToBottom(true);
    return () => {
      if (scrollRafRef.current !== null) {
        window.cancelAnimationFrame(scrollRafRef.current);
        scrollRafRef.current = null;
      }
    };
  }, [selectedId, detail?.conversation.id]);

  useEffect(() => {
    scrollTimelineToBottom(false);
  }, [
    detail?.conversation.id,
    detail?.messages.length,
    detail?.runs.length,
    streamingText,
    streamingThinking,
    liveActivity,
    liveToolCount,
    pendingPerm?.requestId,
    activeRunId,
    input,
  ]);

  useEffect(() => {
    const container = timelineRef.current;
    const inner = timelineInnerRef.current;
    if (!container || typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => {
      if (isNearBottomRef.current) {
        container.scrollTop = container.scrollHeight;
        lastScrollTopRef.current = container.scrollTop;
      }
    });
    ro.observe(container);
    if (inner) ro.observe(inner);
    return () => ro.disconnect();
  }, [detail?.conversation.id]);

  function openCreateProjectModal() {
    setEditingProjectId(null);
    setProjectNameInput("");
    setProjectFolders([]);
    setProjectModalOpen(true);
  }

  function openEditProjectModal(proj: AgentHubProject) {
    setEditingProjectId(proj.id);
    setProjectNameInput(proj.name);
    const roots =
      proj.workspaceRoots && proj.workspaceRoots.length > 0
        ? proj.workspaceRoots
        : [proj.canonicalRoot];
    setProjectFolders(normalizeProjectFolders(roots));
    setProjectModalOpen(true);
  }

  async function pickProjectFolders() {
    if (!native) return;
    const chosen = await openDialog({
      directory: true,
      multiple: true,
      title: "选择源文件夹（可多选）",
    });
    if (!chosen) return;
    const picked = Array.isArray(chosen) ? chosen : [chosen];
    const next = normalizeProjectFolders([...projectFolders, ...picked]);
    setProjectFolders(next);
    if (!projectNameInput.trim() && next.length > 0) {
      setProjectNameInput(extractFolderName(next[0]));
    }
  }

  function promotePrimaryFolder(target: string) {
    setProjectFolders((prev) => [
      target,
      ...prev.filter((item) => item !== target),
    ]);
  }

  function removeProjectFolder(target: string) {
    setProjectFolders((prev) => prev.filter((item) => item !== target));
  }

  async function submitProjectModal() {
    const cleanName = projectNameInput.trim();
    const cleanFolders = normalizeProjectFolders(projectFolders);
    if (!cleanName || cleanFolders.length === 0 || savingProject) return;
    setSavingProject(true);
    try {
      const proj = await api.agentHubProjectUpsert({
        id: editingProjectId ?? undefined,
        name: cleanName,
        paths: cleanFolders,
      });
      await bootstrap();
      if (editingProjectId && detail?.project.id === proj.id && selectedId) {
        await loadDetail(selectedId);
      }
      setProjectModalOpen(false);
      if (editingProjectId) {
        notify(`已更新项目：${proj.name}`);
      } else {
        setNewConvProject(proj);
        setNewConvTitle("");
        notify(`已创建项目：${proj.name}`);
      }
    } catch (e) {
      notify(String(e));
    } finally {
      setSavingProject(false);
    }
  }

  async function confirmCreateConv() {
    if (!newConvProject) return;
    try {
      const chosen = resolveDefaultModelSelection(models, usagePrefsRef.current);
      const execChosen = resolveDefaultExecModelSelection(
        models,
        usagePrefsRef.current,
      );
      const conv = await api.agentHubConversationCreate(
        newConvProject.id,
        newConvTitle.trim() || "新共享会话",
        undefined,
        mode,
        chosen.connectionId,
        chosen.modelId || undefined,
        chosen.effort || undefined,
        chosen.fastMode,
        execChosen.connectionId,
        execChosen.modelId || undefined,
        execChosen.effort || undefined,
        execChosen.fastMode,
        Boolean(usagePrefsRef.current.defaultAutoHandoff),
      );
      const targetProjId = newConvProject.id;
      setNewConvProject(null);
      setNewConvTitle("");
      setCollapsedProjects((prev) => {
        if (!prev[targetProjId]) return prev;
        const next = { ...prev, [targetProjId]: false };
        try {
          localStorage.setItem(
            "perch_agent_hub_collapsed_projects",
            JSON.stringify(next),
          );
        } catch {
          // ignore
        }
        return next;
      });
      await refreshConversations();
      setSelectedId(conv.id);
      setParams({ c: conv.id });
    } catch (e) {
      notify(String(e));
    }
  }

  async function persistCollabPatch(patch: {
    mode?: string;
    execConnectionId?: string;
    execModelId?: string;
    execEffort?: string;
    execFastMode?: boolean;
    autoHandoff?: boolean;
  }) {
    if (patch.mode !== undefined) {
      modeRef.current = patch.mode;
      setMode(patch.mode);
    }
    if (patch.execConnectionId !== undefined) {
      execConnectionIdRef.current = patch.execConnectionId;
      setExecConnectionId(patch.execConnectionId);
    }
    if (patch.execModelId !== undefined) {
      execModelIdRef.current = patch.execModelId;
      setExecModelId(patch.execModelId);
    }
    if (patch.execEffort !== undefined) {
      execEffortRef.current = patch.execEffort;
      setExecEffort(patch.execEffort);
    }
    if (patch.execFastMode !== undefined) {
      execFastModeRef.current = patch.execFastMode;
      setExecFastMode(patch.execFastMode);
    }
    if (patch.autoHandoff !== undefined) {
      autoHandoffRef.current = patch.autoHandoff;
      setAutoHandoff(patch.autoHandoff);
    }
    if (!native || !detail) return;
    try {
      const updated = await api.agentHubConversationCollabSave({
        id: detail.conversation.id,
        mode: patch.mode,
        execConnectionId: patch.execConnectionId,
        execModelId: patch.execModelId,
        execEffort: patch.execEffort,
        execFastMode: patch.execFastMode,
        autoHandoff: patch.autoHandoff,
      });
      setDetail((prev) =>
        prev && prev.conversation.id === updated.id
          ? { ...prev, conversation: updated }
          : prev,
      );
    } catch (e) {
      notify(String(e));
    }
  }

  async function persistSelection(patch: {
    connectionId?: string;
    modelId?: string;
    effort?: string;
    fastMode?: boolean;
  }) {
    if (patch.connectionId !== undefined) {
      connectionIdRef.current = patch.connectionId;
      setConnectionId(patch.connectionId);
    }
    if (patch.modelId !== undefined) {
      modelIdRef.current = patch.modelId;
      setModelId(patch.modelId);
    }
    if (patch.effort !== undefined) {
      setEffort(patch.effort);
    }
    if (patch.fastMode !== undefined) {
      setFastMode(patch.fastMode);
    }
    const targetId = detail?.conversation.id ?? selectedId;
    if (!targetId) return;
    setConversations((prev) =>
      prev.map((c) =>
        c.id === targetId
          ? {
              ...c,
              ...(patch.connectionId !== undefined
                ? { activeConnectionId: patch.connectionId }
                : {}),
              ...(patch.modelId !== undefined
                ? { activeModelId: patch.modelId }
                : {}),
              ...(patch.effort !== undefined ? { activeEffort: patch.effort } : {}),
              ...(patch.fastMode !== undefined
                ? { activeFastMode: patch.fastMode }
                : {}),
            }
          : c,
      ),
    );
    setDetail((prev) =>
      prev && prev.conversation.id === targetId
        ? {
            ...prev,
            conversation: {
              ...prev.conversation,
              ...(patch.connectionId !== undefined
                ? { activeConnectionId: patch.connectionId }
                : {}),
              ...(patch.modelId !== undefined
                ? { activeModelId: patch.modelId }
                : {}),
              ...(patch.effort !== undefined ? { activeEffort: patch.effort } : {}),
              ...(patch.fastMode !== undefined
                ? { activeFastMode: patch.fastMode }
                : {}),
            },
          }
        : prev,
    );
    if (!native || !detail) return;
    try {
      const updated = await api.agentHubConversationSelectionSave({
        id: detail.conversation.id,
        connectionId: patch.connectionId,
        modelId: patch.modelId,
        effort: patch.effort,
        fastMode: patch.fastMode,
      });
      setDetail((prev) =>
        prev && prev.conversation.id === updated.id
          ? { ...prev, conversation: updated }
          : prev,
      );
      setConversations((prev) =>
        prev.map((c) => (c.id === updated.id ? { ...c, ...updated, nextSeq: c.nextSeq } : c)),
      );
    } catch (e) {
      notify(String(e));
    }
  }

  async function approveAndRunExecutor(
    planText: string,
    opts?: { auto?: boolean; messageId?: string },
  ) {
    if (!native || !selectedId) return;
    if (opts?.messageId) {
      setHandledPlanMsgIds((prev) => ({
        ...prev,
        [opts.messageId!]: "handed_off",
      }));
    }
    const targetConnId = execConnectionIdRef.current || connectionIdRef.current;
    const targetModelId = execModelIdRef.current || modelIdRef.current || undefined;
    const targetEffort = execEffortRef.current || effort || undefined;
    const targetFast = Boolean(execFastModeRef.current);
    try {
      await api.agentHubApprovePlan(selectedId, planText);
      void refreshConversations().catch((e) => notify(String(e)));
      const execModelObj = modelsRef.current.find(
        (m) => m.connectionId === targetConnId && m.id === targetModelId,
      );
      const execName =
        execModelObj?.displayName || targetModelId || targetConnId;
      notify(
        opts?.auto
          ? `方案已自动批准，正在交由 ${execName} 执行…`
          : `方案已批准，正在交由 ${execName} 执行…`,
      );
      await sendMessage(
        "implementing",
        "请严格按照上述已批准方案开始实现，并在完成后给出验证结果。",
        {
          connectionId: targetConnId,
          modelId: targetModelId,
          effort: targetEffort,
          fastMode: targetFast,
          conversationId: selectedId,
          bypassActiveCheck: Boolean(opts?.auto),
        },
      );
    } catch (e) {
      if (opts?.messageId) {
        setHandledPlanMsgIds((prev) => {
          const next = { ...prev };
          delete next[opts.messageId!];
          return next;
        });
      }
      notify(String(e));
    }
  }

  async function attachFiles(files: File[]) {
    if (!detail || !files.length) return;
    setUploadingAttachment(true);
    try {
      const added: AgentHubAttachment[] = [];
      for (const file of files) {
        const isImage = file.type.startsWith("image/");
        const fallbackName =
          file.name ||
          (isImage
            ? `pasted-image-${Date.now()}.${file.type.split("/")[1] || "png"}`
            : `file-${Date.now()}.bin`);
        const previewUrl = isImage ? URL.createObjectURL(file) : undefined;
        if (native) {
          const dataUrl = await readFileAsDataUrl(file);
          const saved = await api.agentHubSaveAttachment({
            conversationId: detail.conversation.id,
            fileName: fallbackName,
            mimeType: file.type || undefined,
            dataBase64: dataUrl,
          });
          added.push({ ...saved, previewUrl });
        } else {
          added.push({
            id: crypto.randomUUID(),
            name: fallbackName,
            path: fallbackName,
            mimeType: file.type || "application/octet-stream",
            size: file.size,
            isImage,
            previewUrl,
          });
        }
      }
      if (added.length) {
        setAttachments((prev) => [...prev, ...added]);
      }
    } catch (e) {
      notify(String(e));
    } finally {
      setUploadingAttachment(false);
    }
  }

  async function attachFromDialog() {
    if (!detail) return;
    if (!native) {
      fileInputRef.current?.click();
      return;
    }
    const chosen = await openDialog({
      multiple: true,
      title: "选择要附加的图片或文件",
    });
    if (!chosen) return;
    const paths = Array.isArray(chosen) ? chosen : [chosen];
    if (!paths.length) return;
    setUploadingAttachment(true);
    try {
      const added: AgentHubAttachment[] = [];
      for (const p of paths) {
        if (typeof p !== "string" || !p) continue;
        const saved = await api.agentHubSaveAttachment({
          conversationId: detail.conversation.id,
          fileName: fileNameFromPath(p),
          sourcePath: p,
        });
        added.push(saved);
      }
      if (added.length) {
        setAttachments((prev) => [...prev, ...added]);
      }
    } catch (e) {
      notify(String(e));
    } finally {
      setUploadingAttachment(false);
    }
  }

  function removeAttachment(id: string) {
    setAttachments((prev) => {
      const target = prev.find((a) => a.id === id);
      if (target) revokeAttachmentPreviews([target]);
      return prev.filter((a) => a.id !== id);
    });
  }

  async function sendMessage(
    overrideStage?: string,
    overrideText?: string,
    overrideTarget?: {
      connectionId: string;
      modelId?: string;
      effort?: string;
      fastMode?: boolean;
      conversationId?: string;
      bypassActiveCheck?: boolean;
    },
  ) {
    const convId = overrideTarget?.conversationId || detail?.conversation.id;
    if (!convId) return;
    if (activeRunId && !overrideTarget?.bypassActiveCheck) return;
    const text = (overrideText ?? input).trim();
    const pendingAtts = overrideText ? [] : attachments;
    if (!text && pendingAtts.length === 0) return;
    const savedInput = overrideText ? "" : input;
    if (!overrideText) {
      setInput("");
      setAttachments([]);
    }
    isNearBottomRef.current = true;
    scrollTimelineToBottom(true);
    const effectiveStage =
      overrideStage ??
      (modeRef.current === "direct" ? "implementing" : "planning");
    try {
      const payloadAtts = pendingAtts.map(
        ({ previewUrl: _preview, ...rest }) => rest,
      );
      const request = detailRequestRef.current;
      const runId = await api.agentHubSend({
        conversationId: convId,
        clientRequestId: crypto.randomUUID(),
        content: text,
        mode: modeRef.current,
        permissionMode: permMode,
        connectionId: overrideTarget?.connectionId || connectionId,
        modelId: overrideTarget
          ? overrideTarget.modelId
          : modelId || undefined,
        effort: overrideTarget
          ? overrideTarget.effort
          : effort || undefined,
        fastMode: overrideTarget ? overrideTarget.fastMode : fastMode,
        stage: effectiveStage,
        attachments: payloadAtts,
      });
      revokeAttachmentPreviews(pendingAtts);
      if (convId === selectedIdRef.current && request === detailRequestRef.current) {
        setActiveRunId(runId);
      }
    } catch (e) {
      notify(String(e));
      if (!overrideText) {
        setInput(savedInput);
        setAttachments(pendingAtts);
      }
    }
  }

  async function dispatchQueuedMessage(item: AgentHubQueuedMessage) {
    try {
      const payloadAtts = item.attachments.map(
        ({ previewUrl: _preview, ...rest }) => rest,
      );
      const request = detailRequestRef.current;
      const runId = await api.agentHubSend({
        conversationId: item.conversationId,
        clientRequestId: crypto.randomUUID(),
        content: item.content,
        mode: item.mode,
        permissionMode: item.permissionMode,
        connectionId: item.connectionId,
        modelId: item.modelId,
        effort: item.effort,
        fastMode: item.fastMode,
        stage: item.stage,
        attachments: payloadAtts,
      });
      revokeAttachmentPreviews(item.attachments);
      if (
        item.conversationId === selectedIdRef.current &&
        request === detailRequestRef.current
      ) {
        setActiveRunId(runId);
        setActiveRunStartedAt(Date.now());
      }
    } catch (e) {
      updateQueuedByConv((prev) => prependQueuedMessage(prev, item));
      notify(`排队消息发送失败：${String(e)}`);
    }
  }

  function enqueueDraftMessage() {
    const convId = detail?.conversation.id;
    if (!convId) return;
    const text = input.trim();
    if (!text && attachments.length === 0) return;
    const effectiveStage =
      modeRef.current === "direct" ? "implementing" : "planning";
    const item: AgentHubQueuedMessage = {
      id: crypto.randomUUID(),
      conversationId: convId,
      content: text,
      attachments: [...attachments],
      mode: modeRef.current,
      permissionMode: permMode,
      connectionId,
      modelId: modelId || undefined,
      effort: effort || undefined,
      fastMode,
      stage: effectiveStage,
      createdAt: Date.now(),
    };
    updateQueuedByConv((prev) => enqueueQueuedMessage(prev, item));
    setInput("");
    setAttachments([]);
    notify("已加入发送队列，当前完成后自动发送（可点「插入」立即发送）");
  }

  async function handleCompactContext(focus?: string) {
    if (!native || !detail || activeRunId) return;
    if (detail.messages.length < 2) {
      notify("当前对话消息较少，无需压缩上下文");
      return;
    }
    setContextPopoverOpen(false);
    try {
      const runId = await api.agentHubCompact({
        conversationId: detail.conversation.id,
        connectionId,
        modelId: modelId || undefined,
        focus: focus?.trim() || undefined,
        trigger: "manual",
      });
      if (detail.conversation.id === selectedIdRef.current) {
        setActiveRunId(runId);
        setActiveRunStartedAt(Date.now());
        setLiveCompacting({
          agentType: activeConnection?.agentType,
          ruleLabel: contextUsage.compactionRule.ruleLabel,
          trigger: "manual",
          startedAt: Date.now(),
        });
      }
      notify(`正在按 ${contextUsage.compactionRule.ruleLabel} 压缩上下文…`);
    } catch (e) {
      notify(`压缩上下文失败：${String(e)}`);
    }
  }

  function handleComposerSubmit() {
    if (uploadingAttachment) return;
    if (!activeRunId && attachments.length === 0) {
      const trimmed = input.trim();
      if (trimmed === "/compact" || trimmed.startsWith("/compact ")) {
        const focus = trimmed.slice("/compact".length).trim();
        setInput("");
        void handleCompactContext(focus || undefined);
        return;
      }
    }
    if (activeRunId) {
      enqueueDraftMessage();
    } else {
      void sendMessage();
    }
  }

  async function insertQueuedMessage(item: AgentHubQueuedMessage) {
    const convId = item.conversationId;
    if (insertingConvIds[convId]) return;
    const { item: extracted, next } = extractQueuedMessage(
      queuedByConvRef.current,
      convId,
      item.id,
    );
    if (!extracted) return;
    queuedByConvRef.current = next;
    setQueuedByConv(next);

    if (!activeRunId || convId !== selectedIdRef.current) {
      await dispatchQueuedMessage(extracted);
      return;
    }
    pendingInsertByConvRef.current[convId] = extracted;
    setConvInserting(convId, true);
    try {
      const cancelled = await api.agentHubCancel(activeRunId);
      if (!cancelled) {
        delete pendingInsertByConvRef.current[convId];
        setConvInserting(convId, false);
        await dispatchQueuedMessage(extracted);
      } else {
        notify("正在中断当前输出并插入新消息…");
      }
    } catch (e) {
      delete pendingInsertByConvRef.current[convId];
      setConvInserting(convId, false);
      updateQueuedByConv((prev) => prependQueuedMessage(prev, extracted));
      notify(`插入失败：${String(e)}`);
    }
  }

  function editQueuedItem(item: AgentHubQueuedMessage) {
    updateQueuedByConv((prev) =>
      removeQueuedMessage(prev, item.conversationId, item.id),
    );
    setInput((prev) =>
      prev.trim() ? `${item.content}\n${prev}` : item.content,
    );
    if (item.attachments.length > 0) {
      setAttachments((prev) => [...prev, ...item.attachments]);
    }
    window.requestAnimationFrame(() => textareaRef.current?.focus());
  }

  function removeQueuedItem(item: AgentHubQueuedMessage) {
    revokeAttachmentPreviews(item.attachments);
    updateQueuedByConv((prev) =>
      removeQueuedMessage(prev, item.conversationId, item.id),
    );
  }

  function clearConversationQueue(convId: string) {
    const list = queuedByConvRef.current[convId] || [];
    for (const item of list) {
      revokeAttachmentPreviews(item.attachments);
    }
    updateQueuedByConv((prev) => {
      if (!prev[convId]) return prev;
      const copy = { ...prev };
      delete copy[convId];
      return copy;
    });
  }

  async function stopRun() {
    if (!activeRunId) return;
    const convId = selectedIdRef.current;
    manualStoppedRunIdsRef.current.add(activeRunId);
    if (convId && pendingInsertByConvRef.current[convId]) {
      const item = pendingInsertByConvRef.current[convId];
      delete pendingInsertByConvRef.current[convId];
      setConvInserting(convId, false);
      updateQueuedByConv((prev) => prependQueuedMessage(prev, item));
    }
    try {
      await api.agentHubCancel(activeRunId);
      const hasQueue = Boolean(convId && (queuedByConvRef.current[convId]?.length ?? 0) > 0);
      notify(
        hasQueue
          ? "正在停止当前 Agent 进程…队列消息已暂停自动发送"
          : "正在停止当前 Agent 进程…",
      );
    } catch (e) {
      manualStoppedRunIdsRef.current.delete(activeRunId);
      notify(String(e));
    }
  }

  async function refreshUsage() {
    if (!native) return;
    setRefreshingUsage(true);
    try {
      const snaps = await api.agentHubUsageRefresh();
      setUsage(snaps);
      const conns = await api.agentHubConnectionsList();
      setConnections(conns);
      notify("已刷新只读用量");
    } catch (e) {
      notify(String(e));
    } finally {
      setRefreshingUsage(false);
    }
  }

  async function refreshUsageOne(connId: string) {
    if (!native) return;
    setRefreshingUsageId(connId);
    try {
      const snaps = await api.agentHubUsageRefresh(connId);
      setUsage(snaps);
      const conns = await api.agentHubConnectionsList();
      setConnections(conns);
    } catch (e) {
      notify(String(e));
    } finally {
      setRefreshingUsageId(null);
    }
  }

  async function toggleGlobalStatusbar(next: boolean) {
    if (!native) return;
    try {
      const saved = await api.agentHubUsagePreferencesSave({
        ...usagePrefs,
        showInGlobalStatusbar: next,
      });
      setUsagePrefs(saved);
    } catch (e) {
      notify(String(e));
    }
  }

  function toggleProjectCollapse(projectId: string) {
    setCollapsedProjects((prev) => {
      const next = { ...prev, [projectId]: !prev[projectId] };
      try {
        localStorage.setItem(
          "perch_agent_hub_collapsed_projects",
          JSON.stringify(next),
        );
      } catch {
        // ignore
      }
      return next;
    });
  }

  async function toggleShowArchived() {
    const next = !showArchived;
    setShowArchived(next);
    showArchivedRef.current = next;
    setContextMenu(null);
    setMoveSubmenuOpen(false);
    await bootstrap(next);
  }

  async function togglePinConversation(conv: AgentHubConversation) {
    if (!native) return;
    try {
      await api.agentHubConversationPin(conv.id, !conv.pinned);
      await refreshConversations();
      if (detail?.conversation.id === conv.id) {
        await loadDetail(conv.id);
      }
    } catch (e) {
      notify(String(e));
    }
  }

  async function toggleArchiveConversation(
    conv: AgentHubConversation,
    archived: boolean,
  ) {
    if (!native) return;
    try {
      await api.agentHubArchiveConversation(conv.id, archived);
      const list = await refreshConversations();
      if (archived && !showArchivedRef.current && selectedId === conv.id) {
        const fallback = list.find((c) => c.id !== conv.id && !c.archived);
        const nextId = fallback?.id || "";
        setSelectedId(nextId);
        setParams(nextId ? { c: nextId } : {});
        if (!nextId) setDetail(null);
      }
      notify(archived ? `已归档会话：${conv.title}` : `已恢复会话：${conv.title}`);
    } catch (e) {
      notify(String(e));
    }
  }

  async function moveConversation(conv: AgentHubConversation, targetProject: AgentHubProject) {
    if (!native || conv.projectId === targetProject.id) return;
    try {
      await api.agentHubConversationMove(conv.id, targetProject.id);
      await bootstrap();
      if (selectedId === conv.id) {
        await loadDetail(conv.id);
      }
      notify(`已移至项目：${targetProject.name}`);
    } catch (e) {
      notify(String(e));
    }
  }

  async function submitRenameConversation() {
    if (!renamingConv) return;
    const clean = renameTitleInput.trim();
    if (!clean) return;
    try {
      await api.agentHubRenameConversation(renamingConv.id, clean);
      setRenamingConv(null);
      setRenameTitleInput("");
      await refreshConversations();
      if (detail?.conversation.id === renamingConv.id) {
        await loadDetail(renamingConv.id);
      }
    } catch (e) {
      notify(String(e));
    }
  }

  async function togglePinProject(proj: AgentHubProject) {
    if (!native) return;
    try {
      await api.agentHubProjectPin(proj.id, !proj.pinned);
      await bootstrap();
    } catch (e) {
      notify(String(e));
    }
  }

  async function toggleArchiveProject(proj: AgentHubProject, archived: boolean) {
    if (!native) return;
    try {
      await api.agentHubProjectArchive(proj.id, archived);
      await bootstrap();
      if (
        archived &&
        !showArchivedRef.current &&
        detail?.project.id === proj.id
      ) {
        setSelectedId("");
        setParams({});
        setDetail(null);
      }
      notify(archived ? `已归档项目：${proj.name}` : `已恢复项目：${proj.name}`);
    } catch (e) {
      notify(String(e));
    }
  }

  async function confirmDeleteTarget() {
    if (!deleteConfirm || deletingTarget) return;
    setDeletingTarget(true);
    try {
      if (deleteConfirm.kind === "conversation") {
        clearConversationQueue(deleteConfirm.conv.id);
        delete pendingInsertByConvRef.current[deleteConfirm.conv.id];
        setConvInserting(deleteConfirm.conv.id, false);
        await api.agentHubConversationDelete(deleteConfirm.conv.id);
        const list = await refreshConversations();
        if (selectedId === deleteConfirm.conv.id) {
          const fallback = list.find((c) => !c.archived) || list[0];
          const nextId = fallback?.id || "";
          setSelectedId(nextId);
          setParams(nextId ? { c: nextId } : {});
          if (!nextId) setDetail(null);
        }
        notify(`已删除会话：${deleteConfirm.conv.title}`);
      } else {
        await api.agentHubProjectDelete(deleteConfirm.project.id);
        const nextProjs = await api.agentHubProjectsList(showArchivedRef.current);
        const nextConvs = await refreshConversations();
        setProjects(nextProjs);
        if (detail?.project.id === deleteConfirm.project.id) {
          const fallback = nextConvs.find((c) => !c.archived) || nextConvs[0];
          const nextId = fallback?.id || "";
          setSelectedId(nextId);
          setParams(nextId ? { c: nextId } : {});
          if (!nextId) setDetail(null);
        }
        notify(`已删除项目：${deleteConfirm.project.name}`);
      }
      setDeleteConfirm(null);
    } catch (e) {
      notify(String(e));
    } finally {
      setDeletingTarget(false);
    }
  }

  function openConversationContextMenu(
    e: React.MouseEvent,
    conv: AgentHubConversation,
    project: AgentHubProject,
  ) {
    e.preventDefault();
    e.stopPropagation();
    setMoveSubmenuOpen(false);
    setContextMenu({
      kind: "conversation",
      conv,
      project,
      x: e.clientX,
      y: e.clientY,
    });
  }

  function openProjectContextMenu(
    e: React.MouseEvent,
    project: AgentHubProject,
  ) {
    e.preventDefault();
    e.stopPropagation();
    setMoveSubmenuOpen(false);
    setContextMenu({
      kind: "project",
      project,
      x: e.clientX,
      y: e.clientY,
    });
  }

  const groupedConversations = useMemo(() => {
    const map = new Map<string, SidebarConversation[]>();
    for (const c of conversations) {
      if (showArchived ? !c.archived : c.archived) {
        // 归档视图下允许在已归档项目里查看全部会话
        const owner = projects.find((p) => p.id === c.projectId);
        if (!(showArchived && owner?.archived)) continue;
      }
      const list = map.get(c.projectId) || [];
      list.push(c);
      map.set(c.projectId, list);
    }
    for (const [pid, list] of map.entries()) {
      map.set(pid, sortPinnedItems(list));
    }
    return map;
  }, [conversations, projects, showArchived]);

  const visibleProjects = useMemo(() => {
    const sorted = sortPinnedItems(projects);
    if (!showArchived) return sorted.filter((p) => !p.archived);
    return sorted.filter(
      (p) => p.archived || (groupedConversations.get(p.id)?.length ?? 0) > 0,
    );
  }, [projects, groupedConversations, showArchived]);

  const activeMoveTargets = useMemo(() => {
    if (!contextMenu || contextMenu.kind !== "conversation") return [];
    return sortPinnedItems(
      projects.filter(
        (p) => !p.archived && p.id !== contextMenu.conv.projectId,
      ),
    );
  }, [projects, contextMenu]);
  const activeBinding = useMemo(
    () =>
      detail?.bindings.find(
        (b) => b.connectionId === connectionId && b.status === "active",
      ),
    [detail, connectionId],
  );

  const runsById = useMemo(() => {
    const map = new Map<string, AgentHubRun>();
    for (const r of detail?.runs || []) {
      map.set(r.id, r);
    }
    return map;
  }, [detail?.runs]);

  const userMessageRunMap = useMemo(() => {
    const map = new Map<string, AgentHubRun>();
    const msgs = detail?.messages || [];
    const nonCompactRuns = (detail?.runs || [])
      .filter((r) => r.stage !== "compacting")
      .sort((a, b) => a.startedAt - b.startedAt);

    for (let i = 0; i < msgs.length; i += 1) {
      const msg = msgs[i];
      if (msg.role !== "user") continue;
      if (msg.runId && runsById.has(msg.runId)) {
        map.set(msg.id, runsById.get(msg.runId)!);
        continue;
      }
      // 历史用户消息无 runId 时，优先匹配下一条用户消息之前的首条助手回复所属 run
      let matched: AgentHubRun | undefined;
      for (let j = i + 1; j < msgs.length; j += 1) {
        const next = msgs[j];
        if (next.role === "user") break;
        if (next.role === "assistant" && next.runId && runsById.has(next.runId)) {
          matched = runsById.get(next.runId);
          break;
        }
      }
      if (!matched) {
        const nextUserTs = (() => {
          for (let j = i + 1; j < msgs.length; j += 1) {
            if (msgs[j].role === "user") return msgs[j].createdAt;
          }
          return Number.POSITIVE_INFINITY;
        })();
        matched = nonCompactRuns.find(
          (r) =>
            r.startedAt >= msg.createdAt - 5_000 &&
            r.startedAt <= nextUserTs + 2_000,
        );
      }
      if (matched) map.set(msg.id, matched);
    }
    return map;
  }, [detail?.messages, detail?.runs, runsById]);

  const toolsByRunId = useMemo(() => {
    const map = new Map<string, AgentHubEvent[]>();
    for (const ev of detail?.events || []) {
      if (
        (ev.eventType === "tool.started" ||
          ev.eventType === "tool.updated" ||
          ev.eventType === "tool.completed" ||
          ev.eventType === "tool.failed") &&
        ev.runId
      ) {
        const list = map.get(ev.runId) || [];
        list.push(ev);
        map.set(ev.runId, list);
      }
    }
    for (const [rid, liveList] of Object.entries(liveToolEventsByRun)) {
      if (!liveList.length) continue;
      const base = map.get(rid) || [];
      map.set(rid, [...base, ...liveList]);
    }
    return map;
  }, [detail?.events, liveToolEventsByRun]);

  const compactedRunIds = useMemo(() => {
    const set = new Set<string>();
    for (const ev of detail?.events || []) {
      if (ev.eventType === "context.compacted" && ev.runId) {
        set.add(ev.runId);
      }
    }
    return set;
  }, [detail?.events]);

  const modelDisplayMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const m of models) {
      map.set(`${m.connectionId}::${m.id}`, m.displayName);
    }
    return map;
  }, [models]);

  const activeRun = activeRunId ? runsById.get(activeRunId) : undefined;
  const activeQueue = detail ? queuedByConv[detail.conversation.id] || [] : [];
  const isInsertingActive = Boolean(
    detail && insertingConvIds[detail.conversation.id],
  );

  const activeInteractivePrompt = useMemo(() => {
    if (!detail || detail.messages.length === 0) return null;
    const latest = detail.messages[detail.messages.length - 1];
    if (latest.role !== "assistant") return null;
    if (selectedConversation?.prompt?.sourceMessageId === latest.id) {
      return selectedConversation.prompt;
    }
    const runEvents = latest.runId ? toolsByRunId.get(latest.runId) : undefined;
    return extractInteractiveQuestions({ latestMessage: latest, runEvents });
  }, [detail, toolsByRunId, selectedConversation?.prompt]);

  const attentionById = useMemo(() => {
    const labels = new Map<string, "待审批" | "待确认">();
    for (const c of conversations) {
      const label = conversationAttention(c, dismissedPromptMsgIds, Boolean(queuedByConv[c.id]?.length));
      if (label) labels.set(c.id, label);
    }
    return labels;
  }, [conversations, dismissedPromptMsgIds, queuedByConv]);

  const showInteractiveCard = Boolean(
    !activeRunId &&
      activeQueue.length === 0 &&
      activeInteractivePrompt &&
      !dismissedPromptMsgIds[activeInteractivePrompt.sourceMessageId],
  );

  useEffect(() => {
    if (!activeRunId) {
      setLiveElapsedSec(0);
      return;
    }
    const startMs = activeRun?.startedAt ?? activeRunStartedAt ?? Date.now();
    const update = () => {
      const now = Date.now();
      setNowTickMs(now);
      setLiveElapsedSec(Math.max(0, Math.floor((now - startMs) / 1000)));
    };
    update();
    const timer = window.setInterval(update, 1000);
    return () => window.clearInterval(timer);
  }, [activeRunId, activeRun?.startedAt, activeRunStartedAt]);

  function copyMessageText(msgId: string, text: string, tip?: string) {
    void navigator.clipboard?.writeText(text).then(() => {
      setCopiedMsgId(msgId);
      window.setTimeout(() => {
        setCopiedMsgId((prev) => (prev === msgId ? null : prev));
      }, 1500);
      if (tip) notify(tip);
    });
  }

  function quoteReplyToInput(text: string) {
    const snippet = text
      .trim()
      .split("\n")
      .slice(0, 3)
      .map((line) => `> ${line.slice(0, 120)}`)
      .join("\n");
    setInput((prev) => (prev.trim() ? `${prev}\n\n${snippet}\n\n` : `${snippet}\n\n`));
    window.requestAnimationFrame(() => textareaRef.current?.focus());
  }

  function shareMessageAsMarkdown(msg: AgentHubMessage, authorLabel: string) {
    const timeText = formatMessageTimestamp(msg.createdAt);
    const header = timeText ? `### ${authorLabel} · ${timeText}` : `### ${authorLabel}`;
    copyMessageText(msg.id, `${header}\n\n${msg.content}`, "已复制 Markdown 供分享");
  }

  const activeConnection = useMemo(
    () => connections.find((c) => c.id === connectionId),
    [connections, connectionId],
  );

  const displayConvTokenStats = useMemo(() => {
    if (!detail) return null;
    if (convTokenStats && convTokenStats.conversationId === detail.conversation.id) {
      return convTokenStats;
    }
    return computeFallbackConversationTokenStats(detail, connections);
  }, [detail, convTokenStats, connections]);

  const contextUsage = useMemo(
    () =>
      computeConversationContextUsage({
        runs: detail?.runs,
        messages: detail?.messages,
        constraints: detail?.conversation.pinnedConstraints,
        acceptedPlanMd: detail?.conversation.acceptedPlanMd,
        draftInput: input,
        modelId: modelId || detail?.conversation.activeModelId,
        agentType: activeConnection?.agentType,
      }),
    [
      detail?.runs,
      detail?.messages,
      detail?.conversation.pinnedConstraints,
      detail?.conversation.acceptedPlanMd,
      detail?.conversation.activeModelId,
      input,
      modelId,
      activeConnection?.agentType,
    ],
  );

  const contextToneClass =
    contextUsage.percent >= 90
      ? "tone-danger"
      : contextUsage.percent >= 70
        ? "tone-warn"
        : "";
  const contextRingRadius = 7;
  const contextRingCircumference = 2 * Math.PI * contextRingRadius;
  const contextRingDashOffset =
    contextRingCircumference * (1 - contextUsage.percent / 100);

  function openContextPopoverHover() {
    if (contextHoverTimerRef.current !== null) {
      window.clearTimeout(contextHoverTimerRef.current);
      contextHoverTimerRef.current = null;
    }
    setContextPopoverOpen(true);
  }

  function closeContextPopoverHover() {
    if (contextHoverTimerRef.current !== null) {
      window.clearTimeout(contextHoverTimerRef.current);
    }
    contextHoverTimerRef.current = window.setTimeout(() => {
      setContextPopoverOpen(false);
      contextHoverTimerRef.current = null;
    }, 120);
  }

  return (
    <div className="ah-shell">
      <div className={`ah-workspace ${showInspector ? "with-inspector" : ""}`}>
        {/* 左栏：项目与共享会话 */}
        <aside className="ah-sidebar" aria-label="项目与共享会话">
          <div className="ah-pane-head">
            <h2>{showArchived ? "已归档" : "Agent Hub"}</h2>
            <div style={{ display: "inline-flex", alignItems: "center", gap: 4 }}>
              <button
                type="button"
                className={`ah-icon-btn ${showArchived ? "active" : ""}`}
                title={showArchived ? "返回活跃项目与会话" : "查看已归档项目与会话"}
                aria-label={showArchived ? "返回活跃项目与会话" : "查看已归档"}
                onClick={() => void toggleShowArchived()}
              >
                <Archive size={15} />
              </button>
              <button
                type="button"
                className="ah-icon-btn"
                title="创建项目"
                aria-label="创建项目"
                onClick={openCreateProjectModal}
              >
                <FolderPlus size={16} />
              </button>
            </div>
          </div>
          <div
            className="ah-sidebar-scroll"
            onScroll={() => {
              if (contextMenu) {
                setContextMenu(null);
                setMoveSubmenuOpen(false);
              }
            }}
          >
            {visibleProjects.length === 0 ? (
              <div className="ah-empty" style={{ padding: 16 }}>
                <div>
                  <p className="muted" style={{ fontSize: 12.5 }}>
                    {showArchived
                      ? "暂无已归档的项目或会话"
                      : "尚未绑定本地项目目录"}
                  </p>
                  {!showArchived && (
                    <button
                      type="button"
                      className="primary"
                      onClick={openCreateProjectModal}
                    >
                      <FolderPlus size={14} /> 创建项目
                    </button>
                  )}
                </div>
              </div>
            ) : (
              visibleProjects.map((p) => {
                const list = groupedConversations.get(p.id) || [];
                const roots =
                  p.workspaceRoots && p.workspaceRoots.length > 0
                    ? p.workspaceRoots
                    : [p.canonicalRoot];
                const isProjCtxActive =
                  contextMenu?.kind === "project" &&
                  contextMenu.project.id === p.id;
                const isCollapsed = Boolean(collapsedProjects[p.id]);
                const waitingCount = isCollapsed ? list.filter((c) => attentionById.has(c.id)).length : 0;
                return (
                  <div key={p.id} className="ah-project-group">
                    <div
                      className={`ah-project-row ${isProjCtxActive ? "context-active" : ""} ${p.archived ? "is-archived" : ""}`}
                      onContextMenu={(e) => openProjectContextMenu(e, p)}
                    >
                      <button
                        type="button"
                        className="ah-project-toggle"
                        aria-expanded={!isCollapsed}
                        title={`${roots.join("\n")}\n点击${isCollapsed ? "展开" : "折叠"}会话列表`}
                        onClick={() => toggleProjectCollapse(p.id)}
                      >
                        <span className="ah-project-folder-icon" aria-hidden="true">
                          {isCollapsed ? (
                            <Folder size={14} />
                          ) : (
                            <FolderOpen size={14} />
                          )}
                        </span>
                        <span className="ah-project-name-text">{p.name}</span>
                        {roots.length > 1 && (
                          <span className="ah-project-folder-count">
                            {roots.length}
                          </span>
                        )}
                        {waitingCount > 0 ? (
                          <span className="ah-attention">{waitingCount} 待处理</span>
                        ) : isCollapsed && list.length > 0 && (
                          <span className="ah-project-conv-count">
                            {list.length} 条
                          </span>
                        )}
                      </button>
                      <span className="ah-project-actions">
                        <button
                          type="button"
                          className="ah-row-action-btn ah-hover-action"
                          title={p.archived ? "恢复项目" : "归档项目"}
                          aria-label={p.archived ? `恢复项目 ${p.name}` : `归档项目 ${p.name}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            void toggleArchiveProject(p, !p.archived);
                          }}
                        >
                          {p.archived ? <ArchiveRestore size={12} /> : <Archive size={12} />}
                        </button>
                        <button
                          type="button"
                          className={`ah-row-action-btn ah-hover-action ${p.pinned ? "pinned" : ""}`}
                          title={p.pinned ? "取消置顶项目" : "置顶项目"}
                          aria-label={p.pinned ? `取消置顶项目 ${p.name}` : `置顶项目 ${p.name}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            void togglePinProject(p);
                          }}
                        >
                          <Pin size={12} />
                        </button>
                        <button
                          type="button"
                          className="ah-row-action-btn ah-hover-action"
                          title="编辑项目名称与文件夹"
                          aria-label={`编辑项目 ${p.name}`}
                          onClick={(e) => {
                            e.stopPropagation();
                            openEditProjectModal(p);
                          }}
                        >
                          <Pencil size={12} />
                        </button>
                        {!p.archived && (
                          <button
                            type="button"
                            className="ah-row-action-btn always-show"
                            title={`在 ${p.name} 新建共享会话`}
                            aria-label={`在 ${p.name} 新建共享会话`}
                            onClick={(e) => {
                              e.stopPropagation();
                              setNewConvProject(p);
                              setNewConvTitle("");
                            }}
                          >
                            <Plus size={13} />
                          </button>
                        )}
                      </span>
                    </div>
                    {!isCollapsed &&
                      list.map((c) => {
                      const attention = attentionById.get(c.id);
                      const statusLabel =
                        c.status === "planning"
                          ? "规划中"
                          : c.status === "implementing"
                            ? "实现中"
                            : c.status === "awaiting_plan_approval"
                              ? "待确认方案"
                              : c.status === "paused"
                                ? "已暂停"
                                : "就绪";
                      const isCtxActive =
                        contextMenu?.kind === "conversation" &&
                        contextMenu.conv.id === c.id;
                      return (
                        <div
                          key={c.id}
                          className={`ah-conv-row ${c.id === selectedId ? "active" : ""} ${isCtxActive ? "context-active" : ""}`}
                          onContextMenu={(e) => openConversationContextMenu(e, c, p)}
                        >
                          <button
                            type="button"
                            className="ah-conv-main"
                            title={`${c.title} · ${attention && c.status !== "awaiting_plan_approval" ? attention : statusLabel}`}
                            onClick={() => {
                              setSelectedId(c.id);
                              setParams({ c: c.id });
                            }}
                          >
                            <span className="ah-conv-icon" aria-hidden="true">
                              <ProviderIcon
                                agentType={
                                  connections.find(
                                    (conn) => conn.id === c.activeConnectionId,
                                  )?.agentType ||
                                  c.activeConnectionId ||
                                  "codex"
                                }
                                size={13}
                              />
                            </span>
                            <span className="ah-conv-title">{c.title}</span>
                            {attention ? (
                              <span className={`ah-attention ${attention === "待审批" ? "is-approval" : "is-confirmation"}`}>
                                {attention}
                              </span>
                            ) : c.status !== "ready" && (
                              <span
                                className={`ah-conv-status-dot status-${c.status}`}
                                aria-label={statusLabel}
                                title={statusLabel}
                              />
                            )}
                          </button>
                          <span className="ah-conv-actions">
                            <button
                              type="button"
                              className="ah-row-action-btn"
                              title={c.archived ? "取消归档" : "归档"}
                              aria-label={c.archived ? `取消归档 ${c.title}` : `归档 ${c.title}`}
                              onClick={(e) => {
                                e.stopPropagation();
                                void toggleArchiveConversation(c, !c.archived);
                              }}
                            >
                              {c.archived ? (
                                <ArchiveRestore size={12} />
                              ) : (
                                <Archive size={12} />
                              )}
                            </button>
                            <button
                              type="button"
                              className={`ah-row-action-btn ${c.pinned ? "pinned" : ""}`}
                              title={c.pinned ? "取消置顶" : "置顶"}
                              aria-label={c.pinned ? `取消置顶 ${c.title}` : `置顶 ${c.title}`}
                              onClick={(e) => {
                                e.stopPropagation();
                                void togglePinConversation(c);
                              }}
                            >
                              <Pin size={12} />
                            </button>
                          </span>
                        </div>
                      );
                    })}
                  </div>
                );
              })
            )}
          </div>
        </aside>

        {/* 中栏：共享会话时间线 + 输入区 */}
        <section className="ah-main" aria-label="共享会话">
          {!detail ? (
            <div className="ah-empty">
              <div>
                <h3>一个项目，一条共享会话</h3>
                <p className="muted" style={{ fontSize: 13 }}>
                  在左侧添加本地项目并新建会话，直接调度本机已登录的 Codex、Claude Code、OpenCode、DSH、Antigravity、Grok。
                </p>
              </div>
            </div>
          ) : (
            <>
              <header className="ah-pane-head ah-conv-header">
                <div className="ah-conv-header-row">
                  <div className="ah-conv-header-left">
                  <h2 title={detail.conversation.title}>{detail.conversation.title}</h2>
                  {detail.git.isGit && detail.git.branch && (
                    <span className="ah-tag">
                      <GitBranch size={11} style={{ marginRight: 4 }} />
                      {detail.git.branch}
                    </span>
                  )}
                  {activeBinding && (
                    <span
                      className="ah-tag"
                      title={`原生会话：${activeBinding.nativeSessionId}`}
                    >
                      已绑定 · seq {activeBinding.acknowledgedSeq}
                    </span>
                  )}
                  {displayConvTokenStats && displayConvTokenStats.totalTokens > 0 && (
                    <Popover.Root
                      open={tokenPopoverOpen}
                      onOpenChange={setTokenPopoverOpen}
                    >
                      <Popover.Trigger asChild>
                        <button
                          type="button"
                          className={`ah-header-token-pill${tokenPopoverOpen ? " active" : ""}`}
                          aria-label={`当前会话总计消耗 ${displayConvTokenStats.totalTokens.toLocaleString()} tokens`}
                          title="点击查看各 Agent 原生会话总 Token 消耗明细"
                        >
                          <Coins size={11} aria-hidden="true" />
                          <span>
                            总计 {formatCompactTokens(displayConvTokenStats.totalTokens)}
                          </span>
                          {displayConvTokenStats.agentCount > 1 && (
                            <span className="ah-header-token-agents">
                              · {displayConvTokenStats.agentCount} Agent
                            </span>
                          )}
                        </button>
                      </Popover.Trigger>
                      <Popover.Portal>
                        <Popover.Content
                          className="ah-header-token-popover"
                          side="bottom"
                          align="start"
                          sideOffset={8}
                        >
                          <div className="ah-token-pop-head">
                            <strong>会话实际总消耗</strong>
                            <button
                              type="button"
                              className="ah-choice-icon-btn"
                              disabled={!native || loadingTokenStats}
                              title="重新从各 Agent 原生会话拉取最新用量"
                              aria-label="刷新会话 token 统计"
                              onClick={() =>
                                void loadConversationTokenStats(detail.conversation.id)
                              }
                            >
                              <RefreshCw
                                size={12}
                                className={loadingTokenStats ? "ah-spin" : undefined}
                              />
                            </button>
                          </div>

                          <div className="ah-token-pop-total">
                            <span className="ah-token-pop-num">
                              {displayConvTokenStats.totalTokens.toLocaleString()} tokens
                            </span>
                            {displayConvTokenStats.totalCostUsd ? (
                              <span className="ah-token-pop-cost">
                                ${displayConvTokenStats.totalCostUsd.toFixed(4)}
                              </span>
                            ) : null}
                          </div>

                          <div className="ah-token-pop-sub">
                            <span>
                              输入 {formatCompactTokens(displayConvTokenStats.totalInputTokens)}
                            </span>
                            {displayConvTokenStats.totalCachedTokens !== null &&
                              displayConvTokenStats.totalCachedTokens !== undefined && (
                                <span>
                                  · 缓存{" "}
                                  {formatCompactTokens(
                                    displayConvTokenStats.totalCachedTokens,
                                  )}
                                  {displayConvTokenStats.totalInputTokens > 0
                                    ? ` (${Math.min(
                                        100,
                                        Math.round(
                                          (displayConvTokenStats.totalCachedTokens /
                                            displayConvTokenStats.totalInputTokens) *
                                            100,
                                        ),
                                      )}%)`
                                    : ""}
                                </span>
                              )}
                            <span>
                              · 输出{" "}
                              {formatCompactTokens(displayConvTokenStats.totalOutputTokens)}
                            </span>
                          </div>

                          {displayConvTokenStats.handoffOverheadTokens > 0 && (
                            <div className="ah-token-handoff-note">
                              跨 Agent 切换携带上下文约{" "}
                              {formatCompactTokens(
                                displayConvTokenStats.handoffOverheadTokens,
                              )}{" "}
                              tokens（已按各原生会话实际计入总消耗）
                            </div>
                          )}

                          <div className="ah-token-agent-list">
                            {displayConvTokenStats.byAgent.map((agent) => {
                              const sourceLabel =
                                agent.source === "native_session"
                                  ? "原生会话"
                                  : agent.source === "run_usage"
                                    ? "运行统计"
                                    : "估算";
                              const hitRate =
                                agent.cachedInputTokens !== null &&
                                agent.cachedInputTokens !== undefined &&
                                agent.inputTokens > 0
                                  ? Math.min(
                                      100,
                                      Math.round(
                                        (agent.cachedInputTokens / agent.inputTokens) * 100,
                                      ),
                                    )
                                  : null;
                              return (
                                <div
                                  key={`${agent.connectionId}::${agent.agentType}`}
                                  className="ah-token-agent-row"
                                >
                                  <div className="ah-token-agent-top">
                                    <span className="ah-token-agent-name">
                                      <ProviderIcon agentType={agent.agentType} size={13} />
                                      <span>{agent.displayName}</span>
                                      <span
                                        className={`ah-token-source-chip src-${agent.source}`}
                                      >
                                        {sourceLabel}
                                      </span>
                                    </span>
                                    <strong className="ah-token-agent-val">
                                      {formatCompactTokens(agent.totalTokens)}
                                    </strong>
                                  </div>
                                  <div className="ah-token-agent-meta">
                                    <span>输入 {formatCompactTokens(agent.inputTokens)}</span>
                                    {agent.cachedInputTokens !== null &&
                                      agent.cachedInputTokens !== undefined && (
                                        <span>
                                          缓存 {formatCompactTokens(agent.cachedInputTokens)}
                                          {hitRate !== null ? ` (${hitRate}%)` : ""}
                                        </span>
                                      )}
                                    <span>输出 {formatCompactTokens(agent.outputTokens)}</span>
                                    {agent.latestContextTokens > 0 && (
                                      <span>
                                        上下文 {formatCompactTokens(agent.latestContextTokens)}
                                      </span>
                                    )}
                                  </div>
                                </div>
                              );
                            })}
                          </div>
                        </Popover.Content>
                      </Popover.Portal>
                    </Popover.Root>
                  )}
                </div>

                <div className="ah-conv-header-right">
                  <div className="ah-mode-segment" role="group" aria-label="协作模式">
                    {MODE_OPTIONS.map((opt) => (
                      <button
                        key={opt.value}
                        type="button"
                        className={`ah-mode-seg-btn${mode === opt.value ? " active" : ""}`}
                        onClick={() => void persistCollabPatch({ mode: opt.value })}
                      >
                        {opt.label}
                      </button>
                    ))}
                  </div>

                  <div className="ah-conv-header-actions">
                    <button
                      type="button"
                      className="ah-icon-btn"
                      title="归档会话"
                      onClick={() => {
                        void api
                          .agentHubArchiveConversation(detail.conversation.id, true)
                          .then(() => bootstrap())
                          .catch((e) => notify(String(e)));
                      }}
                    >
                      <Archive size={15} />
                    </button>
                    <button
                      type="button"
                      className="ah-icon-btn"
                      title={showInspector ? "收起任务详情" : "展开任务详情"}
                      onClick={() => setShowInspector((v) => !v)}
                    >
                      <PanelRight size={16} />
                    </button>
                  </div>
                </div>
                </div>

                {mode === "plan_and_implement" && (
                  <div className="ah-collab-bar" aria-label="规划并实现配置">
                    <span className="ah-collab-bar-label">执行阶段</span>
                    <ModelAgentPicker
                      variant="inline"
                      roleBadge="执行"
                      side="bottom"
                      connections={connections}
                      models={models}
                      selectedConnectionId={execConnectionId}
                      selectedModelId={execModelId}
                      effort={execEffort}
                      fastMode={execFastMode}
                      disabled={Boolean(activeRunId)}
                      refreshing={refreshingModels}
                      onSelect={(next) =>
                        void persistCollabPatch({
                          execConnectionId: next.connectionId,
                          execModelId: next.modelId,
                          execEffort: next.effort ?? execEffort,
                          execFastMode: next.fastMode ?? false,
                        })
                      }
                      onEffortChange={(nextEffort) =>
                        void persistCollabPatch({ execEffort: nextEffort })
                      }
                      onFastChange={(nextFast) =>
                        void persistCollabPatch({ execFastMode: nextFast })
                      }
                      onRefresh={() => void loadModels(true)}
                    />
                    <label
                      className="ah-auto-handoff-toggle"
                      title="开启后，规划模型输出方案将自动批准并交接给执行模型开始实现"
                    >
                      <input
                        type="checkbox"
                        checked={autoHandoff}
                        onChange={(e) =>
                          void persistCollabPatch({
                            autoHandoff: e.target.checked,
                          })
                        }
                      />
                      <span>自动交接</span>
                    </label>
                  </div>
                )}
              </header>

              <div
                className="ah-timeline"
                ref={timelineRef}
                onScroll={handleTimelineScroll}
              >
                <div className="ah-timeline-inner" ref={timelineInnerRef}>
                  {(() => {
                    let prevAssistantMsg: AgentHubMessage | null = null;
                    let prevAssistantRun: AgentHubRun | null = null;
                    const rendered = detail.messages.map((m) => {
                      if (m.role === "user") {
                        const timeText = formatMessageTimestamp(m.createdAt);
                        return (
                          <div key={m.id} className="ah-msg-row role-user">
                            <div className="ah-user-bubble">
                              {Array.isArray(m.metadata?.attachments) &&
                                (m.metadata.attachments as AgentHubAttachment[]).length > 0 && (
                                  <div className="ah-msg-attachments">
                                    {(m.metadata.attachments as AgentHubAttachment[]).map(
                                      (att, idx) =>
                                        att.isImage ? (
                                          <button
                                            key={att.id || idx}
                                            type="button"
                                            className="ah-msg-att-chip is-clickable"
                                            title="点击放大查看图片"
                                            onClick={() => {
                                              if (att.previewUrl) {
                                                setPreviewImage({
                                                  src: att.previewUrl,
                                                  alt: att.name,
                                                });
                                                return;
                                              }
                                              if (!native || !detail) return;
                                              const key = `${detail.conversation.id}::${att.path}`;
                                              const cached = localImageCache.get(key);
                                              if (cached) {
                                                setPreviewImage({
                                                  src: cached,
                                                  alt: att.name,
                                                });
                                                return;
                                              }
                                              void api
                                                .agentHubReadLocalImage(
                                                  detail.conversation.id,
                                                  att.path,
                                                )
                                                .then((dataUrl) => {
                                                  setLocalImageCache(key, dataUrl);
                                                  setPreviewImage({
                                                    src: dataUrl,
                                                    alt: att.name,
                                                  });
                                                })
                                                .catch((e) =>
                                                  notify(`无法预览图片：${String(e)}`),
                                                );
                                            }}
                                          >
                                            <ImageIcon size={12} />
                                            <AttachmentLabel file={att} />
                                          </button>
                                        ) : (
                                          <button
                                            key={att.id || idx}
                                            type="button"
                                            className="ah-msg-att-chip is-clickable is-file"
                                            aria-label={`打开附件 ${att.name}`}
                                            title={att.name}
                                            onClick={() => {
                                              if (!native) return notify("请在桌面应用中打开附件");
                                              void api.agentHubOpenAttachment(detail.conversation.id, m.id, att.id)
                                                .then((opened) => {
                                                  if (!opened) notify("已在文件管理器中定位该附件");
                                                })
                                                .catch((e) => notify(`无法打开附件：${String(e)}`));
                                            }}
                                          >
                                            <FileText size={12} />
                                            <AttachmentLabel file={att} />
                                          </button>
                                        ),
                                    )}
                                  </div>
                                )}
                              <div className="ah-user-bubble-text">{m.content}</div>
                            </div>
                            <div className="ah-user-meta-bar">
                              <button
                                type="button"
                                className="ah-footer-icon-btn"
                                title="复制"
                                aria-label="复制消息"
                                onClick={() => copyMessageText(m.id, m.content, "已复制")}
                              >
                                {copiedMsgId === m.id ? <Check size={13} /> : <Copy size={13} />}
                              </button>
                              <button
                                type="button"
                                className="ah-footer-icon-btn"
                                title="钉选为硬约束（跨工具接力必带）"
                                aria-label="钉选为约束"
                                onClick={() =>
                                  void api
                                    .agentHubPinConstraint(
                                      detail.conversation.id,
                                      m.content,
                                      m.id,
                                    )
                                    .then(() => {
                                      notify("已钉选为硬约束，跨工具接力必带");
                                      return loadDetail(detail.conversation.id);
                                    })
                                    .catch((e) => notify(String(e)))
                                }
                              >
                                <Pin size={13} />
                              </button>
                              {timeText && <span className="ah-msg-time">{timeText}</span>}
                              {(() => {
                                const userRun = userMessageRunMap.get(m.id);
                                const inputSummary = formatUserInputTokenSummary(
                                  userRun?.usage,
                                  userRun?.agentType,
                                );
                                if (!inputSummary) return null;
                                return (
                                  <span
                                    className="ah-msg-tokens"
                                    title={inputSummary.tooltip}
                                  >
                                    {timeText
                                      ? `· ${inputSummary.label}`
                                      : inputSummary.label}
                                  </span>
                                );
                              })()}
                            </div>
                          </div>
                        );
                      }

                      if (m.role === "system") {
                        if (m.messageKind === "compaction") {
                          const meta = (m.metadata || {}) as Record<string, unknown>;
                          const ruleLabel =
                            typeof meta.ruleLabel === "string" && meta.ruleLabel.trim()
                              ? meta.ruleLabel.trim()
                              : "上下文压缩";
                          const preTokens =
                            typeof meta.preTokens === "number" && meta.preTokens > 0
                              ? meta.preTokens
                              : null;
                          const postTokens =
                            typeof meta.postTokens === "number" && meta.postTokens > 0
                              ? meta.postTokens
                              : null;
                          const expanded = Boolean(expandedCompactionMsgIds[m.id]);
                          const tokenRange =
                            preTokens && postTokens && postTokens < preTokens
                              ? `${formatCompactTokens(preTokens)} → ${formatCompactTokens(postTokens)}`
                              : postTokens
                                ? `摘要约 ${formatCompactTokens(postTokens)}`
                                : preTokens
                                  ? `压缩前约 ${formatCompactTokens(preTokens)}`
                                  : "";
                          const dividerTitle =
                            preTokens && postTokens && postTokens >= preTokens
                              ? `已重置旧会话并生成摘要（原会话文本约 ${formatCompactTokens(preTokens)} tokens，摘要约 ${formatCompactTokens(postTokens)} tokens）`
                              : undefined;
                          return (
                            <div key={m.id} className="ah-msg-row role-system">
                              <div className="ah-compaction-divider">
                                <button
                                  type="button"
                                  className="ah-compaction-divider-btn"
                                  title={dividerTitle}
                                  aria-expanded={expanded}
                                  onClick={() =>
                                    setExpandedCompactionMsgIds((prev) => ({
                                      ...prev,
                                      [m.id]: !prev[m.id],
                                    }))
                                  }
                                >
                                  <Minimize2 size={12} aria-hidden="true" />
                                  <span>上下文已压缩 · {ruleLabel}</span>
                                  {tokenRange && (
                                    <span className="ah-compaction-range">
                                      {tokenRange}
                                    </span>
                                  )}
                                  {expanded ? (
                                    <ChevronDown size={12} />
                                  ) : (
                                    <ChevronRight size={12} />
                                  )}
                                </button>
                                {expanded && (
                                  <div className="ah-compaction-summary">
                                    <OrcaMarkdown
                                      content={m.content}
                                      conversationId={detail.conversation.id}
                                      onPreviewImage={(src, alt) =>
                                        setPreviewImage({ src, alt })
                                      }
                                    />
                                  </div>
                                )}
                              </div>
                            </div>
                          );
                        }
                        return (
                          <div key={m.id} className="ah-msg-row role-system">
                            <div className="ah-system-note">
                              <OrcaMarkdown
                                content={m.content}
                                conversationId={detail.conversation.id}
                                onPreviewImage={(src, alt) =>
                                  setPreviewImage({ src, alt })
                                }
                              />
                            </div>
                          </div>
                        );
                      }

                      const currentRun = m.runId ? runsById.get(m.runId) : null;
                      const handoff = detectMessageHandoff({
                        currentRun,
                        prevRun: prevAssistantRun,
                        currentMsg: m,
                        prevAssistantMsg,
                        modelDisplayMap,
                      });
                      const durationMs =
                        currentRun?.endedAt && currentRun?.startedAt
                          ? currentRun.endedAt - currentRun.startedAt
                          : null;
                      const durationText = formatWorkDuration(durationMs);
                      const authorName =
                        (m.agentType && AGENT_DISPLAY_NAMES[m.agentType]) ||
                        m.agentType ||
                        "Agent";
                      const runTools = m.runId ? toolsByRunId.get(m.runId) || [] : [];
                      const runSteps = aggregateRunToolSteps(runTools);
                      const savedThinking =
                        typeof m.metadata?.thinking === "string"
                          ? m.metadata.thinking.trim()
                          : "";
                      const hasExpandableProgress =
                        runSteps.length > 0 || savedThinking.length > 0;
                      const toolsOpen = Boolean(m.runId && expandedRunTools[m.runId]);
                      const timeText = formatMessageTimestamp(m.createdAt);
                      const modelRaw =
                        currentRun?.actualModel ||
                        currentRun?.requestedModel ||
                        (typeof m.metadata?.model === "string"
                          ? m.metadata.model
                          : "");
                      const modelFriendly =
                        (m.connectionId &&
                          modelRaw &&
                          modelDisplayMap.get(`${m.connectionId}::${modelRaw}`)) ||
                        modelRaw;

                      prevAssistantMsg = m;
                      prevAssistantRun = currentRun ?? null;

                      return (
                        <article key={m.id} className="ah-msg-row role-assistant">
                          {handoff && (
                            <div className="ah-handoff-banner">
                              <ArrowRightLeft size={12} className="ah-handoff-icon" />
                              <span>已从</span>
                              <ProviderIcon agentType={handoff.fromAgentType} size={12} />
                              <strong>{handoff.fromLabel}</strong>
                              <span>交接至</span>
                              <ProviderIcon agentType={handoff.toAgentType} size={12} />
                              <strong>{handoff.toLabel}</strong>
                              <span className="ah-handoff-reason">（{handoff.reason}）</span>
                            </div>
                          )}

                          <div className="ah-assistant-meta">
                            <span className="ah-assistant-avatar" aria-hidden="true">
                              <ProviderIcon
                                agentType={m.agentType || currentRun?.agentType || "codex"}
                                size={14}
                              />
                            </span>
                            {hasExpandableProgress && m.runId ? (
                              <button
                                type="button"
                                className="ah-work-summary-btn"
                                aria-expanded={toolsOpen}
                                onClick={() =>
                                  setExpandedRunTools((prev) => ({
                                    ...prev,
                                    [m.runId!]: !prev[m.runId!],
                                  }))
                                }
                              >
                                <span>
                                  {durationText
                                    ? `工作了 ${durationText}`
                                    : authorName}
                                </span>
                                <span className="ah-work-steps-count">
                                  {runSteps.length > 0
                                    ? `· ${runSteps.length} 步`
                                    : "· 思考过程"}
                                </span>
                                {toolsOpen ? (
                                  <ChevronDown size={13} />
                                ) : (
                                  <ChevronRight size={13} />
                                )}
                              </button>
                            ) : (
                              <span className="ah-work-summary-text">
                                {durationText
                                  ? `工作了 ${durationText}`
                                  : authorName}
                              </span>
                            )}
                            {modelFriendly && (
                              <span className="ah-meta-model">{modelFriendly}</span>
                            )}
                            {m.messageKind === "plan" ? (
                              <span className="ah-tag stage-plan">规划方案</span>
                            ) : (
                              m.metadata?.stage === "implementing" &&
                              mode !== "direct" && (
                                <span className="ah-tag stage-exec">协作实现</span>
                              )
                            )}
                            {m.runId && compactedRunIds.has(m.runId) && (
                              <span className="ah-compacted-badge">
                                <Minimize2 size={10} />
                                <span>已自动压缩</span>
                              </span>
                            )}
                          </div>

                          {toolsOpen && hasExpandableProgress && (
                            <div className="ah-run-tools-panel">
                              {savedThinking && (
                                <div className="ah-thinking-box">{savedThinking}</div>
                              )}
                              {runSteps.map((step) => {
                                const stepKey = `${m.runId || m.id}:${step.id}`;
                                const stepExpanded = Boolean(expandedStepIds[stepKey]);
                                const preview = extractToolDetailPreview(step.detail);
                                const stepDur =
                                  step.endedAt && step.endedAt > step.startedAt
                                    ? formatWorkDuration(step.endedAt - step.startedAt)
                                    : null;
                                return (
                                  <div key={step.id} className="ah-step-item">
                                    <button
                                      type="button"
                                      className="ah-step-toggle"
                                      disabled={!preview}
                                      aria-expanded={preview ? stepExpanded : undefined}
                                      onClick={() => {
                                        if (!preview) return;
                                        setExpandedStepIds((prev) => ({
                                          ...prev,
                                          [stepKey]: !prev[stepKey],
                                        }));
                                      }}
                                    >
                                      {step.phase === "completed" ? (
                                        <CheckCircle2 size={12} className="ah-step-icon-ok" />
                                      ) : step.phase === "failed" ? (
                                        <XCircle size={12} className="ah-step-icon-fail" />
                                      ) : (
                                        <Terminal size={12} />
                                      )}
                                      <span className="ah-run-tool-name">{step.name}</span>
                                      <span className="ah-run-tool-phase">
                                        {step.phase === "failed"
                                          ? "失败"
                                          : stepDur || "完成"}
                                      </span>
                                      {preview &&
                                        (stepExpanded ? (
                                          <ChevronDown size={11} />
                                        ) : (
                                          <ChevronRight size={11} />
                                        ))}
                                    </button>
                                    {stepExpanded && preview && (
                                      <pre className="ah-step-detail-pre">{preview}</pre>
                                    )}
                                  </div>
                                );
                              })}
                            </div>
                          )}

                          <div className="ah-assistant-body">
                            {buildInterleavedRunBlocks(m.content, runSteps).map((block, bIdx) =>
                              block.kind === "text" ? (
                                <OrcaMarkdown
                                  key={`txt-${bIdx}`}
                                  content={block.text}
                                  conversationId={detail.conversation.id}
                                  onPreviewImage={(src, alt) =>
                                    setPreviewImage({ src, alt })
                                  }
                                />
                              ) : (
                                <RunActivityTimeline
                                  key={block.key}
                                  groupKey={block.key}
                                  subagentSteps={block.subagentSteps}
                                  toolSteps={block.toolSteps}
                                />
                              ),
                            )}
                          </div>

                          {m.messageKind === "plan" && (() => {
                            const localState = handledPlanMsgIds[m.id];
                            const hasLaterExecRun =
                              localState === "handed_off" ||
                              detail.runs.some(
                                (r) =>
                                  r.stage === "implementing" &&
                                  r.startedAt >= m.createdAt,
                              );
                            const isApproved =
                              localState === "approved" ||
                              (Boolean(detail.conversation.acceptedPlanMd?.trim()) &&
                                detail.conversation.acceptedPlanMd!.trim() ===
                                  m.content.trim());

                            if (hasLaterExecRun) {
                              return (
                                <div className="ah-plan-actions">
                                  <span className="ah-plan-done-badge">
                                    <CheckCircle2 size={13} />
                                    <span>已批准并交接执行</span>
                                  </span>
                                </div>
                              );
                            }

                            if (isApproved) {
                              return (
                                <div className="ah-plan-actions">
                                  <span className="ah-plan-done-badge">
                                    <CheckCircle2 size={13} />
                                    <span>已批准方案</span>
                                  </span>
                                </div>
                              );
                            }

                            const execConn = connections.find(
                              (c) => c.id === execConnectionId,
                            );
                            const execModel = models.find(
                              (item) =>
                                item.connectionId === execConnectionId &&
                                item.id === execModelId,
                            );
                            const execLabel =
                              execModel?.displayName ||
                              execModelId ||
                              execConn?.displayName ||
                              "执行模型";
                            return (
                              <div className="ah-plan-actions">
                                <button
                                  type="button"
                                  className="ah-handoff-btn"
                                  disabled={Boolean(activeRunId)}
                                  onClick={() =>
                                    void approveAndRunExecutor(m.content, {
                                      messageId: m.id,
                                    })
                                  }
                                >
                                  <span className="ah-handoff-btn-icon" aria-hidden="true">
                                    <ProviderIcon
                                      agentType={execConn?.agentType || execConnectionId}
                                      size={11}
                                    />
                                  </span>
                                  <span>批准并交由 {execLabel} 执行</span>
                                </button>
                                <button
                                  type="button"
                                  className="ah-tag ah-plan-approve-only"
                                  disabled={Boolean(activeRunId)}
                                  onClick={() => {
                                    setHandledPlanMsgIds((prev) => ({
                                      ...prev,
                                      [m.id]: "approved",
                                    }));
                                    void api
                                      .agentHubApprovePlan(
                                        detail.conversation.id,
                                        m.content,
                                      )
                                      .then(() => {
                                        notify("已批准方案，可切换到任意 Agent 继续实现");
                                        void refreshConversations().catch((e) => notify(String(e)));
                                        return loadDetail(detail.conversation.id);
                                      })
                                      .catch((e) => {
                                        setHandledPlanMsgIds((prev) => {
                                          const next = { ...prev };
                                          delete next[m.id];
                                          return next;
                                        });
                                        notify(String(e));
                                      });
                                  }}
                                >
                                  <CheckCircle2 size={11} style={{ marginRight: 4 }} />
                                  仅批准方案
                                </button>
                              </div>
                            );
                          })()}

                          <div className="ah-msg-footer">
                            <button
                              type="button"
                              className="ah-footer-icon-btn"
                              title="复制回复"
                              aria-label="复制回复"
                              onClick={() => copyMessageText(m.id, m.content, "已复制回复")}
                            >
                              {copiedMsgId === m.id ? <Check size={14} /> : <Copy size={14} />}
                            </button>
                            <button
                              type="button"
                              className="ah-footer-icon-btn"
                              title="引用回复"
                              aria-label="引用回复"
                              onClick={() => quoteReplyToInput(m.content)}
                            >
                              <Reply size={14} />
                            </button>
                            <button
                              type="button"
                              className="ah-footer-icon-btn"
                              title="复制 Markdown 分享"
                              aria-label="分享回复"
                              onClick={() => shareMessageAsMarkdown(m, authorName)}
                            >
                              <Upload size={14} />
                            </button>
                            {timeText && <span className="ah-msg-time">{timeText}</span>}
                            {(() => {
                              const msgUsage =
                                m.metadata?.usage && typeof m.metadata.usage === "object"
                                  ? (m.metadata.usage as Record<string, unknown>)
                                  : null;
                              const tokenSummary = formatReplyTokenSummary({
                                runUsage: currentRun?.usage,
                                messageUsage: msgUsage,
                                agentType: currentRun?.agentType || m.agentType,
                                content: m.content,
                                thinking: savedThinking,
                              });
                              if (!tokenSummary) return null;
                              return (
                                <span
                                  className="ah-msg-tokens"
                                  title={tokenSummary.tooltip}
                                >
                                  {timeText ? `· ${tokenSummary.label}` : tokenSummary.label}
                                </span>
                              );
                            })()}
                          </div>
                        </article>
                      );
                    });

                    const activeHandoff = activeRun
                      ? detectMessageHandoff({
                          currentRun: activeRun,
                          prevRun: prevAssistantRun,
                          currentMsg: {
                            connectionId: activeRun.connectionId,
                            agentType: activeRun.agentType,
                            metadata: { model: activeRun.requestedModel, stage: activeRun.stage },
                            messageKind: "text",
                          },
                          prevAssistantMsg,
                          modelDisplayMap,
                        })
                      : null;
                    const activeTools = activeRunId
                      ? toolsByRunId.get(activeRunId) || []
                      : [];
                    const activeSteps = aggregateRunToolSteps(activeTools);
                    const runningStep =
                      [...activeSteps].reverse().find((s) => s.phase === "running") ||
                      null;
                    const thinkingHeadline = extractLatestThinkingHeadline(
                      streamingThinking,
                    );
                    const currentProgressLabel = runningStep
                      ? runningStep.name
                      : thinkingHeadline
                        ? thinkingHeadline
                        : liveActivity || "正在等待 Agent 响应…";
                    const currentStepElapsed = runningStep
                      ? formatWorkDuration(Math.max(0, nowTickMs - runningStep.startedAt))
                      : null;
                    const hasLiveDetails =
                      activeSteps.length > 0 || streamingThinking.trim().length > 0;
                    const showShimmerLabel = !runningStep && !streamingText;

                    return (
                      <>
                        {rendered}
                        {pendingPerm && (() => {
                          const det = pendingPerm.detail || {};
                          const cmdText = Array.isArray(det.command)
                            ? det.command.join(" ")
                            : typeof det.command === "string"
                              ? det.command
                              : "";
                          const serverName =
                            typeof det.serverName === "string" ? det.serverName : "";
                          const toolName =
                            typeof det.toolName === "string" && det.toolName.trim()
                              ? det.toolName.trim()
                              : "";
                          const filePath =
                            typeof det.file_path === "string" && det.file_path.trim()
                              ? det.file_path.trim()
                              : typeof det.path === "string" && det.path.trim()
                                ? det.path.trim()
                                : "";
                          const kindLabel =
                            typeof det.kind === "string" && det.kind.trim()
                              ? det.kind.trim()
                              : "";
                          const extraLines = [
                            toolName ? `工具：${toolName}` : "",
                            kindLabel ? `类型：${kindLabel}` : "",
                            cmdText ? `命令：${cmdText}` : "",
                            filePath ? `路径：${filePath}` : "",
                            typeof det.message === "string" && det.message.trim()
                              ? det.message.trim()
                              : "",
                            typeof det.reason === "string" && det.reason.trim()
                              ? `原因：${det.reason.trim()}`
                              : "",
                            serverName ? `插件：${serverName}` : "",
                            typeof det.grantRoot === "string" && det.grantRoot.trim()
                              ? `授权目录：${det.grantRoot.trim()}`
                              : "",
                            typeof det.cwd === "string" && det.cwd.trim()
                              ? `工作目录：${det.cwd.trim()}`
                              : "",
                          ].filter(Boolean);
                          return (
                            <div className="ah-permission-card" role="alertdialog">
                              <div className="ah-permission-main">
                                <div className="ah-permission-title">
                                  <ShieldAlert size={16} />
                                  <span>{pendingPerm.title}</span>
                                </div>
                                {extraLines.length > 0 && (
                                  <div className="ah-permission-detail">
                                    {extraLines.map((line, idx) => (
                                      <div key={idx} className="ah-permission-detail-line">
                                        {line}
                                      </div>
                                    ))}
                                  </div>
                                )}
                              </div>
                              <div className="ah-permission-actions">
                                <button
                                  type="button"
                                  onClick={() =>
                                    void api.agentHubPermissionRespond(
                                      pendingPerm.requestId,
                                      "deny",
                                    )
                                  }
                                >
                                  拒绝
                                </button>
                                <button
                                  type="button"
                                  onClick={() =>
                                    void api.agentHubPermissionRespond(
                                      pendingPerm.requestId,
                                      "allow_session",
                                    )
                                  }
                                >
                                  本会话允许
                                </button>
                                <button
                                  type="button"
                                  className="primary"
                                  onClick={() =>
                                    void api.agentHubPermissionRespond(
                                      pendingPerm.requestId,
                                      "allow_once",
                                    )
                                  }
                                >
                                  允许一次
                                </button>
                              </div>
                            </div>
                          );
                        })()}
                        {(activeRunId || streamingText) && (
                          <article className="ah-msg-row role-assistant is-live">
                            {activeHandoff && (
                              <div className="ah-handoff-banner">
                                <ArrowRightLeft size={12} className="ah-handoff-icon" />
                                <span>已从</span>
                                <ProviderIcon agentType={activeHandoff.fromAgentType} size={12} />
                                <strong>{activeHandoff.fromLabel}</strong>
                                <span>交接至</span>
                                <ProviderIcon agentType={activeHandoff.toAgentType} size={12} />
                                <strong>{activeHandoff.toLabel}</strong>
                                <span className="ah-handoff-reason">
                                  （{activeHandoff.reason}）
                                </span>
                              </div>
                            )}
                            <div className="ah-assistant-meta">
                              <span className="ah-assistant-avatar" aria-hidden="true">
                                <ProviderIcon
                                  agentType={
                                    activeRun?.agentType ||
                                    connections.find((c) => c.id === connectionId)
                                      ?.agentType ||
                                    "codex"
                                  }
                                  size={14}
                                />
                              </span>
                              <span className="ah-live-dot" aria-hidden="true" />
                              {hasLiveDetails ? (
                                <button
                                  type="button"
                                  className="ah-work-summary-btn"
                                  aria-expanded={liveProgressExpanded}
                                  onClick={() => setLiveProgressExpanded((v) => !v)}
                                >
                                  <span>
                                    工作中 ·{" "}
                                    {formatWorkDuration(liveElapsedSec * 1000) || "0 秒"}
                                  </span>
                                  <span className="ah-work-steps-count">
                                    {activeSteps.length > 0
                                      ? `· ${activeSteps.length} 步`
                                      : "· 思考中"}
                                  </span>
                                  {liveProgressExpanded ? (
                                    <ChevronDown size={13} />
                                  ) : (
                                    <ChevronRight size={13} />
                                  )}
                                </button>
                              ) : (
                                <span className="ah-work-summary-text">
                                  工作中 ·{" "}
                                  {formatWorkDuration(liveElapsedSec * 1000) || "0 秒"}
                                </span>
                              )}
                            </div>

                            {liveCompacting && (
                              <div className="ah-compacting-banner" role="status">
                                <Loader2 size={13} className="ah-spin" />
                                <span className="ah-compacting-text chat-thinking-label">
                                  正在按{" "}
                                  {liveCompacting.ruleLabel ||
                                    contextUsage.compactionRule.ruleLabel}{" "}
                                  压缩上下文…
                                </span>
                                {liveCompacting.preTokens &&
                                  liveCompacting.preTokens > 0 && (
                                    <span className="ah-compacting-meta">
                                      当前约{" "}
                                      {formatCompactTokens(
                                        liveCompacting.preTokens,
                                      )}
                                    </span>
                                  )}
                                <span className="ah-compacting-meta">
                                  {formatWorkDuration(
                                    Math.max(
                                      0,
                                      nowTickMs -
                                        (liveCompacting.startedAt ??
                                          activeRunStartedAt ??
                                          nowTickMs),
                                    ),
                                  ) || "0 秒"}
                                </span>
                              </div>
                            )}

                            {activeRunId && !liveCompacting && (
                              <button
                                type="button"
                                className="ah-progress-row"
                                aria-expanded={hasLiveDetails ? liveProgressExpanded : undefined}
                                onClick={() => {
                                  if (hasLiveDetails) {
                                    setLiveProgressExpanded((v) => !v);
                                  }
                                }}
                              >
                                {runningStep ? (
                                  <Loader2 size={12} className="ah-spin" />
                                ) : (
                                  <Terminal size={12} style={{ opacity: 0.72, flexShrink: 0 }} />
                                )}
                                <span
                                  className={`ah-progress-label${showShimmerLabel ? " chat-thinking-label" : ""}`}
                                  title={currentProgressLabel}
                                >
                                  {currentProgressLabel}
                                </span>
                                {currentStepElapsed && (
                                  <span className="ah-progress-elapsed">
                                    {currentStepElapsed}
                                  </span>
                                )}
                                {hasLiveDetails &&
                                  (liveProgressExpanded ? (
                                    <ChevronDown size={13} />
                                  ) : (
                                    <ChevronRight size={13} />
                                  ))}
                              </button>
                            )}

                            {liveProgressExpanded && hasLiveDetails && (
                              <div className="ah-run-tools-panel">
                                {streamingThinking.trim() && (
                                  <div className="ah-thinking-box">
                                    {streamingThinking}
                                  </div>
                                )}
                                {activeSteps.map((step) => {
                                  const stepKey = `${activeRunId || "live"}:${step.id}`;
                                  const stepExpanded = Boolean(expandedStepIds[stepKey]);
                                  const preview = extractToolDetailPreview(step.detail);
                                  const stepDur =
                                    step.phase === "running"
                                      ? formatWorkDuration(
                                          Math.max(0, nowTickMs - step.startedAt),
                                        )
                                      : step.endedAt && step.endedAt > step.startedAt
                                        ? formatWorkDuration(step.endedAt - step.startedAt)
                                        : null;
                                  return (
                                    <div key={step.id} className="ah-step-item">
                                      <button
                                        type="button"
                                        className="ah-step-toggle"
                                        disabled={!preview}
                                        aria-expanded={preview ? stepExpanded : undefined}
                                        onClick={() => {
                                          if (!preview) return;
                                          setExpandedStepIds((prev) => ({
                                            ...prev,
                                            [stepKey]: !prev[stepKey],
                                          }));
                                        }}
                                      >
                                        {step.phase === "running" ? (
                                          <Loader2 size={12} className="ah-spin" />
                                        ) : step.phase === "completed" ? (
                                          <CheckCircle2 size={12} className="ah-step-icon-ok" />
                                        ) : (
                                          <XCircle size={12} className="ah-step-icon-fail" />
                                        )}
                                        <span className="ah-run-tool-name">{step.name}</span>
                                        <span className="ah-run-tool-phase">
                                          {step.phase === "failed"
                                            ? "失败"
                                            : stepDur || (step.phase === "running" ? "执行中" : "完成")}
                                        </span>
                                        {preview &&
                                          (stepExpanded ? (
                                            <ChevronDown size={11} />
                                          ) : (
                                            <ChevronRight size={11} />
                                          ))}
                                      </button>
                                      {stepExpanded && preview && (
                                        <pre className="ah-step-detail-pre">{preview}</pre>
                                      )}
                                    </div>
                                  );
                                })}
                              </div>
                            )}
                            {(streamingText || activeSteps.length > 0) && (
                              <div className="ah-assistant-body">
                                {buildInterleavedRunBlocks(streamingText, activeSteps).map(
                                  (block, bIdx) =>
                                    block.kind === "text" ? (
                                      <OrcaMarkdown
                                        key={`live-txt-${bIdx}`}
                                        content={block.text}
                                        conversationId={detail.conversation.id}
                                        onPreviewImage={(src, alt) =>
                                          setPreviewImage({ src, alt })
                                        }
                                      />
                                    ) : (
                                      <RunActivityTimeline
                                        key={`live-${block.key}`}
                                        groupKey={`live-${block.key}`}
                                        subagentSteps={block.subagentSteps}
                                        toolSteps={block.toolSteps}
                                        nowTickMs={nowTickMs}
                                      />
                                    ),
                                )}
                              </div>
                            )}
                          </article>
                        )}
                      </>
                    );
                  })()}
                </div>
              </div>

              <div className="ah-composer">
                {showInteractiveCard && activeInteractivePrompt && (
                  <InteractiveChoiceCard
                    prompt={activeInteractivePrompt}
                    disabled={uploadingAttachment || submittingPromptId === activeInteractivePrompt.sourceMessageId}
                    onDismiss={() =>
                      setDismissedPromptMsgIds((prev) => ({
                        ...prev,
                        [activeInteractivePrompt.sourceMessageId]: true,
                      }))
                    }
                    onSubmit={async (replyText) => {
                      // 只有新消息真正入库后才清除提醒，发送失败时仍可重选。
                      const id = activeInteractivePrompt.sourceMessageId;
                      setSubmittingPromptId(id);
                      try {
                        await sendMessage(undefined, replyText);
                      } finally {
                        setSubmittingPromptId((current) => current === id ? null : current);
                      }
                    }}
                  />
                )}
                {activeQueue.length > 0 && (
                  <div className="ah-queue-tray" aria-label="排队待发送消息">
                    {activeQueue.map((item, idx) => (
                      <div key={item.id} className="ah-queue-item">
                        <CornerDownRight
                          size={13}
                          className="ah-queue-lead-icon"
                          aria-hidden="true"
                        />
                        <span
                          className="ah-queue-text"
                          title={item.content || "（仅附件消息）"}
                        >
                          {item.content || "（仅附件消息）"}
                        </span>
                        {item.attachments.length > 0 && (
                          <span className="ah-queue-att-badge">
                            <FileText size={10} />
                            {item.attachments.length}
                          </span>
                        )}
                        {!activeRunId && !isInsertingActive && idx === 0 && (
                          <span className="ah-queue-paused-tag">已暂停</span>
                        )}
                        <div className="ah-queue-actions">
                          <button
                            type="button"
                            className="ah-queue-insert-btn"
                            disabled={isInsertingActive}
                            title={
                              activeRunId
                                ? "立即中断当前输出并发送这条消息"
                                : "立即发送这条消息"
                            }
                            onClick={() => void insertQueuedMessage(item)}
                          >
                            <CornerDownLeft size={12} />
                            <span>
                              {isInsertingActive
                                ? "插入中…"
                                : activeRunId
                                  ? "插入"
                                  : "发送"}
                            </span>
                          </button>
                          <button
                            type="button"
                            className="ah-queue-icon-btn danger"
                            disabled={isInsertingActive}
                            title="删除此条排队消息"
                            aria-label="删除排队消息"
                            onClick={() => removeQueuedItem(item)}
                          >
                            <Trash2 size={13} />
                          </button>
                          <Popover.Root
                            open={openQueueMenuId === item.id}
                            onOpenChange={(open) =>
                              setOpenQueueMenuId(open ? item.id : null)
                            }
                          >
                            <Popover.Trigger asChild>
                              <button
                                type="button"
                                className="ah-queue-icon-btn"
                                disabled={isInsertingActive}
                                title="更多操作"
                                aria-label="排队消息更多操作"
                              >
                                <MoreHorizontal size={14} />
                              </button>
                            </Popover.Trigger>
                            <Popover.Portal>
                              <Popover.Content
                                className="ah-queue-popover"
                                side="top"
                                align="end"
                                sideOffset={6}
                              >
                                <button
                                  type="button"
                                  className="ah-queue-menu-item"
                                  onClick={() => {
                                    setOpenQueueMenuId(null);
                                    editQueuedItem(item);
                                  }}
                                >
                                  <Pencil size={12} />
                                  <span>放回输入框编辑</span>
                                </button>
                                {idx > 0 && (
                                  <button
                                    type="button"
                                    className="ah-queue-menu-item"
                                    onClick={() => {
                                      setOpenQueueMenuId(null);
                                      updateQueuedByConv((prev) =>
                                        moveQueuedMessageUp(
                                          prev,
                                          item.conversationId,
                                          item.id,
                                        ),
                                      );
                                    }}
                                  >
                                    <ArrowUp size={12} />
                                    <span>上移一位</span>
                                  </button>
                                )}
                                {activeQueue.length > 1 && (
                                  <button
                                    type="button"
                                    className="ah-queue-menu-item danger"
                                    onClick={() => {
                                      setOpenQueueMenuId(null);
                                      clearConversationQueue(
                                        detail.conversation.id,
                                      );
                                    }}
                                  >
                                    <Trash2 size={12} />
                                    <span>清空队列</span>
                                  </button>
                                )}
                              </Popover.Content>
                            </Popover.Portal>
                          </Popover.Root>
                        </div>
                      </div>
                    ))}
                  </div>
                )}
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  hidden
                  onChange={(e) => {
                    const list = Array.from(e.target.files || []);
                    e.target.value = "";
                    void attachFiles(list);
                  }}
                />
                <div
                  className={`ah-composer-box${dragOverComposer ? " drag-over" : ""}`}
                  onDragOver={(e) => {
                    if (e.dataTransfer?.types?.includes("Files")) {
                      e.preventDefault();
                      setDragOverComposer(true);
                    }
                  }}
                  onDragLeave={(e) => {
                    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) {
                      setDragOverComposer(false);
                    }
                  }}
                  onDrop={(e) => {
                    setDragOverComposer(false);
                    const files = Array.from(e.dataTransfer?.files || []);
                    if (files.length > 0) {
                      e.preventDefault();
                      void attachFiles(files);
                    }
                  }}
                >
                  {attachments.length > 0 && (
                    <div className="ah-attachment-strip">
                      {(() => {
                        let imgIndex = 0;
                        return attachments.map((att) => {
                          if (att.isImage) imgIndex += 1;
                          const badge = imgIndex;
                          if (att.isImage && att.previewUrl) {
                            return (
                              <div key={att.id} className="ah-attach-thumb" title={att.name}>
                                <img src={att.previewUrl} alt={att.name} />
                                <span className="ah-attach-badge">#{badge}</span>
                                <button
                                  type="button"
                                  className="ah-attach-remove"
                                  aria-label={`移除 ${att.name}`}
                                  onClick={() => removeAttachment(att.id)}
                                >
                                  <X size={10} />
                                </button>
                              </div>
                            );
                          }
                          return (
                            <span key={att.id} className="ah-attach-file" title={att.path}>
                              {att.isImage ? (
                                <ImageIcon size={13} />
                              ) : (
                                <FileText size={13} />
                              )}
                              <AttachmentLabel file={att} />
                              <button
                                type="button"
                                className="ah-attach-file-remove"
                                aria-label={`移除 ${att.name}`}
                                onClick={() => removeAttachment(att.id)}
                              >
                                <X size={11} />
                              </button>
                            </span>
                          );
                        });
                      })()}
                    </div>
                  )}

                  <textarea
                    ref={textareaRef}
                    rows={1}
                    placeholder={
                      activeRunId
                        ? "Agent 正在输出，输入内容按 Enter 加入队列等候（可随时点击「插入」立即发送）…"
                        : "有问题尽管问，Enter 发送，Shift+Enter 换行，支持粘贴图片或拖拽文件…"
                    }
                    value={input}
                    onChange={(e) => setInput(e.target.value)}
                    onPaste={(e) => {
                      const items = Array.from(e.clipboardData?.items || []);
                      const files: File[] = [];
                      for (const item of items) {
                        if (item.kind === "file") {
                          const f = item.getAsFile();
                          if (f) files.push(f);
                        }
                      }
                      if (files.length > 0) {
                        e.preventDefault();
                        void attachFiles(files);
                      }
                    }}
                    onKeyDown={(e) => {
                      if (e.key === "Enter" && !e.shiftKey) {
                        e.preventDefault();
                        handleComposerSubmit();
                      }
                    }}
                  />

                  <div className="ah-composer-bar">
                    <div className="ah-composer-left">
                      <button
                        type="button"
                        className="ah-composer-icon-btn"
                        disabled={uploadingAttachment}
                        title="上传文件或图片（也支持直接粘贴图片或拖拽）"
                        aria-label="上传文件或图片"
                        onClick={() => void attachFromDialog()}
                      >
                        <Plus size={16} />
                      </button>

                      <Popover.Root
                        open={permPopoverOpen}
                        onOpenChange={setPermPopoverOpen}
                      >
                        <Popover.Trigger asChild>
                          {(() => {
                            const activePerm =
                              PERM_MENU_ITEMS.find((p) => p.value === permMode) ||
                              PERM_MENU_ITEMS[0];
                            const TriggerIcon =
                              activePerm.value === "default"
                                ? Hand
                                : activePerm.value === "acceptEdits"
                                  ? ShieldCheck
                                  : activePerm.value === "bypassPermissions"
                                    ? ShieldAlert
                                    : Eye;
                            return (
                              <button
                                type="button"
                                className={`ah-perm-trigger${permPopoverOpen ? " active" : ""}${activePerm.danger ? " is-danger" : ""}`}
                                title="切换执行权限与协作模式"
                                aria-label={`当前权限：${activePerm.label}，点击切换`}
                              >
                                <TriggerIcon size={13} />
                                <span>{activePerm.label}</span>
                                <ChevronDown size={11} />
                              </button>
                            );
                          })()}
                        </Popover.Trigger>
                        <Popover.Portal>
                          <Popover.Content
                            className="ah-perm-popover"
                            side="top"
                            align="start"
                            sideOffset={8}
                          >
                            <div className="ah-perm-list" role="menu" aria-label="执行权限">
                              {PERM_MENU_ITEMS.map((item) => {
                                const selected = permMode === item.value;
                                const Icon =
                                  item.value === "default"
                                    ? Hand
                                    : item.value === "acceptEdits"
                                      ? ShieldCheck
                                      : item.value === "bypassPermissions"
                                        ? ShieldAlert
                                        : Eye;
                                return (
                                  <button
                                    key={item.value}
                                    type="button"
                                    role="menuitemradio"
                                    aria-checked={selected}
                                    className={`ah-perm-item${selected ? " active" : ""}${item.danger ? " danger" : ""}`}
                                    onClick={() => {
                                      setPermMode(item.value);
                                      setPermPopoverOpen(false);
                                      const nextPrefs: AgentHubUsagePreferences = {
                                        ...usagePrefsRef.current,
                                        defaultPermissionMode: item.value,
                                      };
                                      usagePrefsRef.current = nextPrefs;
                                      setUsagePrefs(nextPrefs);
                                      if (native) {
                                        void api
                                          .agentHubUsagePreferencesSave(nextPrefs)
                                          .catch(() => {});
                                      }
                                    }}
                                  >
                                    <span className="ah-perm-item-main">
                                      <Icon size={15} />
                                      <span>{item.label}</span>
                                    </span>
                                    {selected && <Check size={13} />}
                                  </button>
                                );
                              })}
                            </div>
                            <div className="ah-perm-divider" />
                            <div className="ah-perm-mode-group">
                              <span className="ah-options-label">协作模式</span>
                              <div className="ah-perm-mode-tabs">
                                {MODE_OPTIONS.map((opt) => (
                                  <button
                                    key={opt.value}
                                    type="button"
                                    className={`ah-seg-btn${mode === opt.value ? " active" : ""}`}
                                    onClick={() =>
                                      void persistCollabPatch({ mode: opt.value })
                                    }
                                  >
                                    {opt.label}
                                  </button>
                                ))}
                              </div>
                            </div>
                          </Popover.Content>
                        </Popover.Portal>
                      </Popover.Root>

                      {mode !== "direct" && (
                        <span className="ah-composer-mode-hint">
                          {MODE_OPTIONS.find((m) => m.value === mode)?.label}
                        </span>
                      )}
                    </div>

                    <div className="ah-composer-right">
                      <ModelAgentPicker
                        variant="inline"
                        roleBadge={mode !== "direct" ? "规划" : undefined}
                        connections={connections}
                        models={models}
                        selectedConnectionId={connectionId}
                        selectedModelId={modelId}
                        effort={effort}
                        fastMode={fastMode}
                        disabled={Boolean(activeRunId)}
                        refreshing={refreshingModels}
                        onSelect={(next) => {
                          void persistSelection({
                            connectionId: next.connectionId,
                            modelId: next.modelId,
                            ...(next.effort !== undefined ? { effort: next.effort } : {}),
                            ...(next.fastMode !== undefined ? { fastMode: next.fastMode } : {}),
                          });
                        }}
                        onEffortChange={(nextEffort) => {
                          void persistSelection({ effort: nextEffort });
                        }}
                        onFastChange={(nextFast) => {
                          void persistSelection({ fastMode: nextFast });
                        }}
                        onRefresh={() => void loadModels(true)}
                      />
                      <Popover.Root
                        open={contextPopoverOpen}
                        onOpenChange={setContextPopoverOpen}
                      >
                        <Popover.Trigger asChild>
                          <button
                            type="button"
                            className={`ah-context-ring-btn ${contextPopoverOpen ? "active" : ""}${liveCompacting ? " is-compacting" : ""}`}
                            aria-label={`当前会话上下文 ${contextUsage.usedText}/${contextUsage.maxText} (${contextUsage.percent}%)`}
                            onMouseEnter={openContextPopoverHover}
                            onMouseLeave={closeContextPopoverHover}
                          >
                            <svg
                              width="18"
                              height="18"
                              viewBox="0 0 18 18"
                              aria-hidden="true"
                            >
                              <circle
                                className="ah-context-ring-track"
                                cx="9"
                                cy="9"
                                r={contextRingRadius}
                                fill="none"
                                strokeWidth="1.9"
                              />
                              {contextUsage.usedTokens > 0 && (
                                <circle
                                  className={`ah-context-ring-arc ${contextToneClass}`}
                                  cx="9"
                                  cy="9"
                                  r={contextRingRadius}
                                  fill="none"
                                  strokeWidth="1.9"
                                  strokeLinecap="round"
                                  strokeDasharray={contextRingCircumference}
                                  strokeDashoffset={contextRingDashOffset}
                                  transform="rotate(-90 9 9)"
                                />
                              )}
                            </svg>
                          </button>
                        </Popover.Trigger>
                        <Popover.Portal>
                          <Popover.Content
                            className="ah-context-popover"
                            side="top"
                            align="end"
                            sideOffset={10}
                            onMouseEnter={openContextPopoverHover}
                            onMouseLeave={closeContextPopoverHover}
                            onOpenAutoFocus={(e) => e.preventDefault()}
                          >
                            <div className="ah-context-head">
                              <strong>上下文</strong>
                              <span className="ah-context-ratio">
                                {contextUsage.usedText}/{contextUsage.maxText} (
                                {contextUsage.percent}%)
                              </span>
                            </div>
                            <div className="ah-context-bar-track" aria-hidden="true">
                              <div
                                className={`ah-context-bar-fill ${contextToneClass}`}
                                style={{ width: `${contextUsage.percent}%` }}
                              />
                              <span
                                className="ah-context-threshold-mark"
                                style={{
                                  left: `${contextUsage.compactionRule.thresholdPercent}%`,
                                }}
                                title={`自动压缩阈值约 ${contextUsage.compactionRule.thresholdPercent}%`}
                              />
                            </div>
                            <span className="ah-context-note">
                              {contextUsage.sourceNote}
                            </span>
                            <div className="ah-context-rule-row">
                              <span className="ah-context-rule-label">
                                {contextUsage.compactionRule.ruleLabel}
                              </span>
                              <span className="ah-context-rule-meta">
                                约 {contextUsage.compactionRule.thresholdPercent}%（
                                {formatCompactTokens(
                                  contextUsage.compactionRule.thresholdTokens,
                                )}
                                ）触发
                              </span>
                            </div>
                            <button
                              type="button"
                              className="ah-context-compact-btn"
                              disabled={
                                !native ||
                                Boolean(activeRunId) ||
                                (detail?.messages.length ?? 0) < 2
                              }
                              onClick={() => void handleCompactContext()}
                            >
                              <Minimize2 size={12} />
                              <span>
                                {liveCompacting
                                  ? "正在压缩上下文…"
                                  : "立即压缩上下文"}
                              </span>
                            </button>
                          </Popover.Content>
                        </Popover.Portal>
                      </Popover.Root>
                      {activeRunId ? (
                        <>
                          {(input.trim().length > 0 || attachments.length > 0) && (
                            <button
                              type="button"
                              className="ah-send-circle"
                              disabled={uploadingAttachment}
                              onClick={handleComposerSubmit}
                              title="加入队列等候（Enter）"
                              aria-label="加入发送队列"
                            >
                              <ArrowUp size={16} />
                            </button>
                          )}
                          <button
                            type="button"
                            className="ah-send-circle stop"
                            onClick={() => void stopRun()}
                            title="停止当前运行（不会自动发送队列消息）"
                            aria-label="停止当前运行"
                          >
                            <Square size={12} fill="currentColor" />
                          </button>
                        </>
                      ) : (
                        <button
                          type="button"
                          className="ah-send-circle"
                          disabled={
                            (!input.trim() && attachments.length === 0) ||
                            uploadingAttachment
                          }
                          onClick={handleComposerSubmit}
                          title="发送（Enter）"
                          aria-label="发送消息"
                        >
                          <ArrowUp size={16} />
                        </button>
                      )}
                    </div>
                  </div>
                </div>
              </div>
            </>
          )}
        </section>

        {/* 右栏：可折叠变更文件树与任务信息 */}
        {showInspector && detail && (
          <aside className="ah-inspector" aria-label="变更与任务信息">
            <div className="ah-inspector-tabs" role="tablist" aria-label="右侧栏视图">
              <button
                type="button"
                role="tab"
                aria-selected={inspectorTab === "changes"}
                className={`ah-inspector-tab${inspectorTab === "changes" ? " active" : ""}`}
                onClick={() => setInspectorTab("changes")}
              >
                <span>变更</span>
                {detail.git.isGit && gitFiles.length > 0 && (
                  <span className="ah-inspector-tab-count">{gitFiles.length}</span>
                )}
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={inspectorTab === "info"}
                className={`ah-inspector-tab${inspectorTab === "info" ? " active" : ""}`}
                onClick={() => setInspectorTab("info")}
              >
                <span>任务</span>
                {(detail.conversation.pinnedConstraints.length > 0 ||
                  Boolean(detail.conversation.acceptedPlanMd)) && (
                  <span className="ah-inspector-tab-dot" aria-hidden="true" />
                )}
              </button>
            </div>

            {inspectorTab === "changes" ? (
              <div className="ah-git-pane">
                {detail.git.isGit ? (
                  <>
                    <div className="ah-git-pane-head">
                      <div className="ah-git-pane-branch" title={`HEAD: ${detail.git.head || "-"}`}>
                        <GitBranch size={12} />
                        <span>{detail.git.branch || "-"}</span>
                        {detail.git.head && (
                          <code className="ah-git-pane-sha">{detail.git.head}</code>
                        )}
                      </div>
                      <div className="ah-git-pane-actions">
                        {gitDirPaths.length > 0 && (
                          <button
                            type="button"
                            className="ah-icon-btn ah-git-icon-btn"
                            title={gitAllCollapsed ? "展开全部目录" : "折叠全部目录"}
                            onClick={() =>
                              setCollapsedGitDirs(
                                gitAllCollapsed ? new Set() : new Set(gitDirPaths),
                              )
                            }
                          >
                            {gitAllCollapsed ? (
                              <ChevronsUpDown size={13} />
                            ) : (
                              <ChevronsDownUp size={13} />
                            )}
                          </button>
                        )}
                        {gitFiles.length > 0 && (
                          <button
                            type="button"
                            className="ah-icon-btn ah-git-icon-btn"
                            title="大屏查看代码变更"
                            onClick={() => setDiffModalPath(gitFiles[0].path)}
                          >
                            <Maximize2 size={12} />
                          </button>
                        )}
                        <button
                          type="button"
                          className="ah-icon-btn ah-git-icon-btn"
                          title="刷新 Git 变更"
                          disabled={refreshingGit}
                          onClick={() => {
                            setRefreshingGit(true);
                            void loadDetail(detail.conversation.id).finally(() =>
                              setRefreshingGit(false),
                            );
                          }}
                        >
                          <RefreshCw
                            size={12}
                            className={refreshingGit ? "ah-spin" : undefined}
                          />
                        </button>
                      </div>
                    </div>

                    <div className="ah-git-pane-stats">
                      <span>{gitFiles.length} 个变更文件</span>
                      <span className="ah-git-pane-stats-nums">
                        <span className="ah-git-stat-add">+{gitTotalAdd}</span>
                        <span className="ah-git-stat-del">-{gitTotalDel}</span>
                      </span>
                    </div>

                    <div className="ah-inspector-scroll ah-git-tree-scroll">
                      {gitFiles.length === 0 ? (
                        <div className="ah-git-empty">当前工作区干净，暂无未提交变更</div>
                      ) : (
                        <GitFileTree
                          nodes={gitTree}
                          collapsedDirs={collapsedGitDirs}
                          selectedPath={diffModalPath}
                          onToggleDir={(dirPath) =>
                            setCollapsedGitDirs((prev) => {
                              const next = new Set(prev);
                              if (next.has(dirPath)) next.delete(dirPath);
                              else next.add(dirPath);
                              return next;
                            })
                          }
                          onSelectFile={(path) => setDiffModalPath(path)}
                        />
                      )}
                    </div>
                  </>
                ) : (
                  <div className="ah-git-empty">非 Git 仓库目录</div>
                )}
              </div>
            ) : (
              <div className="ah-inspector-scroll">
                <div className="ah-inspector-section">
                  <h4>硬约束（L1 必带）</h4>
                  {detail.conversation.pinnedConstraints.length === 0 ? (
                    <p className="muted" style={{ fontSize: 12 }}>
                      点击消息下方的「钉选为约束」后，跨工具接力将强制带上。
                    </p>
                  ) : (
                    detail.conversation.pinnedConstraints.map((c) => (
                      <div
                        key={c.id}
                        className="ah-inspector-box"
                        style={{
                          display: "flex",
                          justifyContent: "space-between",
                          gap: 6,
                          marginBottom: 6,
                        }}
                      >
                        <span>{c.text}</span>
                        <button
                          type="button"
                          className="ah-icon-btn"
                          style={{ width: 20, height: 20 }}
                          onClick={() =>
                            void api
                              .agentHubUnpinConstraint(detail.conversation.id, c.id)
                              .then(() => loadDetail(detail.conversation.id))
                          }
                        >
                          <PinOff size={12} />
                        </button>
                      </div>
                    ))
                  )}
                </div>

                {detail.conversation.acceptedPlanMd && (
                  <div className="ah-inspector-section">
                    <h4>已批准方案（v{detail.conversation.acceptedPlanVersion}）</h4>
                    <div className="ah-inspector-box">
                      <ReactMarkdown remarkPlugins={[remarkGfm]}>
                        {detail.conversation.acceptedPlanMd}
                      </ReactMarkdown>
                    </div>
                  </div>
                )}

                {(detail.project.workspaceRoots?.length ?? 0) > 1 && (
                  <div className="ah-inspector-section">
                    <h4>源文件夹（{detail.project.workspaceRoots.length}）</h4>
                    <div className="ah-inspector-box ah-inspector-folders">
                      {detail.project.workspaceRoots.map((dir, idx) => (
                        <div
                          key={dir}
                          className="ah-inspector-folder-row"
                          title={dir}
                        >
                          <Folder size={12} />
                          <span className="ah-inspector-folder-name">
                            {extractFolderName(dir) || dir}
                          </span>
                          <span className="ah-folder-badge">
                            {idx === 0 ? "主目录" : "附加"}
                          </span>
                        </div>
                      ))}
                    </div>
                  </div>
                )}

                <div className="ah-inspector-section">
                  <h4>原生会话接力链</h4>
                  {detail.bindings.length === 0 ? (
                    <p className="muted" style={{ fontSize: 12 }}>
                      尚未建立原生会话绑定
                    </p>
                  ) : (
                    detail.bindings.map((b) => (
                      <div
                        key={b.id}
                        className="ah-inspector-box"
                        style={{ marginBottom: 6 }}
                      >
                        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                          <ProviderIcon agentType={b.connectionId} size={13} />
                          <strong>{b.connectionId}</strong>
                          <span className="ah-tag">gen {b.generation}</span>
                        </div>
                        <div className="muted" style={{ fontSize: 11, marginTop: 4 }}>
                          ID: {b.nativeSessionId.slice(0, 18)}… · 水位 {b.acknowledgedSeq}
                        </div>
                      </div>
                    ))
                  )}
                </div>
              </div>
            )}
          </aside>
        )}
      </div>

      {diffModalPath && detail && (
        <GitDiffModal
          conversationId={detail.conversation.id}
          git={detail.git}
          selectedPath={diffModalPath}
          onSelectPath={(path) => setDiffModalPath(path)}
          onRefreshGit={async () => {
            await loadDetail(detail.conversation.id);
          }}
          onClose={() => setDiffModalPath(null)}
        />
      )}

      {/* 底部紧凑用量条（若已固定到全局状态栏则不在页内重复渲染） */}
      {!usagePrefs.showInGlobalStatusbar && (
        <UsageBar
          connections={connections}
          snapshots={usage}
          refreshing={refreshingUsage}
          refreshingId={refreshingUsageId}
          showInGlobalStatusbar={usagePrefs.showInGlobalStatusbar}
          onToggleGlobalStatusbar={(next) => void toggleGlobalStatusbar(next)}
          onRefresh={() => void refreshUsage()}
          onRefreshOne={(id) => void refreshUsageOne(id)}
        />
      )}

      {projectModalOpen && (
        <Modal
          title={editingProjectId ? "编辑项目" : "创建项目"}
          className="ah-project-modal"
          onClose={() => {
            if (!savingProject) setProjectModalOpen(false);
          }}
          busy={savingProject}
        >
          <div className="ah-project-modal-form">
            <label className="ah-project-field-label">
              <span>项目名称</span>
              <div className="ah-project-name-field">
                <span className="ah-project-name-icon" aria-hidden="true">
                  <Folder size={16} />
                </span>
                <input
                  type="text"
                  autoFocus
                  placeholder="例如：栖点工作台"
                  value={projectNameInput}
                  onChange={(e) => setProjectNameInput(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") void submitProjectModal();
                  }}
                />
              </div>
            </label>

            <div className="ah-project-field-label">
              <div className="ah-project-folders-head">
                <span>源文件夹</span>
                {projectFolders.length > 0 && (
                  <span className="ah-project-folders-count">
                    已选 {projectFolders.length} 个
                  </span>
                )}
              </div>
              <div className="ah-folder-dropzone">
                {projectFolders.length === 0 ? (
                  <div className="ah-folder-empty">
                    <span className="ah-folder-empty-hint">
                      在此电脑上添加文件夹
                    </span>
                    <button
                      type="button"
                      className="ah-folder-add-pill"
                      onClick={() => void pickProjectFolders()}
                    >
                      <FolderPlus size={14} /> 添加
                    </button>
                  </div>
                ) : (
                  <>
                    <div className="ah-folder-list">
                      {projectFolders.map((dir, index) => (
                        <div key={dir} className="ah-folder-item">
                          <Folder size={14} className="ah-folder-item-icon" />
                          <div className="ah-folder-item-body">
                            <div className="ah-folder-item-top">
                              <span className="ah-folder-item-name">
                                {extractFolderName(dir) || dir}
                              </span>
                              {index === 0 && (
                                <span className="ah-folder-badge primary">
                                  主目录
                                </span>
                              )}
                            </div>
                            <span className="ah-folder-item-path" title={dir}>
                              {dir}
                            </span>
                          </div>
                          <div className="ah-folder-item-actions">
                            {index > 0 && (
                              <button
                                type="button"
                                className="ah-folder-promote-btn"
                                onClick={() => promotePrimaryFolder(dir)}
                              >
                                设为主目录
                              </button>
                            )}
                            <button
                              type="button"
                              className="ah-icon-btn ah-folder-remove-btn"
                              title="移除此文件夹"
                              aria-label={`移除 ${dir}`}
                              onClick={() => removeProjectFolder(dir)}
                            >
                              <X size={13} />
                            </button>
                          </div>
                        </div>
                      ))}
                    </div>
                    <div className="ah-folder-list-foot">
                      <button
                        type="button"
                        className="ah-folder-add-pill"
                        onClick={() => void pickProjectFolders()}
                      >
                        <FolderPlus size={14} /> 添加文件夹
                      </button>
                    </div>
                  </>
                )}
              </div>
            </div>

            <div className="ah-project-modal-foot">
              <button
                type="button"
                className="ah-project-cancel-btn"
                disabled={savingProject}
                onClick={() => setProjectModalOpen(false)}
              >
                取消
              </button>
              <button
                type="button"
                className="ah-project-submit-btn"
                disabled={
                  !projectNameInput.trim() ||
                  projectFolders.length === 0 ||
                  savingProject
                }
                onClick={() => void submitProjectModal()}
              >
                {savingProject
                  ? "保存中…"
                  : editingProjectId
                    ? "保存修改"
                    : "创建项目"}
              </button>
            </div>
          </div>
        </Modal>
      )}

      {newConvProject && (
        <Modal
          title={`新建共享会话 · ${newConvProject.name}`}
          onClose={() => setNewConvProject(null)}
        >
          <div style={{ display: "grid", gap: 12 }}>
            <label style={{ display: "grid", gap: 6, fontSize: 13 }}>
              <span>会话标题</span>
              <input
                type="text"
                autoFocus
                placeholder="例如：修复工单导出报错"
                value={newConvTitle}
                onChange={(e) => setNewConvTitle(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void confirmCreateConv();
                }}
              />
            </label>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" onClick={() => setNewConvProject(null)}>
                取消
              </button>
              <button
                type="button"
                className="primary"
                onClick={() => void confirmCreateConv()}
              >
                创建会话
              </button>
            </div>
          </div>
        </Modal>
      )}

      {renamingConv && (
        <Modal
          title="重命名会话"
          onClose={() => setRenamingConv(null)}
        >
          <div style={{ display: "grid", gap: 12 }}>
            <label style={{ display: "grid", gap: 6, fontSize: 13 }}>
              <span>新标题</span>
              <input
                type="text"
                autoFocus
                value={renameTitleInput}
                onChange={(e) => setRenameTitleInput(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Enter") void submitRenameConversation();
                }}
              />
            </label>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button type="button" onClick={() => setRenamingConv(null)}>
                取消
              </button>
              <button
                type="button"
                className="primary"
                disabled={!renameTitleInput.trim()}
                onClick={() => void submitRenameConversation()}
              >
                保存
              </button>
            </div>
          </div>
        </Modal>
      )}

      {deleteConfirm && (
        <Modal
          title={
            deleteConfirm.kind === "project" ? "删除项目" : "删除共享会话"
          }
          onClose={() => {
            if (!deletingTarget) setDeleteConfirm(null);
          }}
          busy={deletingTarget}
        >
          <div style={{ display: "grid", gap: 14 }}>
            <p style={{ margin: 0, fontSize: 13, lineHeight: 1.55 }}>
              {deleteConfirm.kind === "project"
                ? `确认删除项目「${deleteConfirm.project.name}」吗？其下 ${deleteConfirm.convCount} 条共享会话与附件记录将一并永久删除，不会删除磁盘上的源代码文件夹。`
                : `确认删除会话「${deleteConfirm.conv.title}」吗？相关消息、运行记录与受管附件将永久删除，不可恢复。`}
            </p>
            <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
              <button
                type="button"
                disabled={deletingTarget}
                onClick={() => setDeleteConfirm(null)}
              >
                取消
              </button>
              <button
                type="button"
                className="ah-danger-btn"
                disabled={deletingTarget}
                onClick={() => void confirmDeleteTarget()}
              >
                {deletingTarget ? "删除中…" : "确认删除"}
              </button>
            </div>
          </div>
        </Modal>
      )}

      {contextMenu &&
        typeof document !== "undefined" &&
        createPortal(
          (() => {
            const menuWidth = 204;
            const estHeight = contextMenu.kind === "conversation" ? 260 : 210;
            const left = Math.min(
              Math.max(8, contextMenu.x),
              window.innerWidth - menuWidth - 8,
            );
            const top = Math.min(
              Math.max(8, contextMenu.y),
              window.innerHeight - estHeight - 8,
            );
            const openSubLeft = left + menuWidth + 186 > window.innerWidth;
            return (
              <div
                ref={contextMenuRef}
                className="ah-ctx-menu"
                role="menu"
                style={{ left, top, width: menuWidth }}
                onContextMenu={(e) => e.preventDefault()}
              >
                {contextMenu.kind === "conversation" ? (
                  <>
                    <button
                      type="button"
                      className="ah-ctx-item"
                      role="menuitem"
                      onClick={() => {
                        const target = contextMenu.conv;
                        setContextMenu(null);
                        void togglePinConversation(target);
                      }}
                    >
                      {contextMenu.conv.pinned ? (
                        <PinOff size={14} />
                      ) : (
                        <Pin size={14} />
                      )}
                      <span>{contextMenu.conv.pinned ? "取消置顶" : "置顶"}</span>
                    </button>
                    <button
                      type="button"
                      className="ah-ctx-item"
                      role="menuitem"
                      onClick={() => {
                        const target = contextMenu.conv;
                        setContextMenu(null);
                        setRenamingConv(target);
                        setRenameTitleInput(target.title);
                      }}
                    >
                      <Pencil size={14} />
                      <span>重命名</span>
                    </button>
                    {activeMoveTargets.length > 0 && (
                      <>
                        <div className="ah-ctx-sep" />
                        <div className="ah-ctx-section-label">
                          {contextMenu.project.name}
                        </div>
                        <div
                          className="ah-ctx-sub-wrap"
                          onMouseEnter={() => setMoveSubmenuOpen(true)}
                          onMouseLeave={() => setMoveSubmenuOpen(false)}
                        >
                          <button
                            type="button"
                            className="ah-ctx-item has-sub"
                            role="menuitem"
                            onClick={() => setMoveSubmenuOpen((v) => !v)}
                          >
                            <FolderInput size={14} />
                            <span>移至项目</span>
                            <ChevronRight size={13} className="ah-ctx-arrow" />
                          </button>
                          {moveSubmenuOpen && (
                            <div
                              className={`ah-ctx-submenu ${openSubLeft ? "open-left" : ""}`}
                              role="menu"
                            >
                              {activeMoveTargets.map((proj) => (
                                <button
                                  key={proj.id}
                                  type="button"
                                  className="ah-ctx-item"
                                  role="menuitem"
                                  onClick={() => {
                                    const conv = contextMenu.conv;
                                    setContextMenu(null);
                                    setMoveSubmenuOpen(false);
                                    void moveConversation(conv, proj);
                                  }}
                                >
                                  <Folder size={13} />
                                  <span className="ah-ctx-item-text">
                                    {proj.name}
                                  </span>
                                </button>
                              ))}
                            </div>
                          )}
                        </div>
                      </>
                    )}
                    <div className="ah-ctx-sep" />
                    <button
                      type="button"
                      className="ah-ctx-item"
                      role="menuitem"
                      onClick={() => {
                        const target = contextMenu.conv;
                        setContextMenu(null);
                        void toggleArchiveConversation(target, !target.archived);
                      }}
                    >
                      {contextMenu.conv.archived ? (
                        <ArchiveRestore size={14} />
                      ) : (
                        <Archive size={14} />
                      )}
                      <span>
                        {contextMenu.conv.archived ? "取消归档" : "归档"}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="ah-ctx-item danger"
                      role="menuitem"
                      onClick={() => {
                        const target = contextMenu.conv;
                        setContextMenu(null);
                        setDeleteConfirm({ kind: "conversation", conv: target });
                      }}
                    >
                      <Trash2 size={14} />
                      <span>删除</span>
                    </button>
                  </>
                ) : (
                  <>
                    {!contextMenu.project.archived && (
                      <button
                        type="button"
                        className="ah-ctx-item"
                        role="menuitem"
                        onClick={() => {
                          const proj = contextMenu.project;
                          setContextMenu(null);
                          setNewConvProject(proj);
                          setNewConvTitle("");
                        }}
                      >
                        <Plus size={14} />
                        <span>新建共享会话</span>
                      </button>
                    )}
                    <button
                      type="button"
                      className="ah-ctx-item"
                      role="menuitem"
                      onClick={() => {
                        const proj = contextMenu.project;
                        setContextMenu(null);
                        void togglePinProject(proj);
                      }}
                    >
                      {contextMenu.project.pinned ? (
                        <PinOff size={14} />
                      ) : (
                        <Pin size={14} />
                      )}
                      <span>{contextMenu.project.pinned ? "取消置顶" : "置顶"}</span>
                    </button>
                    <button
                      type="button"
                      className="ah-ctx-item"
                      role="menuitem"
                      onClick={() => {
                        const proj = contextMenu.project;
                        setContextMenu(null);
                        openEditProjectModal(proj);
                      }}
                    >
                      <Pencil size={14} />
                      <span>编辑项目</span>
                    </button>
                    <div className="ah-ctx-sep" />
                    <button
                      type="button"
                      className="ah-ctx-item"
                      role="menuitem"
                      onClick={() => {
                        const proj = contextMenu.project;
                        setContextMenu(null);
                        void toggleArchiveProject(proj, !proj.archived);
                      }}
                    >
                      {contextMenu.project.archived ? (
                        <ArchiveRestore size={14} />
                      ) : (
                        <Archive size={14} />
                      )}
                      <span>
                        {contextMenu.project.archived ? "取消归档" : "归档"}
                      </span>
                    </button>
                    <button
                      type="button"
                      className="ah-ctx-item danger"
                      role="menuitem"
                      onClick={() => {
                        const proj = contextMenu.project;
                        const convCount = conversations.filter(
                          (c) => c.projectId === proj.id,
                        ).length;
                        setContextMenu(null);
                        setDeleteConfirm({
                          kind: "project",
                          project: proj,
                          convCount,
                        });
                      }}
                    >
                      <Trash2 size={14} />
                      <span>删除</span>
                    </button>
                  </>
                )}
              </div>
            );
          })(),
          document.body,
        )}
      {previewImage && (
        <ImageViewer
          src={previewImage.src}
          title={previewImage.alt || "图片预览"}
          alt={previewImage.alt || "图片放大预览"}
          onClose={() => setPreviewImage(null)}
        />
      )}
    </div>
  );
}
