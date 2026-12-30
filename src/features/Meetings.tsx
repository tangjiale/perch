import { Channel } from "@tauri-apps/api/core";
import type { MeetingRealtimeEvent, MeetingSpeechStatus } from "../lib/api";
import { subscribeNative } from "../lib/native-listener";
import { Link, useLocation } from "react-router-dom";
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type TextareaHTMLAttributes,
} from "react";
import {
  AudioLines,
  BookmarkPlus,
  Clock3,
  Download,
  FileText,
  GitBranch,
  ListChecks,
  Mic,
  Pencil,
  Plus,
  Play,
  Save,
  Search,
  Settings2,
  Square,
  Trash2,
  Users,
  WandSparkles,
  X,
} from "lucide-react";
import GlassSelect from "../components/GlassSelect";
import MeetingGroupList from "./meetings/MeetingGroupList";
import MeetingRetranscribe from "./meetings/MeetingRetranscribe";
import Modal from "../components/Modal";
import MeetingContextFields from "./meetings/MeetingContext";
import MeetingActions from "./meetings/MeetingActions";
import {
  MeetingSpeakerMarkDialog,
  MeetingSpeakerProfilesDialog,
  type SpeakerChoice,
} from "./meetings/MeetingSpeakers";
import { api, native } from "../lib/api";
import {
  defaultLocalMeetingSpeechModelId,
  eligibleMeetingSpeechModels,
  eligibleSummaryModels,
  localMeetingSpeechModels,
  type LocalMeetingSpeechModelId,
  type MeetingSpeechPreferences,
} from "../lib/meeting-speech";
import type { Snapshot } from "../lib/types";
import {
  layoutMindMap,
  defaultMeetingContext,
  makeMeeting,
  meetingMarkdown,
  meetingTime,
  mindMapSvg,
  type Meeting,
  type MeetingAction,
  type MeetingContext,
  type MeetingSegment,
  type MindMapNode,
  speakerLabel,
  stepCaptionReveal,
  waitForMeetingMarks,
} from "../lib/meetings";
import { MeetingRecorder } from "../lib/meeting-recorder";
import "./meetings.css";

type RecordingMode = "realtime" | "chunks" | "record";

interface PendingTranscript {
  meetingId: string;
  sessionId: string;
  segments: MeetingSegment[];
  hasSegmentIds: boolean;
  speakerNames: Record<string, string>;
}

interface SpeakerTarget {
  meetingId: string;
  segmentId: string;
  startMs: number;
  endMs: number;
  initialName: string;
  retry?: boolean;
}

const speechStatusLabels: Record<MeetingSpeechStatus["state"], string> = {
  ready: "已就绪",
  downloading: "下载中，可先仅录音",
  error: "安装失败，可先仅录音",
  missing: "安装后可实时转录，也可先仅录音",
};

function download(content: BlobPart, type: string, filename: string) {
  const url = URL.createObjectURL(new Blob([content], { type }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename.replace(/[\\/:*?"<>|]/g, "_");
  link.click();
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}
function fitTranscript(element: HTMLTextAreaElement) {
  if (!element.clientWidth) return;
  // 先恢复自然高度，编辑删字时也能收回空白；边框另计，避免最后一行被裁切。
  element.style.height = "auto";
  element.style.height = `${element.scrollHeight + element.offsetHeight - element.clientHeight}px`;
}
function TranscriptInput(props: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  const input = useRef<HTMLTextAreaElement>(null);
  useLayoutEffect(() => {
    if (input.current) fitTranscript(input.current);
  }, [props.value]);
  useLayoutEffect(() => {
    const element = input.current;
    if (!element) return;
    let width = element.getBoundingClientRect().width;
    const observer = new ResizeObserver(() => {
      const nextWidth = element.getBoundingClientRect().width;
      // 只响应宽度变化，避免自动增高反复触发自身测量。
      if (width !== nextWidth) {
        width = nextWidth;
        fitTranscript(element);
      }
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  return <textarea {...props} ref={input} />;
}

function LiveTranscriptText({
  text,
  active,
  className = "meeting-live-text",
}: {
  text: string;
  active: boolean;
  className?: string;
}) {
  const prefersReduced =
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const [shown, setShown] = useState(() =>
    !active || prefersReduced || Array.from(text).length > 10 ? text : "",
  );
  const shownRef = useRef(shown);
  const targetRef = useRef(text);
  const budgetRef = useRef(0);
  const rafRef = useRef<number | null>(null);
  const lastTimeRef = useRef<number | null>(null);

  shownRef.current = shown;
  targetRef.current = text;

  useEffect(() => {
    if (!active || prefersReduced) {
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
      lastTimeRef.current = null;
      budgetRef.current = 0;
      if (shownRef.current !== text) {
        shownRef.current = text;
        setShown(text);
      }
      return;
    }
    if (shownRef.current === text) {
      return;
    }
    const tick = (now: number) => {
      const prev = lastTimeRef.current ?? now;
      lastTimeRef.current = now;
      const elapsed = Math.max(0, now - prev);
      const step = stepCaptionReveal(
        shownRef.current,
        targetRef.current,
        elapsed,
        budgetRef.current,
      );
      budgetRef.current = step.budget;
      if (step.text !== shownRef.current) {
        shownRef.current = step.text;
        setShown(step.text);
      }
      if (!step.done) {
        rafRef.current = window.requestAnimationFrame(tick);
      } else {
        rafRef.current = null;
        lastTimeRef.current = null;
      }
    };
    if (rafRef.current === null) {
      lastTimeRef.current = null;
      rafRef.current = window.requestAnimationFrame(tick);
    }
    return () => {
      if (rafRef.current !== null) {
        window.cancelAnimationFrame(rafRef.current);
        rafRef.current = null;
      }
      lastTimeRef.current = null;
    };
  }, [text, active, prefersReduced]);

  return (
    <p className={className} aria-live="polite">
      <span>{shown}</span>
      {active && !prefersReduced && (
        <span className="meeting-live-caret" aria-hidden="true" />
      )}
    </p>
  );
}
async function mindMapPng(svg: string) {
  const url = URL.createObjectURL(new Blob([svg], { type: "image/svg+xml" }));
  const canvas = document.createElement("canvas");
  try {
    const image = new Image();
    image.src = url;
    await image.decode();
    const { naturalWidth: w, naturalHeight: h } = image;
    // 小图按两倍分辨率导出，大图限制画布面积和边长，避免 WebKit 分配失败。
    const scale = Math.min(2, 16384 / Math.max(w, h), Math.sqrt(16000000 / (w * h)));
    canvas.width = Math.floor(w * scale);
    canvas.height = Math.floor(h * scale);
    const context = canvas.getContext("2d");
    if (!context) throw new Error("画布不可用");
    context.drawImage(image, 0, 0, canvas.width, canvas.height);
    return await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob(blob => blob ? resolve(blob) : reject(new Error("编码失败")), "image/png"),
    );
  } finally {
    URL.revokeObjectURL(url);
    canvas.width = canvas.height = 0;
  }
}

function MindMap({ root }: { root: MindMapNode }) {
  const l = layoutMindMap(root);
  const viewport = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number } | null>(null);
  useLayoutEffect(() => {
    const view = viewport.current;
    if (view) view.scrollTop = (view.scrollHeight - view.clientHeight) / 2;
  }, [l.height]);
  return (
    <div
      ref={viewport}
      className="meeting-map"
      tabIndex={0}
      role="region"
      aria-label="脑图画布，可滚动或拖动查看"
      onPointerDown={event => {
        if (event.pointerType === "touch" || !event.isPrimary || event.button !== 0) return;
        const view = event.currentTarget;
        view.setPointerCapture(event.pointerId);
        drag.current = { x: event.clientX + view.scrollLeft, y: event.clientY + view.scrollTop };
      }}
      onPointerMove={event => {
        const view = event.currentTarget;
        if (!drag.current || !view.hasPointerCapture(event.pointerId)) return;
        view.scrollLeft = drag.current.x - event.clientX;
        view.scrollTop = drag.current.y - event.clientY;
      }}
      onLostPointerCapture={() => { drag.current = null; }}
    >
      <svg
        role="img"
        aria-label="会议脑图"
        width={l.width}
        height={l.height}
        viewBox={`0 0 ${l.width} ${l.height}`}
      >
        {l.edges.map((e) => {
          const a = l.nodes[e.from],
            b = l.nodes[e.to];
          return (
            <path
              key={`${e.from}-${e.to}`}
              d={`M${a.x + 190},${a.y + a.height / 2} C${a.x + 210},${a.y + a.height / 2} ${b.x - 20},${b.y + b.height / 2} ${b.x},${b.y + b.height / 2}`}
            />
          );
        })}
        {l.nodes.map((n) => (
          <g key={n.id}>
            <title>{n.label}</title>
            <rect x={n.x} y={n.y} width="190" height={n.height} rx="10" />
            <text className="meeting-map-text">
              {n.lines.map((line, i) => (
                <tspan key={i} x={n.x + 10} y={n.y + 21 + i * 18}>
                  {line}
                </tspan>
              ))}
            </text>
          </g>
        ))}
      </svg>
    </div>
  );
}
export default function Meetings({
  data,
  workspaceId,
  notify,
  mobileVersion = 0,
  onRecordingChange,
  onTasksChanged,
  onOpenTask,
}: {
  data: Snapshot;
  workspaceId: string;
  notify: (text: string) => void;
  mobileVersion?: number;
  onRecordingChange?: (recording: boolean) => void;
  onTasksChanged?: () => Promise<unknown>;
  onOpenTask?: (id: string) => void;
}) {
  const { pathname } = useLocation();
  const [speechStatus, setSpeechStatus] = useState<MeetingSpeechStatus>();
  const [speakerStatus, setSpeakerStatus] = useState<MeetingSpeechStatus>();
  const [speechStatusFailed, setSpeechStatusFailed] = useState(false);
  const [speechPreferences, setSpeechPreferences] = useState<MeetingSpeechPreferences>();
  const [speechPreferencesError, setSpeechPreferencesError] = useState(false);
  const [onlyRecord, setOnlyRecord] = useState(false);
  const [activeMode, setActiveMode] = useState<RecordingMode>();
  const [meetings, setMeetings] = useState<Meeting[]>([]),
    [current, setCurrent] = useState<Meeting>(),
    [search, setSearch] = useState(""),
    [tab, setTab] = useState<"transcript" | "minutes" | "actions" | "map">(
      "transcript",
    );
  const [exportingPng, setExportingPng] = useState(false);
  const [transcriptSearch, setTranscriptSearch] = useState("");
  const [editingSpeaker, setEditingSpeaker] = useState<Set<string>>();
  const [speakerFilter, setSpeakerFilter] = useState("all");
  const [speakerDialog, setSpeakerDialog] = useState<
    { workspaceId: string; target?: SpeakerTarget } | undefined
  >();
  const [speakerWarning, setSpeakerWarning] = useState<{ target: SpeakerTarget; message: string }>();
  const [pendingNameSync, setPendingNameSync] = useState<string>();
  const [diarizing, setDiarizing] = useState<string>();
  const [diarizeSeconds, setDiarizeSeconds] = useState(0);
  useEffect(() => {
    if (!diarizing) return;
    const start = Date.now();
    const timer = window.setInterval(() => setDiarizeSeconds(Math.floor((Date.now() - start) / 1000)), 1000);
    return () => clearInterval(timer);
  }, [diarizing]);
  // 旧录音的最后一个分片可能在切换工作空间后才提交，仍需等待原工作空间的标记。
  const marks = useMemo<{ speaker?: Promise<unknown>; marker?: Promise<unknown> }>(
    () => ({}),
    [workspaceId],
  );
  const chunkTranscriptionPromise = useRef<Promise<void> | undefined>(undefined);
  const [markerText, setMarkerText] = useState("");
  const [markerSaving, setMarkerSaving] = useState(false);
  const [markerRetry, setMarkerRetry] = useState(false);
  const [chunkTranscribing, setChunkTranscribing] = useState(false);
  const markerRequest = useRef<
    { id: string; meetingId: string; atMs: number; text: string } | undefined
  >(undefined);
  const [quickMarking, setQuickMarking] = useState(false);
  const chunkTranscriptionLock = useRef(false);
  const [busy, setBusy] = useState(""),
    [loading, setLoading] = useState(native),
    [loadFailed, setLoadFailed] = useState(false),
    [error, setError] = useState(""),
    [dirty, setDirty] = useState(false),
    [recording, setRecording] = useState(false),
    [elapsed, setElapsed] = useState(0),
    [pendingTranscripts, setPendingTranscripts] = useState<PendingTranscript[]>([]),
    [speakerError, setSpeakerError] = useState(""),
    [realtimeStatus, setRealtimeStatus] = useState(""),
    [chatId, setChatId] = useState(""),
    [deleting, setDeleting] = useState(false),
    [discardUpload, setDiscardUpload] = useState(false),
    [localReplay, setLocalReplay] = useState<string>(),
    [retranscribing, setRetranscribing] = useState(false),
    [unsavedAudio, setUnsavedAudio] = useState<
      { id: string; base64: string }[]
    >([]),
    [audioUrl, setAudioUrl] = useState("");
  const recorder = useRef<MeetingRecorder | undefined>(undefined),
    mounted = useRef(true),
    currentRef = useRef(current),
    started = useRef(0),
    baseDuration = useRef(0),
    audioRef = useRef("");
  const pendingRef = useRef<PendingTranscript[]>([]);
  const [clipId, setClipId] = useState<string>();
  const audioElement = useRef<HTMLAudioElement>(null);
  const audioRequest = useRef<Promise<string | undefined> | undefined>(
    undefined,
  );
  const audioCacheKey = useRef("");
  const audioGeneration = useRef(0);
  const diarizePromise = useRef<Promise<unknown> | undefined>(undefined);
  const pendingSeek = useRef<number | undefined>(undefined);
  const actionLock = useRef(false);
  const session = useRef<
      | {
          workspaceId: string;
          id: string;
          sessionId: string;
          failed: boolean;
          channel: Channel<MeetingRealtimeEvent>;
        }
      | undefined
    >(undefined),
    epoch = useRef(0),
    stopping = useRef<Promise<void> | undefined>(undefined);
  currentRef.current = current;
  function updatePendingTranscripts(update: (all: PendingTranscript[]) => PendingTranscript[]) {
    const next = update(pendingRef.current);
    pendingRef.current = next;
    setPendingTranscripts(next);
  }
  useEffect(() => {
    // 会议页面离开后仍挂载，返回时在后台刷新本机模型状态与语音设置，不清空已有状态和临时纪要模型。
    if (!native || !workspaceId || pathname !== "/meetings") return;
    setSpeechStatusFailed(false);
    setSpeechPreferencesError(false);
    let cancelled = false;
    let timer: number | undefined;
    let speakerTimer: number | undefined;
    let requestedWarmup = false;
    async function refreshSpeechStatus(model: LocalMeetingSpeechModelId, keepPolling = false) {
      try {
        const status = await api.meetingSpeechStatus(model);
        if (cancelled) return;
        setSpeechStatus(status);
        setSpeechStatusFailed(false);
        keepPolling = status.state === "downloading" || status.runtime === "loading";
        if (!status.unsupportedReason && status.state === "ready" && status.runtime === "cold" && !requestedWarmup) {
          requestedWarmup = true;
          await api.meetingSpeechPrepare(workspaceId);
          keepPolling = true;
        }
      } catch {
        if (cancelled) return;
        setSpeechStatus(undefined);
        setSpeechStatusFailed(true);
      }
      if (!cancelled && keepPolling)
        timer = window.setTimeout(() => void refreshSpeechStatus(model, true), 1000);
    }
    async function refreshSpeakerStatus() {
      try {
        const status = await api.meetingSpeakerModelStatus();
        if (cancelled) return;
        setSpeakerStatus(status);
        if (status.state === "downloading")
          speakerTimer = window.setTimeout(() => void refreshSpeakerStatus(), 1500);
      } catch {
        if (!cancelled) setSpeakerStatus(undefined);
      }
    }
    void refreshSpeakerStatus();
    void api.meetingSpeechPreferences(workspaceId).then(
      (preferences) => {
        if (cancelled) return;
        setSpeechPreferences(preferences);
        if (preferences.mode === "local") {
          void refreshSpeechStatus(preferences.localModelId ?? defaultLocalMeetingSpeechModelId);
        }
      },
      () => {
        if (!cancelled) setSpeechPreferencesError(true);
      },
    );
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
      window.clearTimeout(speakerTimer);
    };
  }, [pathname, workspaceId]);
  useEffect(() => {
    setEditingSpeaker(undefined);
    setChatId("");
    setTranscriptSearch("");
    setSpeakerFilter("all");
    setMarkerText("");
    setMarkerRetry(false);
    markerRequest.current = undefined;
  }, [workspaceId, current?.id]);
  const apiSpeechId = speechPreferences?.mode === "api" ? speechPreferences.modelId : "";
  const speechModel = apiSpeechId
    ? eligibleMeetingSpeechModels(data).find((model) => model.id === apiSpeechId)
    : undefined;
  const selectedSpeech = speechModel?.id ?? "";
  const localModelId = (speechPreferences?.mode === "local" ? speechPreferences.localModelId : undefined)
    ?? defaultLocalMeetingSpeechModelId;
  const localModelName = localMeetingSpeechModels[localModelId].name;
  const localDiarization = speechPreferences?.mode === "local" && !!speechPreferences.localSpeakerDiarization;
  const speakerModelReady = speakerStatus?.state === "ready" && !speakerStatus.unsupportedReason;
  const configuredMode = speechPreferences?.mode === "api" ? "chunks" : "realtime";
  const configuredReady = speechPreferences?.mode === "api"
    ? !!speechModel
    : speechPreferences?.mode === "local" && speechStatus?.state === "ready" && !speechStatus.unsupportedReason;
  const mode = activeMode ?? (!onlyRecord && configuredReady ? configuredMode : "record");
  const recordingModes = [
    {
      value: configuredMode,
      label: configuredMode === "chunks" ? "API 分片转录" : "本机实时转录",
      disabled: !configuredReady,
    },
    { value: "record", label: "仅录音" },
  ];
  useEffect(() => setOnlyRecord(false), [configuredMode, apiSpeechId, localModelId]);
  const chats = eligibleSummaryModels(data);
  const locked = !!busy || recording || loading || markerSaving || quickMarking;
  const preferredChat = chatId || speechPreferences?.summaryModelId;
  const selectedChat = preferredChat
    ? chats.find(m => m.id === preferredChat)?.id ?? ""
    : speechPreferences ? chats[0]?.id ?? "" : "";
  const canStartMode = (!!speechPreferences || speechPreferencesError) &&
    (mode === "record" || configuredReady);
  let localSpeechLabel = "正在检查模型…";
  if (speechStatusFailed) localSpeechLabel = "无法读取模型状态，可先仅录音";
  else if (speechStatus?.unsupportedReason) localSpeechLabel = `${speechStatus.unsupportedReason}，可先仅录音`;
  else if (speechStatus?.state === "ready" && speechStatus.runtime === "loading")
    localSpeechLabel = "正在后台预加载…";
  else if (speechStatus?.state === "ready" && speechStatus.runtime === "error")
    localSpeechLabel = "预加载失败，可在设置中重试";
  else if (speechStatus) localSpeechLabel = speechStatusLabels[speechStatus.state];
  const speechStatusLabel = speechPreferencesError
    ? "无法读取会议语音设置，可用系统默认麦克风仅录音"
    : !speechPreferences
      ? "正在读取会议语音设置…"
      : speechPreferences.mode === "api"
        ? speechModel
          ? `${speechModel.name} · API 分片转录`
          : "所选语音 API 已不可用，可先仅录音"
        : `${localModelName} · ${localSpeechLabel}`;
  function accept(m: Meeting, draft?: { baseline: Meeting; value: Meeting }) {
    if (!mounted.current) return;
    if (
      currentRef.current?.id === m.id &&
      currentRef.current.revision > m.revision
    )
      return;
    setMeetings((all) => all.some((item) => item.id === m.id && item.revision > m.revision)
      ? all
      : [m, ...all.filter((x) => x.id !== m.id)].sort((a, b) => b.updatedAt - a.updatedAt));
    if (!currentRef.current || currentRef.current.id === m.id) {
      let next = m;
      if (draft) {
        // 说话人独立落库。只把未保存的文本、标题和背景编辑叠回最新会议。
        const savedText = new Map(draft.baseline.segments.map((segment) => [segment.id, segment.text]));
        const changedText = new Map(draft.value.segments.filter((segment) =>
          savedText.get(segment.id) !== segment.text).map((segment) => [segment.id, segment.text]));
        const speakerNames = { ...m.speakerNames };
        for (const [key, name] of Object.entries(draft.value.speakerNames)) {
          if (draft.baseline.speakerNames[key] !== name && draft.baseline.speakerNames[key] === m.speakerNames[key]) {
            speakerNames[key] = name;
          }
        }
        next = {
          ...m,
          speakerNames,
          title: draft.value.title !== draft.baseline.title ? draft.value.title : m.title,
          context: draft.value.context !== draft.baseline.context ? draft.value.context : m.context,
          segments: m.segments.map((segment) => changedText.has(segment.id)
            ? { ...segment, text: changedText.get(segment.id)! } : segment),
          analysis: m.analysis && { ...m.analysis, stale: true },
        };
      }
      currentRef.current = next;
      setCurrent(next);
    }
  }
  function fail(e: unknown) {
    if (mounted.current) {
      setError(String(e));
      notify(String(e));
    }
  }
  function clearAudio() {
    audioGeneration.current++;
    audioRequest.current = undefined;
    audioCacheKey.current = "";
    pendingSeek.current = undefined;
    audioElement.current?.pause();
    if (audioRef.current.startsWith("blob:")) URL.revokeObjectURL(audioRef.current);
    audioRef.current = "";
    setAudioUrl("");
    setClipId(undefined);
  }
  async function loadMeetings() {
    const token = epoch.current;
    setLoading(true);
    setLoadFailed(false);
    setError("");
    try {
      const all = await api.meetingList(workspaceId);
      if (mounted.current && token === epoch.current) {
        setMeetings(all);
        setCurrent(all[0]);
      }
    } catch (e) {
      fail(e);
      if (mounted.current) setLoadFailed(true);
    } finally {
      if (mounted.current) setLoading(false);
    }
  }
  useEffect(() => {
    mounted.current = true;
    clearAudio();
    setMeetings([]);
    setCurrent(undefined);
    setDirty(false);
    setUnsavedAudio([]);
    setSpeechStatus(undefined);
    setSpeakerStatus(undefined);
    setSpeechPreferences(undefined);
    setChatId("");
    setRecording(false);
    setMarkerSaving(false);
    setQuickMarking(false);
    setActiveMode(undefined);
    setBusy("");
    updatePendingTranscripts(() => []);
    setSpeakerDialog(undefined);
    setSpeakerWarning(undefined);
    setDiarizing(undefined);
    setSpeakerError("");
    setRealtimeStatus("");
    if (native) void loadMeetings();
    return () => {
      mounted.current = false;
      epoch.current++;
      if (native) {
        void api
          .meetingNotchSync({
            active: false,
            elapsedSec: 0,
            level: 0,
            markCount: 0,
            realtimeMode: false,
            title: "",
            subtitle: "",
          })
          .catch(() => undefined);
      }
      const active = session.current;
      const pendingMarks = waitForMeetingMarks(marks.speaker, marks.marker);
      session.current = undefined;
      const rec = recorder.current;
      recorder.current = undefined;
      if (!stopping.current) void (async () => {
        try {
          await rec?.stop();
        } catch (e) {
          notify(`录音收尾失败：${String(e)}`);
        }
        await pendingMarks;
        if (active)
          await api
            .meetingRealtimeStop(
              active.workspaceId,
              active.id,
              active.sessionId,
            )
            .catch((e) => notify(`实时转录收尾失败：${String(e)}`));
      })();
      audioGeneration.current++;
      audioRequest.current = undefined;
      audioCacheKey.current = "";
      audioElement.current?.pause();
      if (audioRef.current) {
        if (audioRef.current.startsWith("blob:")) URL.revokeObjectURL(audioRef.current);
        audioRef.current = "";
      }
      onRecordingChange?.(false);
    };
  }, [workspaceId]);
  useEffect(() => {
    if (!native || !current?.segmentsTruncated) return;
    const id = current.id;
    const token = epoch.current;
    let cancelled = false;
    void api.meetingGet(workspaceId, id).then((full) => {
      if (!cancelled && mounted.current && token === epoch.current) accept(full);
    }).catch(() => undefined);
    return () => { cancelled = true; };
  }, [workspaceId, current?.id, current?.segmentsTruncated]);
  // 手机写入与本机转写可能连续到达。保留当前选中项，编辑或录音期间推迟刷新。
  useEffect(() => { if (!deleting) setDiscardUpload(false); }, [deleting]);
  const appliedMobileVersion = useRef(mobileVersion);
  const deferRefresh = locked || dirty || !!speakerDialog || !!diarizing || deleting ||
    !!localReplay || retranscribing || chunkTranscribing || !!unsavedAudio.length || !!pendingTranscripts.length;
  useEffect(() => {
    if (!native || deferRefresh || appliedMobileVersion.current === mobileVersion) return;
    let cancelled = false;
    const previous = currentRef.current;
    void api.meetingList(workspaceId).then(all => {
      if (cancelled || currentRef.current !== previous) return;
      appliedMobileVersion.current = mobileVersion;
      const next = all.find(item => item.id === previous?.id) ?? all[0];
      setMeetings(all);
      setLoadFailed(false);
      if (previous?.id !== next?.id || previous?.revision !== next?.revision) {
        if (previous?.id !== next?.id || previous?.durationMs !== next?.durationMs) clearAudio();
        setCurrent(next);
      }
    }).catch(() => {
      if (!cancelled) setLoadFailed(true);
    });
    return () => { cancelled = true; };
  }, [workspaceId, mobileVersion, deferRefresh, current]);
  useEffect(() => {
    onRecordingChange?.(recording || busy === "正在保存录音…");
  }, [recording, busy, onRecordingChange]);
  const notchLevelRef = useRef(0);
  const notchStateRef = useRef({
    recording: false,
    realtimeMode: false,
    markCount: 0,
    title: "会议录音",
    subtitle: "后台持续录音中",
  });
  const notchActionsRef = useRef<{ mark: () => void; stop: () => void }>({
    mark: () => undefined,
    stop: () => undefined,
  });
  notchActionsRef.current = {
    mark: () => void addMarker(),
    stop: () => void stop(),
  };
  const liveNotchSubtitle = useMemo(() => {
    if (!recording) return "";
    const latestPending = pendingTranscripts[pendingTranscripts.length - 1];
    const lastSeg = latestPending?.segments[latestPending.segments.length - 1];
    const rawText = (
      lastSeg?.text ||
      current?.segments[current.segments.length - 1]?.text ||
      realtimeStatus ||
      "后台持续录音中"
    ).trim();
    return rawText;
  }, [recording, pendingTranscripts, current?.segments, realtimeStatus]);
  useEffect(() => {
    notchStateRef.current = {
      recording,
      realtimeMode: activeMode === "realtime",
      markCount: current?.markers?.length ?? 0,
      title: current?.title?.trim() || "会议录音",
      subtitle: liveNotchSubtitle || "后台持续录音中",
    };
    if (!native) return;
    if (!recording) {
      notchLevelRef.current = 0;
      void api
        .meetingNotchSync({
          active: false,
          elapsedSec: 0,
          level: 0,
          markCount: 0,
          realtimeMode: false,
          title: "",
          subtitle: "",
        })
        .catch(() => undefined);
      return;
    }
    const elapsedSec = Math.floor(
      Math.max(0, (baseDuration.current + (Date.now() - started.current)) / 1000),
    );
    void api
      .meetingNotchSync({
        active: true,
        elapsedSec,
        level: notchLevelRef.current,
        markCount: notchStateRef.current.markCount,
        realtimeMode: notchStateRef.current.realtimeMode,
        title: notchStateRef.current.title,
        subtitle: notchStateRef.current.subtitle,
      })
      .catch(() => undefined);
  }, [recording, activeMode, current?.markers?.length, current?.title, liveNotchSubtitle]);
  useEffect(() => {
    if (!native) return;
    const dispose = subscribeNative<string>("mac-notch-recording-action", ({ payload }) => {
      if (payload === "mark") notchActionsRef.current.mark();
      else if (payload === "stop") notchActionsRef.current.stop();
    });
    return () => {
      void dispose();
    };
  }, []);
  useEffect(() => {
    if (!recording) return;
    const timer = window.setInterval(
      () => setElapsed(Date.now() - started.current),
      500,
    );
    return () => clearInterval(timer);
  }, [recording]);
  async function run(label: string, action: () => Promise<void>) {
    setError("");
    setBusy(label);
    try {
      await action();
    } catch (e) {
      fail(e);
    } finally {
      if (mounted.current) setBusy("");
    }
  }
  async function save() {
    if (!current) return;
    await run("正在保存…", async () => {
      const speakerNames = { ...current.speakerNames };
      for (const [id, name] of Object.entries(speakerNames)) {
        if (name === savedNames?.[id]) continue;
        if (name.trim()) speakerNames[id] = name.trim();
        else delete speakerNames[id];
      }
      const saved = await api.meetingSave(workspaceId, { ...current, speakerNames });
      accept(saved);
      setEditingSpeaker(undefined);
      if (namesEdited && speakerModelReady) setPendingNameSync(saved.id);
      setDirty(false);
    });
  }
  async function stop() {
    if (stopping.current) return stopping.current;
    const rec = recorder.current,
      active = session.current,
      token = epoch.current;
    // 先登记停止任务，再允许 flush 同步触发失败回调，避免重复收尾。
    const finishing = Promise.resolve().then(async () => {
      setBusy("正在保存录音…");
      setRecording(false);
      let stopError: unknown;
      try {
        await rec?.stop();
      } catch (e) {
        stopError = e;
      }
      // 先停止采集，再等待分片识别与标记，避免最终转录与标记争用同一版本。
      await chunkTranscriptionPromise.current?.catch(() => undefined);
      await waitForMeetingMarks(marks.speaker, marks.marker);
      if (active) {
        let saved: Meeting | undefined;
        let finalized = false;
        try {
          saved = await api.meetingRealtimeStop(
            active.workspaceId,
            active.id,
            active.sessionId,
          );
          finalized = true;
        } catch (e) {
          stopError = e;
          try {
            saved = (await api.meetingList(active.workspaceId)).find(
              (m) => m.id === active.id,
            );
          } catch {
            /* 保留未确认的转录，避免读取失败掩盖收尾错误。 */
          }
        }
        if (saved && mounted.current && token === epoch.current) {
          const savedIds = new Set(saved.segments.map((segment) => segment.id));
          accept(saved);
          updatePendingTranscripts((all) => all.flatMap((transcript) => {
            if (transcript.meetingId !== active.id) return [transcript];
            if (finalized && transcript.sessionId === active.sessionId) return [];
            const segments = transcript.segments.filter((segment) => !savedIds.has(segment.id));
            return segments.length ? [{ ...transcript, segments }] : [];
          }));
        }
      }
      if (mounted.current && token === epoch.current) {
        if (stopError) {
          fail(`录音收尾未全部完成：${String(stopError)}`);
        } else notify("录音已保存");
        setRealtimeStatus("");
        setSpeakerError("");
        setBusy("");
        setActiveMode(undefined);
        setElapsed(0);
      }
      if (session.current === active) session.current = undefined;
      if (recorder.current === rec) recorder.current = undefined;
    });
    stopping.current = finishing;
    try {
      await finishing;
    } finally {
      if (stopping.current === finishing) stopping.current = undefined;
    }
  }
  async function start() {
    if (
      !current ||
      dirty ||
      marks.marker ||
      marks.speaker ||
      quickMarking ||
      !native ||
      busy ||
      recording ||
      !canStartMode
    )
      return;
    const id = current.id,
      model = selectedSpeech,
      method = mode,
      inputDeviceId = speechPreferences?.inputDeviceId,
      token = epoch.current;
    const duration = current.durationMs;
    setActiveMode(method);
    setBusy(
      method === "realtime"
        ? `正在确认 ${localModelName} 状态…`
        : "正在打开麦克风…",
    );
    setError("");
    setSpeakerError("");
    setRealtimeStatus("");
    let active: typeof session.current;
    let appendFailed = false;
    let transcriptionFailed = false;
    let chunkTranscribeQueue = Promise.resolve();
    let speechReady = method !== "realtime";
    const valid = () => mounted.current && token === epoch.current;
    try {
      if (method === "realtime") {
        const status = await api.meetingSpeechStatus(localModelId);
        if (!valid()) return;
        setSpeechStatus(status);
        setSpeechStatusFailed(false);
        if (status.unsupportedReason) throw new Error(status.unsupportedReason);
        if (status.state !== "ready") throw new Error(`${localModelName} 尚未安装完成。`);
        if (status.runtime !== "ready") setBusy(`正在等候 ${localModelName} 就绪…`);
        const channel = new Channel<MeetingRealtimeEvent>();
        active = {
          workspaceId,
          id,
          sessionId: crypto.randomUUID(),
          failed: false,
          channel,
        };
        const linked = active;
        session.current = linked;
        channel.onmessage = (event) => {
          if (
            !valid() ||
            session.current !== linked ||
            event.sessionId !== linked.sessionId ||
            event.workspaceId !== workspaceId ||
            event.meetingId !== id
          )
            return;
          if (event.type === "delta") {
            const text = event.text?.trim();
            // 原生事件为当前会话的完整片段快照，允许原地修改和合并已有片段。
            const segments = event.lines?.length ? event.lines : text ? [{
              id: `realtime:${linked.sessionId}:0`,
              startMs: duration,
              endMs: Math.max(duration, currentRef.current?.durationMs ?? duration),
              text,
            }] : [];
            updatePendingTranscripts((all) => {
              const previous = all.find((transcript) => transcript.sessionId === linked.sessionId);
              return [
                ...all.filter((transcript) => transcript.sessionId !== linked.sessionId),
                ...(segments.length ? [{
                  meetingId: id,
                  sessionId: linked.sessionId,
                  segments,
                  hasSegmentIds: !!event.lines?.length,
                  speakerNames: { ...previous?.speakerNames, ...event.speakerNames },
                }] : []),
              ];
            });
            setRealtimeStatus(
              linked.failed
                ? "实时转录已中断，片段将在收尾时保存"
                : "正在实时识别",
            );
          } else if (event.type === "speakerError") {
            setSpeakerError(event.message || "说话人识别暂不可用");
          } else {
            linked.failed = true;
            setRealtimeStatus("实时转录已中断，录音继续保存");
            fail(event.message || "实时转录失败");
          }
        };
        await api.meetingRealtimeStart(
          workspaceId,
          id,
          "local",
          linked.sessionId,
          channel,
        );
        if (!valid()) {
          await api.meetingRealtimeStop(workspaceId, id, linked.sessionId);
          return;
        }
        if (linked.failed)
          throw new Error("本机实时转录启动失败");
        speechReady = true;
        setBusy("正在打开麦克风…");
        setRealtimeStatus("等待语音…");
      }
      const rec = new MeetingRecorder(
        async (chunkId, base64) => {
          if (appendFailed) {
            if (valid())
              setUnsavedAudio((all) => [...all, { id: chunkId, base64 }]);
            return;
          }
          let saved: Meeting;
          try {
            saved = await api.meetingAppendAudio(
              workspaceId,
              id,
              chunkId,
              base64,
            );
          } catch (e) {
            appendFailed = true;
            if (valid())
              setUnsavedAudio((all) => [...all, { id: chunkId, base64 }]);
            throw e;
          }
          if (valid()) {
            if (audioRef.current || audioRequest.current) clearAudio();
            accept(saved);
          }
          if (method === "chunks" && !transcriptionFailed) {
            // 与实时模式保持一致：独立串行识别队列，避免远端 API 慢响应阻塞本地音频落盘并掐断麦克风。
            chunkTranscribeQueue = chunkTranscribeQueue.then(async () => {
              if (transcriptionFailed) return;
              chunkTranscriptionLock.current = true;
              if (valid()) setChunkTranscribing(true);
              try {
                await waitForMeetingMarks(marks.speaker, marks.marker);
                const result = await api.meetingTranscribe(workspaceId, id, model, chunkId);
                if (valid()) accept(result);
              } catch (e) {
                transcriptionFailed = true;
                if (valid()) fail(`音频已保存，但转录失败；可稍后重新转录：${String(e)}`);
              } finally {
                chunkTranscriptionLock.current = false;
                if (valid()) setChunkTranscribing(false);
              }
            });
            chunkTranscriptionPromise.current = chunkTranscribeQueue;
          }
        },
        (e) => {
          if (valid()) {
            fail(e);
            void stop();
          }
        },
        method === "realtime" ? 0.16 : 10,
        inputDeviceId,
        active ? {
          push: async (chunkId) => {
            if (active && !active.failed)
              await api.meetingRealtimePush(workspaceId, id, active.sessionId, chunkId);
          },
          failed: (error) => {
            if (!active || active.failed) return;
            active.failed = true;
            if (valid()) {
              setRealtimeStatus("实时转录已中断，录音继续保存");
              fail(`音频已保存，但实时转录失败：${String(error)}`);
            }
          },
        } : undefined,
        (level) => {
          notchLevelRef.current = level;
          if (!native || !notchStateRef.current.recording) return;
          const elapsedSec = Math.floor(
            Math.max(0, (baseDuration.current + (Date.now() - started.current)) / 1000),
          );
          void api
            .meetingNotchSync({
              active: true,
              elapsedSec,
              level,
              markCount: notchStateRef.current.markCount,
              realtimeMode: notchStateRef.current.realtimeMode,
              title: notchStateRef.current.title,
              subtitle: notchStateRef.current.subtitle,
            })
            .catch(() => undefined);
        },
      );
      recorder.current = rec;
      await rec.start();
      if (!valid()) {
        await rec.stop();
        return;
      }
      started.current = Date.now();
      baseDuration.current = duration;
      setElapsed(0);
      setRecording(true);
      if (method === "realtime") setTab("transcript");
    } catch (e) {
      if (valid()) {
        setRealtimeStatus("");
        setActiveMode(undefined);
        fail(
          speechReady
            ? `麦克风启动失败，请检查设备与录音权限。${String(e)}`
            : `本机实时转录启动失败，可在会议语音设置中查看状态，或切换为仅录音。${String(e)}`,
        );
      }
      const failedSession = active;
      if (failedSession)
        await api
          .meetingRealtimeStop(workspaceId, id, failedSession.sessionId)
          .then((saved) => {
            if (!valid()) return;
            accept(saved);
            updatePendingTranscripts((all) => all.filter((transcript) => transcript.sessionId !== failedSession.sessionId));
          })
          .catch(() => undefined);
      if (session.current === active) session.current = undefined;
      recorder.current = undefined;
    } finally {
      if (valid()) setBusy("");
    }
  }
  async function retranscribe() {
    if (!current || !selectedSpeech) return;
    await run("正在完整转录…", async () => {
      clearAudio();
      accept(
        await api.meetingTranscribe(workspaceId, current.id, selectedSpeech),
      );
      setRetranscribing(false);
    });
  }
  async function recognizeSpeakers(source = current, syncNames = false) {
    if (!source || !speakerModelReady || (!syncNames && dirty) || locked || diarizing) return;
    const token = epoch.current;
    const valid = () => mounted.current && epoch.current === token;
    setDiarizeSeconds(0);
    setDiarizing(source.id);
    setError("");
    const task = (async () => {
      try {
        const result = await api.meetingDiarize(workspaceId, source.id, source.revision, syncNames);
        if (!valid()) return;
        // 后台识别期间可以浏览其他会议或继续校对。只合并发起时同一版本的草稿。
        const latest = currentRef.current;
        const draft = latest && latest.id === source.id && latest.revision === source.revision && latest !== source
          ? { baseline: source, value: latest } : undefined;
        accept(result.meeting, draft);
        if (result.pending) notify(`已匹配 ${result.assigned} 段，另有 ${result.pending} 段待确认`);
        else if (syncNames) notify(result.assigned ? `已同步本场另外 ${result.assigned} 段发言的姓名` : "未找到可确认的其他匹配发言");
        else notify(result.assigned ? `已标注 ${result.assigned} 段说话人` : "暂无可新增的说话人标注");
      } catch (error) {
        if (!valid()) return;
        if (currentRef.current?.id === source.id) fail(syncNames ? `姓名已保留，本场匹配未完成：${String(error)}` : error);
        else notify(String(error));
      } finally {
        if (valid()) setDiarizing(undefined);
      }
    })();
    diarizePromise.current = task;
    try {
      await task;
    } finally {
      if (diarizePromise.current === task) diarizePromise.current = undefined;
    }
  }
  // 录音期间片段还会重切，等最终转录入库再匹配。连续标记合并为一次最新版本的识别。
  useEffect(() => {
    if (!pendingNameSync || activeMode || locked || diarizing || !speakerModelReady) return;
    const source = meetings.find(m => m.id === pendingNameSync);
    setPendingNameSync(undefined);
    if (source?.audioChunks && source.segments.some(s => !s.speaker || !source.speakerNames[s.speaker])) {
      void recognizeSpeakers(source, true);
    }
  }, [pendingNameSync, activeMode, locked, diarizing, speakerModelReady, meetings]);
  function speakerSegment(meeting: Meeting | undefined, target: SpeakerTarget) {
    if (meeting?.id !== target.meetingId) return;
    const saved = meeting.segments.find((segment) => segment.id === target.segmentId);
    if (saved) {
      if (saved.startMs !== target.startMs || saved.endMs !== target.endMs) return;
      return { revision: meeting.revision };
    }
    const live = session.current;
    if (live?.workspaceId !== workspaceId || live.id !== meeting.id) return;
    const preview = pendingRef.current.find((item) => item.sessionId === live.sessionId && item.hasSegmentIds);
    const segment = preview?.segments.find((item) => item.id === target.segmentId);
    if (!segment) return;
    // 实时尾段拆分可能复用同一 ID。起点移动时，至少要覆盖两段各自一半的时间。
    const overlap = Math.min(segment.endMs, target.endMs) - Math.max(segment.startMs, target.startMs);
    const longerDuration = Math.max(segment.endMs - segment.startMs, target.endMs - target.startMs);
    if (segment.startMs === target.startMs || (overlap > 0 && overlap * 2 >= longerDuration)) {
      return { sessionId: live.sessionId };
    }
  }
  async function markSpeaker(target: SpeakerTarget, choice: SpeakerChoice) {
    const token = epoch.current;
    const valid = () => mounted.current && token === epoch.current && currentRef.current?.id === target.meetingId;
    // 收尾、API 分片转录及后台说话人识别可能更新同一会议版本，等它们完成后再定位片段。
    while (valid()) {
      const inProgress = stopping.current ?? chunkTranscriptionPromise.current ?? diarizePromise.current ?? marks.marker ?? marks.speaker;
      if (!inProgress) break;
      await inProgress.catch(() => undefined);
    }
    const selection = valid() && speakerSegment(currentRef.current, target);
    if (!selection) throw new Error("此转录片段已变化，请重新选择。");
    const { sessionId, revision } = selection;
    const baseline = meetings.find((meeting) => meeting.id === target.meetingId);
    const draft = dirty && baseline && currentRef.current ? { baseline, value: currentRef.current } : undefined;
    const request = api.meetingMarkSpeaker(workspaceId, target.meetingId, {
      ...choice,
      segmentId: target.segmentId,
      startMs: target.startMs,
      endMs: target.endMs,
      ...(sessionId ? { sessionId } : { revision }),
    });
    marks.speaker = request;
    try {
      const result = await request;
      if (!valid()) return;
      accept(result.meeting, draft);
      setSpeakerDialog(undefined);
      if (speakerModelReady && !choice.singleSegment) setPendingNameSync(target.meetingId);
      setSpeakerWarning(result.warning ? {
        target: { ...target, initialName: choice.name ?? target.initialName, retry: true },
        message: result.warning,
      } : undefined);
      notify(result.warning || (result.remembered ? "声纹已保存，可在说话人管理中查看" : "已保存本次说话人标记"));
    } catch (cause) {
      if (valid() && !sessionId && /会议已被修改/.test(String(cause))) {
        const latest = (await api.meetingList(workspaceId).catch(() => []))
          .find((meeting) => meeting.id === target.meetingId);
        if (valid() && latest) {
          accept(latest, draft);
          throw new Error("已读取最新会议。请核对片段后再次保存标记。");
        }
      }
      throw cause;
    } finally {
      if (marks.speaker === request) marks.speaker = undefined;
    }
  }
  function edit(value: Partial<Meeting>) {
    setCurrent(
      (m) =>
        m && {
          ...m,
          ...value,
          analysis:
            m.analysis &&
            (value.speakerNames || value.segments ||
              value.context ||
              value.title)
              ? { ...m.analysis, stale: true }
              : m.analysis,
        },
    );
    setDirty(true);
  }
  const context = { ...defaultMeetingContext(), ...current?.context };
  function editContext(value: MeetingContext) {
    edit({ context: value });
  }
  async function loadAudio(segmentId?: string): Promise<string | undefined> {
    if (!current) return;
    const meetingId = current.id;
    const cacheKey = `${meetingId}:${segmentId ?? ""}:${current.durationMs}`;
    if (audioRef.current && audioCacheKey.current === cacheKey) return audioRef.current;
    if (audioRef.current && audioCacheKey.current !== cacheKey) clearAudio();
    if (audioRequest.current) return audioRequest.current;
    const token = epoch.current;
    const generation = audioGeneration.current;
    const request = (async () => {
      const { url } = await api.meetingAudioStream(workspaceId, meetingId, segmentId);
      if (
        !mounted.current ||
        token !== epoch.current ||
        generation !== audioGeneration.current ||
        currentRef.current?.id !== meetingId
      )
        return;
      audioRef.current = url;
      audioCacheKey.current = cacheKey;
      setClipId(segmentId);
      setAudioUrl(url);
      return url;
    })();
    audioRequest.current = request;
    try {
      return await request;
    } finally {
      if (audioRequest.current === request) audioRequest.current = undefined;
    }
  }
  async function exportAudio(segmentId?: string, filename?: string) {
    if (!current || !native) return;
    await run("正在导出 WAV…", async () => {
      const saved = await api.meetingAudioExport(
        workspaceId,
        current.id,
        segmentId,
        filename,
      );
      if (saved) notify("录音已导出");
    });
  }
  function seekAudio() {
    const player = audioElement.current;
    const seconds = pendingSeek.current;
    if (
      !player ||
      seconds === undefined ||
      player.readyState < 1 ||
      player.src !== audioRef.current
    )
      return;
    pendingSeek.current = undefined;
    player.currentTime = Math.min(
      seconds,
      Number.isFinite(player.duration) ? player.duration : seconds,
    );
    void player.play().catch(() => {
      if (mounted.current) notify("录音已定位，请点击播放器继续播放。");
    });
  }
  async function playSegment(startMs: number, segmentId?: string) {
    if (locked || !current?.audioChunks) return;
    if (segmentId !== clipId) clearAudio();
    pendingSeek.current = segmentId ? 0 : startMs / 1000;
    await run("正在定位录音…", async () => {
      try {
        if (await loadAudio(segmentId)) seekAudio();
      } catch (error) {
        pendingSeek.current = undefined;
        throw error;
      }
    });
  }
  async function addMarker() {
    const meeting = currentRef.current;
    if (
      !meeting ||
      !meeting.durationMs ||
      marks.marker ||
      marks.speaker ||
      quickMarking ||
      stopping.current ||
      diarizing === meeting.id ||
      chunkTranscriptionLock.current ||
      loading ||
      dirty ||
      busy
    )
      return;
    const token = epoch.current;
    const valid = () =>
      mounted.current &&
      token === epoch.current &&
      currentRef.current?.id === meeting.id;
    const request = markerRequest.current ?? {
      id: crypto.randomUUID(),
      meetingId: meeting.id,
      atMs: meeting.durationMs,
      text: markerText.trim() || "重点",
    };
    markerRequest.current = request;
    setError("");
    setMarkerSaving(true);
    try {
      const operation = api.meetingAddMarker(
        workspaceId,
        request.meetingId,
        request.id,
        request.atMs,
        request.text,
      );
      marks.marker = operation;
      const saved = await operation;
      if (valid()) {
        accept(saved);
        markerRequest.current = undefined;
        setMarkerRetry(false);
        setMarkerText("");
      }
    } catch (error) {
      if (valid()) {
        setMarkerRetry(true);
        fail(
          `重点标记保存未确认，请点击“重试标记”；录音与已保存文字仍保留。${String(error)}`,
        );
      }
    } finally {
      marks.marker = undefined;
      if (token === epoch.current) setMarkerSaving(false);
    }
  }
  async function changeAction(action: MeetingAction, completed?: boolean) {
    if (
      !current ||
      !action.id ||
      actionLock.current ||
      locked ||
      dirty ||
      current.analysis?.stale
    )
      return;
    const meeting = current;
    const token = epoch.current;
    const valid = () =>
      mounted.current &&
      token === epoch.current &&
      currentRef.current?.id === meeting.id;
    actionLock.current = true;
    try {
      await run(
        completed === undefined ? "正在转为任务…" : "正在更新行动项…",
        async () => {
          if (completed !== undefined) {
            const saved = await api.meetingActionComplete(
              workspaceId,
              meeting.id,
              action.id!,
              completed,
              meeting.revision,
            );
            if (valid()) accept(saved);
            return;
          }
          const result = await api.meetingActionTask(
            workspaceId,
            meeting.id,
            action.id!,
            meeting.revision,
          );
          if (!valid()) return;
          accept(result.meeting);
          try {
            const refreshed = await onTasksChanged?.();
            if (
              refreshed &&
              typeof refreshed === "object" &&
              "error" in refreshed &&
              refreshed.error
            )
              throw refreshed.error;
          } catch {
            if (valid())
              fail(
                "任务已创建，但任务列表刷新失败。请刷新后到“我的任务”查看，不要重复创建。",
              );
            return;
          }
          if (valid())
            notify("行动项已转为本地任务，负责人和期限已保留在任务说明中。");
        },
      );
    } finally {
      actionLock.current = false;
    }
  }
  const shown = meetings.filter((m) =>
    `${m.title} ${m.segments.map((s) => s.text).join(" ")}`
      .toLowerCase()
      .includes(search.toLowerCase()),
  );
  const savedSegments = current?.segments ?? [];
  const canSyncNames = speakerModelReady && savedSegments.some(s => s.speaker && current?.speakerNames[s.speaker])
    && savedSegments.some(s => !s.speaker || !current?.speakerNames[s.speaker]);
  const savedSegmentIds = new Set(savedSegments.map((segment) => segment.id));
  const currentPreviews = pendingTranscripts.filter((transcript) => transcript.meetingId === current?.id);
  const pendingSegments = currentPreviews
    .flatMap((transcript) => transcript.segments)
    .filter((segment) => !savedSegmentIds.has(segment.id));
  const transcriptSegments = [...savedSegments, ...pendingSegments];
  const previewBySegment = new Map(currentPreviews.flatMap((preview) =>
    preview.segments.map((segment) => [segment.id, preview] as const)));
  const previewSpeakerNames = Object.assign({}, ...currentPreviews.map((preview) => preview.speakerNames)) as Record<string, string>;
  const participantOptions = context.participants.map(person => ({ value: `person:${person}`, label: person }));
  participantOptions.push({ value: "more", label: "更多标记选项…" });
  const speakerTarget = speakerDialog?.target;
  const speakerDialogVisible = pathname === "/meetings" && speakerDialog?.workspaceId === workspaceId;
  const canMarkSpeaker = native && !quickMarking && !markerSaving && !loading && (!busy || busy === "正在保存录音…");
  // 相同姓名只在本场合并展示，保留原始编号以便单独纠正某一段。
  const speakerCounts = new Map<string, number>();
  const groupsByName = new Map<string, string>();
  const speakerKeys = new Map<string, string>();
  const groupIds = new Map<string, string[]>();
  for (const { speaker: id, speakerCandidate } of transcriptSegments) {
    let key = speakerCandidate ? "candidate" : "unmarked";
    if (id) {
      key = speakerKeys.get(id) ?? "";
      if (!key) {
        const name = (current?.speakerNames[id] ?? previewSpeakerNames[id] ?? "").trim();
        // 输入时保留焦点，避免中文输入法组词途中与已有姓名意外合并。
        const identity = editingSpeaker?.has(id) ? "editing" : name ? `name:${name}` : `id:${id}`;
        key = groupsByName.get(identity) ?? `speaker:${id}`;
        groupsByName.set(identity, key);
        speakerKeys.set(id, key);
        if (!groupIds.has(key)) groupIds.set(key, []);
        groupIds.get(key)!.push(id);
      }
    }
    speakerCounts.set(key, (speakerCounts.get(key) ?? 0) + 1);
  }
  const speakerRows = [...groupIds];
  const savedNames = meetings.find(m => m.id === current?.id)?.speakerNames;
  const namesEdited = dirty && [...speakerKeys.keys()].some(id =>
    current?.speakerNames[id] !== savedNames?.[id]);
  const activeFilter = speakerFilter.startsWith("speaker:")
    ? speakerKeys.get(speakerFilter.slice(8)) ?? "all"
    : speakerFilter !== "all" && !speakerCounts.has(speakerFilter) ? "all" : speakerFilter;
  useEffect(() => {
    if (activeFilter !== speakerFilter) setSpeakerFilter(activeFilter);
  }, [speakerFilter, activeFilter]);
  const segmentSpeakerLabel = (key: string) =>
    key === "unmarked"
      ? "未知说话人"
      : key === "candidate" ? "待确认"
      : current?.speakerNames[key.slice(8)] || previewSpeakerNames[key.slice(8)] ||
        speakerLabel(key.slice(8), transcriptSegments);
  const transcriptQuery = transcriptSearch.trim().toLocaleLowerCase();
  const newestSegments = transcriptSegments
    .filter(
      (segment) =>
        (activeFilter === "all" ||
          (segment.speaker ? speakerKeys.get(segment.speaker) : segment.speakerCandidate ? "candidate" : "unmarked") === activeFilter) &&
        segment.text
          .toLocaleLowerCase()
          .includes(transcriptQuery),
    )
    .sort((a, b) => b.startMs - a.startMs);
  const latestPendingId = newestSegments.find(
    (segment) => !savedSegmentIds.has(segment.id),
  )?.id;
  const pendingActions =
    current?.analysis?.actionItems.filter((action) => {
      if (action.taskId) {
        const linked = data.tasks.find((task) => task.id === action.taskId);
        if (linked) return !linked.closedWithoutCompletion && linked.status !== "done";
      }
      return !action.completed;
    }).length ?? 0;
  const recordingStatus = {
    realtime: `${localModelName} · ${realtimeStatus || "本机实时转录中"}`,
    chunks: "录音中 · 每约 10 秒通过 API 转录",
    record: "录音中 · 仅保存音频",
  }[mode];
  const speechSettingsLink = !locked && native && (
    <Link className="meeting-speech-link" to="/settings?tab=meeting-speech">
      <Settings2 size={14} /> 会议语音设置
    </Link>
  );
  return (
    <section className="meetings-page">
      <aside className="meeting-sidebar">
        <header>
          <h2>会议</h2>
          <button
            className="primary"
            disabled={!native || locked || dirty}
            onClick={() =>
              run("正在新建…", async () => {
                clearAudio();
                const m = await api.meetingSave(workspaceId, makeMeeting());
                accept(m);
                setCurrent(m);
                setTab("transcript");
              })
            }
          >
            <Plus size={15} />
            新建
          </button>
        </header>
        <label className="meeting-search">
          <Search size={15} />
          <input
            aria-label="搜索会议"
            placeholder="搜索会议或转录内容"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
          />
        </label>
        <MeetingGroupList
          key={workspaceId}
          workspaceId={workspaceId}
          enabled={native}
          meetings={shown}
          searching={!!search}
          selected={current?.id}
          disabled={locked || dirty}
          onSelect={m => {
            setCurrent(m);
            setTab("transcript");
            setError("");
            clearAudio();
          }}
          speakerButton={native && (
            <button onClick={() => setSpeakerDialog({ workspaceId })}>
              <Users size={15} /> 说话人管理
            </button>
          )}
        >
          {loading && <p className="meeting-empty-small" role="status">正在加载会议…</p>}
          {loadFailed && <button onClick={() => void loadMeetings()}>重新加载会议</button>}
          {!shown.length && !loading && !loadFailed && (
            <p className="meeting-empty-small">
              {search ? "没有匹配的会议" : "新建会议，记录每一个重要决定。"}
            </p>
          )}
        </MeetingGroupList>
      </aside>
      <div className="meeting-detail">
        {!native && (
          <p className="meeting-notice">
            请在栖点桌面应用中使用会议录音与本地保存。
          </p>
        )}
        {error && (
          <div className="meeting-error" role="alert">
            {error}
          </div>
        )}
        {unsavedAudio.length > 0 && (
          <div className="meeting-error" role="alert">
            有 {unsavedAudio.length}{" "}
            个录音片段保存结果未确认，请先导出备份再离开工作空间。
            {unsavedAudio.map((chunk, i) => (
              <button
                key={chunk.id}
                onClick={() =>
                  download(
                    Uint8Array.from(atob(chunk.base64), (c) => c.charCodeAt(0)),
                    "audio/wav",
                    `未确认录音-${i + 1}.wav`,
                  )
                }
              >
                导出片段 {i + 1}
              </button>
            ))}
          </div>
        )}
        {!current ? (
          <div className="meeting-empty">
            <AudioLines size={38} />
            <h2>让讨论留下清晰的结论</h2>
            <p>录制会议、整理发言，再生成纪要与会议脑图。</p>
            <p>从左侧新建一场会议开始。</p>
            {native && <p role="status">{speechStatusLabel}</p>}
            {speechSettingsLink}
          </div>
        ) : (
          <>
            <header className="meeting-heading">
              <input
                aria-label="会议名称"
                value={current.title}
                disabled={locked}
                onChange={(e) => edit({ title: e.target.value })}
              />
              <div>
                <button disabled={!dirty || locked} onClick={save}>
                  <Save size={15} />
                  保存{dirty ? "修改" : ""}
                </button>
                <button
                  className="icon-button"
                  title="删除会议"
                  disabled={locked || dirty}
                  onClick={() => setDeleting(true)}
                >
                  <Trash2 className="danger" size={16} />
                </button>
              </div>
            </header>
            <MeetingContextFields
              key={current.id}
              meeting={current}
              value={context}
              disabled={locked}
              onChange={editContext}
            />
            <div className="meeting-record-bar">
              <button
                className={recording ? "meeting-stop" : "primary"}
                disabled={
                  !native || !!busy ||
                  dirty ||
                  (!recording && (markerSaving || quickMarking || !canStartMode))
                }
                onClick={recording ? stop : start}
              >
                {recording ? <Square size={15} /> : <Mic size={16} />}{" "}
                {recording
                  ? "结束录音"
                  : current.audioChunks
                    ? "继续录音"
                    : "开始录音"}
              </button>
              <span className={`meeting-duration ${recording ? "active" : ""}`}>
                {recording && <i />}
                {meetingTime(
                  recording
                    ? baseDuration.current + elapsed
                    : current.durationMs,
                )}
              </span>
              <div className="meeting-record-options">
                <label>
                  录音模式
                  <GlassSelect
                    aria-label="录音模式"
                    value={mode}
                    disabled={locked}
                    options={recordingModes}
                    onValueChange={(value) => setOnlyRecord(value === "record")}
                  />
                </label>
                {current.audioChunks > 0 && (
                  <button
                    disabled={locked}
                    onClick={() =>
                      run("正在读取录音…", async () => {
                        if (clipId) clearAudio();
                        await loadAudio();
                      })
                    }
                  >
                    <Play size={15} /> 播放 / 下载录音
                  </button>
                )}
              </div>
            </div>
            <div className="meeting-record-status">
              <span className={busy ? "meeting-state feedback-progress" : "meeting-state"} role="status">
                {busy || (recording ? recordingStatus : speechStatusLabel)}
              </span>
              {speechSettingsLink}
              {localDiarization && !speakerModelReady && !locked && (
                <span className="meeting-hint feedback-warning">说话人模型未就绪，仍可实时转录</span>
              )}
              {activeMode === "realtime" && speakerError && (
                <span className="meeting-hint feedback-warning" role="status">{speakerError}。实时文字转录继续。</span>
              )}
              {!recording && !!current.audioChunks && (
                <span className="meeting-record-count">已保存 {current.audioChunks} 个音频片段</span>
              )}
            </div>
            <div className="meeting-marker-bar">
              <label className="meeting-marker-input">
                <BookmarkPlus size={15} />
                <input
                  aria-label="重点备注"
                  value={markerText}
                  maxLength={500}
                  placeholder="补充一句重点，或直接打点"
                  disabled={
                    loading || dirty || !!busy || markerSaving || markerRetry
                  }
                  onChange={(event) => setMarkerText(event.target.value)}
                  onKeyDown={(event) => {
                    if (
                      event.key === "Enter" &&
                      !event.nativeEvent.isComposing
                    ) {
                      event.preventDefault();
                      void addMarker();
                    }
                  }}
                />
              </label>
              <button
                disabled={
                  loading ||
                  dirty ||
                  !!busy ||
                  markerSaving ||
                  quickMarking ||
                  diarizing === current.id ||
                  chunkTranscribing ||
                  !current.durationMs
                }
                title={
                  chunkTranscribing
                    ? "当前分片正在识别，完成后可继续标记"
                    : "记录最近已保存音频的位置，方便会后回听"
                }
                onClick={() => void addMarker()}
              >
                {markerSaving
                  ? "正在保存标记…"
                  : markerRetry
                    ? "重试标记"
                    : "标记重点"}
              </button>
            </div>
            {audioUrl && !clipId && (
              <div className="meeting-audio">
                <audio
                  controls
                  ref={audioElement}
                  src={audioUrl}
                  onLoadedMetadata={seekAudio}
                  aria-label="会议录音播放器"
                />
                <button
                  type="button"
                  disabled={locked}
                  onClick={() => void exportAudio(undefined, `${current.title}.wav`)}
                >
                  <Download size={14} /> 导出 WAV
                </button>
              </div>
            )}
            <nav className="meeting-tabs" aria-label="会议内容">
              {(
                [
                  ["transcript", "转录", AudioLines],
                  ["minutes", "会议纪要", FileText],
                  ["actions", "行动项", ListChecks],
                  ["map", "会议脑图", GitBranch],
                ] as const
              ).map(([key, label, Icon]) => (
                <button
                  key={key}
                  aria-current={tab === key ? "page" : undefined}
                  onClick={() => setTab(key)}
                >
                  <Icon size={16} />
                  {label}
                  {key === "transcript" && (
                    <span>{transcriptSegments.length}</span>
                  )}
                  {key === "actions" && <span>{pendingActions}</span>}
                </button>
              ))}
            </nav>
            <div className="meeting-content">
              {tab !== "transcript" && (
                <div className="meeting-analysis-bar">
                  <label>
                    纪要模型
                    <GlassSelect
                      aria-label="纪要模型"
                      options={chats.map((m) => ({ value: m.id, label: m.name }))}
                      value={selectedChat}
                      onValueChange={setChatId}
                      disabled={locked}
                      placeholder={preferredChat ? "模型不可用，请重选" : "选择文本模型"}
                    />
                  </label>
                  <label>
                    整理方式
                    <GlassSelect
                      aria-label="纪要整理方式"
                      value={context.summaryStyle}
                      disabled={locked}
                      options={[
                        { value: "brief", label: "简明" },
                        { value: "standard", label: "标准" },
                        { value: "detailed", label: "详细" },
                      ]}
                      onValueChange={(value) =>
                        editContext({
                          ...context,
                          summaryStyle: value as MeetingContext["summaryStyle"],
                        })
                      }
                    />
                  </label>
                  <button
                    disabled={
                      locked || !selectedChat || !current.segments.length
                    }
                    onClick={() =>
                      run("正在生成会议纪要与脑图…", async () => {
                        let target = current;
                        if (dirty) {
                          const speakerNames = { ...current.speakerNames };
                          for (const [id, name] of Object.entries(speakerNames)) {
                            if (name === savedNames?.[id]) continue;
                            if (name.trim()) speakerNames[id] = name.trim();
                            else delete speakerNames[id];
                          }
                          target = await api.meetingSave(workspaceId, { ...current, speakerNames });
                          accept(target);
                          setEditingSpeaker(undefined);
                          setDirty(false);
                        }
                        accept(
                          await api.meetingGenerate(
                            workspaceId,
                            target.id,
                            selectedChat,
                            target.revision,
                          ),
                        );
                        setTab("minutes");
                      })
                    }
                  >
                    <WandSparkles size={15} />
                    生成纪要与脑图
                  </button>
                  <button
                    disabled={locked}
                    onClick={() =>
                      download(
                        meetingMarkdown(current),
                        "text/markdown;charset=utf-8",
                        `${current.title}.md`,
                      )
                    }
                  >
                    <Download size={15} />
                    导出纪要
                  </button>
                </div>
              )}
              {tab !== "transcript" && current.analysis?.stale && (
                <p className="meeting-notice feedback-warning" role="status">
                  会议资料、转录或录音已更新，请重新生成。当前显示与导出的是旧版本内容。
                </p>
              )}
              {tab === "transcript" ? (
                <>
                  {transcriptSegments.length > 0 && (
                      <section className="meeting-roster" aria-label="本场说话人">
                        <strong>说话人 {speakerRows.length} 人</strong>
                        {speakerRows.map(([key, ids], index) => {
                          const id = ids[0];
                          const name = current.speakerNames[id] ?? previewSpeakerNames[id] ?? "";
                          const fallback = id.startsWith("local-speaker:") ? speakerLabel(id, transcriptSegments) : `发言人 ${index + 1}`;
                          return (
                            <label className="meeting-roster-person" key={key} title={name || fallback}>
                              <Pencil size={12} aria-hidden="true" />
                              <input aria-label={`第 ${index + 1} 位说话人姓名`} value={name} placeholder={fallback}
                                style={{ width: `${Math.min(16, Math.max(4, Array.from(name || fallback).length + 1))}em` }}
                                disabled={locked || !!activeMode || !!diarizing || !!pendingSegments.length}
                                maxLength={100}
                                onFocus={e => { setEditingSpeaker(new Set(ids)); e.currentTarget.select(); }}
                                onBlur={() => setEditingSpeaker(undefined)}
                                onChange={e => {
                                  const speakerNames = { ...current.speakerNames };
                                  for (const member of ids) speakerNames[member] = e.target.value;
                                  edit({ speakerNames });
                                }}
                                onKeyDown={e => {
                                  if (e.key === "Enter" && !e.nativeEvent.isComposing && namesEdited) void save();
                                }} />
                              <small>{speakerCounts.get(key)} 段</small>
                            </label>
                          );
                        })}
                        {speakerCounts.has("candidate") && <button className="feedback-warning" aria-pressed={activeFilter === "candidate"}
                          onClick={() => setSpeakerFilter(activeFilter === "candidate" ? "all" : "candidate")}>待确认 {speakerCounts.get("candidate")} 段</button>}
                        {speakerCounts.has("unmarked") && <span className="meeting-hint">未知说话人 {speakerCounts.get("unmarked")} 段</span>}
                        {namesEdited && <button className="primary" disabled={locked} onMouseDown={e => e.preventDefault()} onClick={() => void save()}>保存全部修改</button>}
                      </section>
                  )}
                  {!activeMode && current.audioChunks > 0 && (
                    <section className="meeting-retranscribe-bar" aria-label="会后转录">
                      <button disabled={locked || dirty || !!diarizing} onClick={() => setLocalReplay(current.id)}>
                        <AudioLines size={15} />本机重新转写
                      </button>
                      {current.segments.length > 0 && (localDiarization || diarizing === current.id || speakerModelReady) && (
                        <>
                          {canSyncNames && (
                            <button disabled={locked || !!diarizing} onClick={() => setPendingNameSync(current.id)}>同步本场姓名</button>
                          )}
                          {(localDiarization || speakerModelReady) && <button disabled={locked || dirty || !speakerModelReady || !!diarizing || current.segments.every((s) => !!s.speaker)} onClick={() => void recognizeSpeakers()}>
                            <AudioLines size={15} />识别说话人
                          </button>}
                          <span className={diarizing ? "meeting-hint feedback-progress" : "meeting-hint"} role="status">
                            {diarizing && <Clock3 size={15} aria-hidden="true" />}
                            {diarizing === current.id
                              ? `正在后台识别说话人，已用 ${diarizeSeconds} 秒，可继续浏览和校对。`
                              : diarizing ? "另一场会议正在识别说话人。"
                              : current.segments.every((s) => !!s.speaker) ? "所有转录片段均已标记说话人。"
                              : "只补标已有转录中的说话人，不会补录文字或保存声纹。"}
                          </span>
                        </>
                      )}
                      {speechModel && (
                        <>
                          <button
                            disabled={locked || dirty}
                            onClick={() =>
                              current.segments.length
                                ? setRetranscribing(true)
                                : void retranscribe()
                            }
                          >
                            <AudioLines size={15} />
                            {speechModel.speechMode === "diarization"
                              ? "重新转录并识别人声"
                              : "重新转录"}
                          </button>
                          {current.segments.length > 0 && (
                            <span className="meeting-hint feedback-warning">将替换校对文本并重置说话人姓名。</span>
                          )}
                        </>
                      )}
                    </section>
                  )}
                  {!!current.markers?.length && (
                    <section className="meeting-markers" aria-label="会议重点">
                      <h3>
                        重点记录 <span>{current.markers.length}</span>
                      </h3>
                      <ul>
                        {[...current.markers]
                          .sort((a, b) => b.atMs - a.atMs)
                          .map((marker) => (
                            <li key={marker.id}>
                              <button
                                className="meeting-segment-play"
                                disabled={locked || !current.audioChunks}
                                aria-label={`回听重点 ${meetingTime(marker.atMs)}：${marker.text}`}
                                onClick={() => void playSegment(marker.atMs)}
                              >
                                <Play size={12} />
                                <time>{meetingTime(marker.atMs)}</time>
                              </button>
                              <span>{marker.text}</span>
                            </li>
                          ))}
                      </ul>
                    </section>
                  )}
                  {transcriptSegments.length > 0 && (
                    <>
                      {speakerWarning?.target.meetingId === current.id && (
                        <p className="meeting-notice feedback-warning" role="status">
                          {speakerWarning.message} 本次未新增说话人档案。
                          {speakerModelReady && speakerSegment(current, speakerWarning.target) && (
                            <button type="button" disabled={!canMarkSpeaker}
                              onClick={() => setSpeakerDialog({ workspaceId, target: speakerWarning.target })}>
                              重新选段登记
                            </button>
                          )}
                        </p>
                      )}
                      <div className="meeting-transcript-tools">
                        <label className="meeting-search">
                          <Search size={14} />
                          <input
                            aria-label="搜索本场转录"
                            placeholder="搜索本场转录"
                            value={transcriptSearch}
                            onChange={(event) =>
                              setTranscriptSearch(event.target.value)
                            }
                          />
                        </label>
                        <GlassSelect
                          aria-label="筛选说话人"
                          value={activeFilter}
                          onValueChange={setSpeakerFilter}
                          options={[
                            {
                              value: "all",
                              label: `全部说话人 · ${transcriptSegments.length} 段`,
                            },
                            ...[...speakerCounts].map(([value, count]) => ({
                              value,
                              label: `${segmentSpeakerLabel(value)} · ${count} 段`,
                            })),
                          ]}
                        />
                        <span className="meeting-hint">
                          {newestSegments.length} / {transcriptSegments.length} 段
                        </span>
                      </div>
                      {activeMode !== "realtime" && (
                        <p className="meeting-hint">
                          点击时间可回听并下载本段录音。修改转录文本后请保存。
                        </p>
                      )}
                      {!activeMode && pendingSegments.length > 0 && (
                        <p className="meeting-notice feedback-warning" role="status">
                          {pendingSegments.length} 段转录尚未确认保存，可选中文字复制留存。
                        </p>
                      )}
                      {!newestSegments.length && (
                        <p className="meeting-empty-small">
                          没有符合条件的转录。请调整搜索或说话人筛选。
                        </p>
                      )}
                    </>
                  )}
                  {!transcriptSegments.length && activeMode !== "realtime" && (
                      <div className="meeting-empty">
                        <AudioLines size={30} />
                        <h3>
                          {recording ? "正在录音…" : "转录内容将在这里逐段出现"}
                        </h3>
                        <p>
                          {recording
                            ? mode === "chunks"
                              ? "每约 10 秒显示一段转录。"
                              : mode === "realtime" && localModelId === "sensevoice" ? "SenseVoice 正在按停顿分段转写…" : "正在保存音频。"
                          : current.audioChunks
                            ? speechModel
                              ? "可在上方重新转录已保存的录音。"
                              : "可点击上方「本机重新转写」识别已保存的录音。"
                              : mode === "record"
                                ? "仅录音会保存音频，供后续回听或转录。"
                                : "开始录音后，文字会在这里显示。"}
                        </p>
                      </div>
                    )}
                  {newestSegments.map((s, index) => {
                    const pending = !savedSegmentIds.has(s.id);
                    const preview = pending ? previewBySegment.get(s.id) : undefined;
                    const name = s.speaker && (preview?.speakerNames[s.speaker] ?? current.speakerNames[s.speaker]);
                    const durationMs = s.endMs - s.startMs;
                    const durationLabel = durationMs < 1000 ? "不足 1 秒" : `${Math.round(durationMs / 100) / 10} 秒`;
                    const candidate = !s.speaker && s.speakerCandidate;
                    const suggestion = candidate && (current.speakerNames[candidate] || previewSpeakerNames[candidate] || speakerLabel(candidate, transcriptSegments));
                    const displayName = name || (s.speaker ? speakerLabel(s.speaker, transcriptSegments)
                      : suggestion || "未知说话人");
                    const label = candidate ? `${displayName} · 待确认` : displayName;
                    const markable = native && (!pending || (preview?.hasSegmentIds && preview.sessionId === session.current?.sessionId));
                    const target = {
                      meetingId: current.id, segmentId: s.id, startMs: s.startMs, endMs: s.endMs,
                      initialName: name || "",
                    };
                    const speakerProps = {
                      className: "meeting-segment-speaker",
                      "data-candidate": candidate ? true : undefined,
                      disabled: !canMarkSpeaker,
                      "aria-label": `${name ? "更改" : "标记"}说话人，${meetingTime(s.startMs)}，${label}`,
                      title: `${label}，点击修改`,
                    };
                    const moreOptions = () => setSpeakerDialog({ workspaceId, target });
                    return (
                      <div className="meeting-segment" key={s.id}>
                        <div className="meeting-segment-meta">
                          <button
                            className="meeting-segment-play"
                            aria-label={`从 ${meetingTime(s.startMs)} 回听`}
                            aria-description={durationMs > 0 ? `时长 ${durationLabel}` : undefined}
                            title="播放并下载本段录音"
                            disabled={locked || pending || !current.audioChunks}
                            onClick={() => void playSegment(s.startMs, s.id)}
                          >
                            <Play size={12} />
                            <time>{meetingTime(s.startMs)}</time>
                            {durationMs > 0 && <span className="meeting-segment-duration">· {durationLabel}</span>}
                          </button>
                          {!markable ? (
                            <span className="meeting-segment-speaker-static">
                              <span className="meeting-segment-speaker-name">{displayName}</span>
                              {candidate && <em className="meeting-segment-pending-tag">待确认</em>}
                            </span>
                          ) : context.participants.length ? (
                            <GlassSelect
                              {...speakerProps}
                              key={s.startMs}
                              value={name ? `person:${name}` : ""}
                              placeholder={label}
                              options={participantOptions}
                              onValueChange={value => {
                                if (value === "more") return moreOptions();
                                const token = epoch.current;
                                setQuickMarking(true);
                                void markSpeaker(target, { name: value.slice("person:".length), remember: false })
                                  .catch(error => { if (epoch.current === token) fail(error); })
                                  .finally(() => { if (epoch.current === token) setQuickMarking(false); });
                              }}
                            />
                          ) : (
                            <button {...speakerProps} type="button" onClick={moreOptions}>
                              <Pencil size={12} aria-hidden="true" />
                              <span className="meeting-segment-speaker-name">{displayName}</span>
                              {candidate && <em className="meeting-segment-pending-tag">待确认</em>}
                            </button>
                          )}
                          {candidate && !pending && (
                            <button className="meeting-confirm-speaker" disabled={locked || dirty || !!diarizing}
                              aria-label={`确认 ${meetingTime(s.startMs)} 的说话人为${suggestion}`}
                              onClick={() => void run("正在确认说话人…", async () => {
                                const segments = current.segments.map(segment => {
                                  if (segment.id !== s.id) return segment;
                                  const confirmed = { ...segment, speaker: candidate };
                                  delete confirmed.speakerCandidate;
                                  return confirmed;
                                });
                                accept(await api.meetingSave(workspaceId, { ...current, segments }));
                                notify(`已确认本段说话人为${suggestion}`);
                              })}>确认本段</button>
                          )}
                        </div>
                        {pending &&
                        s.id === latestPendingId &&
                        activeMode === "realtime" ? (
                          <LiveTranscriptText
                            text={s.text}
                            active={recording}
                          />
                        ) : (
                          <TranscriptInput
                            aria-label={`第 ${index + 1} 段转录`}
                            rows={1}
                            readOnly={pending}
                            disabled={locked && !pending}
                            value={s.text}
                            onChange={pending ? undefined : (e) =>
                              edit({
                                segments: current.segments.map((x) =>
                                  x.id === s.id
                                    ? { ...x, text: e.target.value }
                                    : x,
                                ),
                              })
                            }
                          />
                        )}
                        {clipId === s.id && audioUrl && (
                          <section className="meeting-audio meeting-clip">
                            <audio controls ref={audioElement} src={audioUrl}
                              onLoadedMetadata={seekAudio} aria-label="片段录音播放器" />
                            <button
                              type="button"
                              disabled={locked}
                              onClick={() => void exportAudio(s.id, `${current.title}-${s.startMs}-${s.endMs}.wav`)}
                            >
                              <Download size={14} /> 导出本段 WAV
                            </button>
                            <button type="button" className="icon-button"
                              title="关闭片段播放器" aria-label="关闭片段播放器"
                              onClick={clearAudio}>
                              <X size={16} aria-hidden="true" />
                            </button>
                          </section>
                        )}
                      </div>
                    );
                  })}
                </>
              ) : tab === "minutes" ? (
                current.analysis ? (
                  <article className="meeting-minutes">
                    {(current.analysis.background || context.background) && (
                      <>
                        <h3>会议背景</h3>
                        <p>
                          {current.analysis.background || context.background}
                        </p>
                      </>
                    )}
                    {(current.analysis.participants?.length ||
                      context.participants.length) > 0 && (
                      <>
                        <h3>参会人员</h3>
                        <p>
                          {(current.analysis.participants?.length
                            ? current.analysis.participants
                            : context.participants
                          ).join("、")}
                        </p>
                      </>
                    )}
                    <h2>会议摘要</h2>
                    <p>{current.analysis.summary}</p>
                    <h3>会议结论</h3>
                    {current.analysis.decisions.length ? (
                      <ul>
                        {current.analysis.decisions.map((x, i) => (
                          <li key={i}>{x}</li>
                        ))}
                      </ul>
                    ) : (
                      <p className="meeting-hint">会议中未提取到明确结论。</p>
                    )}
                    <h3>行动项</h3>
                    {current.analysis.actionItems.length ? (
                      <ul>
                        {current.analysis.actionItems.map((x, i) => (
                          <li key={i}>
                            <strong>{x.task}</strong>
                            <span>
                              {[
                                x.owner && `负责人：${x.owner}`,
                                x.deadline && `期限：${x.deadline}`,
                              ]
                                .filter(Boolean)
                                .join(" · ") || "负责人和期限待确认"}
                            </span>
                          </li>
                        ))}
                      </ul>
                    ) : (
                      <p className="meeting-hint">会议中未提取到明确行动项。</p>
                    )}
                    {current.analysis.actionItems.length > 0 && (
                      <button
                        className="meeting-actions-link"
                        onClick={() => setTab("actions")}
                      >
                        <ListChecks size={15} />
                        管理行动项
                      </button>
                    )}
                    <footer>
                      AI 生成于{" "}
                      {new Date(current.analysis.generatedAt).toLocaleString(
                        "zh-CN",
                      )}
                      ，请结合转录核对。
                    </footer>
                  </article>
                ) : (
                  <div className="meeting-empty">
                    <FileText size={30} />
                    <h3>把讨论整理成下一步</h3>
                    <p>转录完成后，点击「生成纪要与脑图」。</p>
                  </div>
                )
              ) : tab === "actions" ? (
                <MeetingActions
                  meeting={current}
                  tasks={data.tasks}
                  disabled={locked || dirty}
                  canOpenTask={!!onOpenTask}
                  onComplete={(action, completed) =>
                    void changeAction(action, completed)
                  }
                  onCreateTask={(action) => void changeAction(action)}
                  onOpenTask={(id) => onOpenTask?.(id)}
                />
              ) : current.analysis ? (
                <>
                  <div className="meeting-map-tools">
                    <span>在图中滚动或按住拖动查看</span>
                    {(["svg", "png"] as const).map(format => (
                      <button
                        key={format}
                        disabled={format === "png" && exportingPng}
                        onClick={async () => {
                          const analysis = current.analysis!;
                          if (analysis.stale) notify("正在导出旧版本脑图，转录或录音已更新，请重新生成。");
                          const name = `${current.title}-脑图${analysis.stale ? "-旧版本" : ""}.${format}`;
                          const svg = mindMapSvg(analysis.mindMap);
                          if (format === "svg") return download(svg, "image/svg+xml", name);
                          setExportingPng(true);
                          try {
                            download(await mindMapPng(svg), "image/png", name);
                          } catch {
                            notify("脑图 PNG 导出失败，请重试或导出 SVG。");
                          } finally {
                            setExportingPng(false);
                          }
                        }}
                      >
                        <Download size={15} />
                        {format === "png" && exportingPng ? "正在导出…" : `导出 ${format.toUpperCase()}`}
                      </button>
                    ))}
                  </div>
                  <MindMap key={current.id} root={current.analysis.mindMap} />
                </>
              ) : (
                <div className="meeting-empty">
                  <GitBranch size={30} />
                  <h3>会议脑图尚未生成</h3>
                  <p>生成纪要时会同时整理主题关系。</p>
                </div>
              )}
            </div>
          </>
        )}
        {speakerDialogVisible && (speakerTarget ? (
          current?.id === speakerTarget.meetingId && (
            <MeetingSpeakerMarkDialog
              key={`${workspaceId}:${speakerTarget.meetingId}:${speakerTarget.segmentId}`}
              workspaceId={workspaceId}
              meetingId={speakerTarget.meetingId}
              retry={!!speakerTarget.retry}
              initialName={speakerTarget.initialName}
              startMs={speakerTarget.startMs}
              endMs={speakerTarget.endMs}
              canRemember={speakerModelReady}
              available={!!speakerSegment(current, speakerTarget)}
              onClose={() => setSpeakerDialog(undefined)}
              onMark={(choice) => markSpeaker(speakerTarget, choice)}
            />
          )
        ) : (
          <MeetingSpeakerProfilesDialog key={workspaceId} workspaceId={workspaceId} onClose={() => setSpeakerDialog(undefined)} />
        ))}
        {current && localReplay === current.id && (
          <MeetingRetranscribe
            key={workspaceId + current.id}
            workspaceId={workspaceId}
            meeting={current}
            preferred={localModelId}
            diarize={localDiarization}
            visible={pathname === "/meetings"}
            onClose={() => setLocalReplay(undefined)}
            onApplied={(saved) => {
              clearAudio();
              accept(saved);
              setSpeakerFilter("all");
              setTranscriptSearch("");
              setLocalReplay(undefined);
              notify("已替换转写，原录音已保留");
            }}
          />
        )}
        {retranscribing && current && (
          <Modal
            title="重新转录会议"
            busy={!!busy}
            onClose={() => setRetranscribing(false)}
          >
            <p>
              重新转录将替换现有转录内容，包括手工校对文本，并重置说话人姓名。录音保持保存，现有纪要会标记为旧版本。
            </p>
            <div className="meeting-dialog-actions">
              <button
                disabled={!!busy}
                onClick={() => setRetranscribing(false)}
              >
                取消
              </button>
              <button
                className="primary"
                disabled={!!busy || !selectedSpeech}
                onClick={() => void retranscribe()}
              >
                继续重新转录
              </button>
            </div>
          </Modal>
        )}
        {deleting && current && (
          <Modal
            title="删除会议"
            onClose={() => setDeleting(false)}
            busy={!!busy}
          >
            <p>
              确认删除「{current.title}」及其录音、转录与纪要？此操作无法撤销。
            </p>
            {current.mobileUpload?.finished === false && (
              <label>
                <input type="checkbox" checked={discardUpload} disabled={!!busy}
                  onChange={event => setDiscardUpload(event.target.checked)} />
                手机录音尚未同步完成。删除会中断补传，我确认已放弃这场录音。
              </label>
            )}
            <div className="meeting-dialog-actions">
              <button disabled={!!busy} onClick={() => setDeleting(false)}>
                取消
              </button>
              <button
                className="danger"
                disabled={!!busy || (current.mobileUpload?.finished === false && !discardUpload)}
                onClick={() =>
                  run("正在删除…", async () => {
                    await api.meetingDelete(
                      workspaceId,
                      current.id,
                      current.revision,
                      discardUpload || undefined,
                    );
                    clearAudio();
                    setMeetings((all) =>
                      all.filter((m) => m.id !== current.id),
                    );
                    updatePendingTranscripts((all) => all.filter((transcript) => transcript.meetingId !== current.id));
                    setCurrent(undefined);
                    setDeleting(false);
                  })
                }
              >
                确认删除
              </button>
            </div>
          </Modal>
        )}
      </div>
    </section>
  );
}
