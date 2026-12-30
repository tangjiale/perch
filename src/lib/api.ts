import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import type { Meeting, MeetingSegment } from "./meetings";
import type { LocalMeetingSpeechModelId, MeetingSpeechPreferences, MeetingSpeechRecommendation } from "./meeting-speech";
import type { PromptEntry, PromptProgress, PromptRequest, PromptResult } from "./prompt-optimizer";
import { version } from "../../package.json";
import type { BackupSaveInput, BackupState } from "./backup-types";
import type { ExchangeRateSnapshot } from "./exchange-rates";
import type { AppCredentials, AppExcelPreview, AppExcelSource, Application, BrowserBookmarkAppInput, BrowserBookmarkImportResult, BrowserBookmarks } from "./types";
import type { SharedTable, SharedTableGroup, SharedTableGroupInput, SharedTableInput } from "./types";
import type {
  OpenSourceTool,
  OpenSourceToolCategory,
  OpenSourceToolCategoryInput,
  OpenSourceToolInput,
} from "./types";
import type { NatappAccountInput, NatappConfigureTargetInput, NatappFreeTunnelInput, NatappTunnelTarget } from "./types";
import type { PasswordVaultCopyField, PasswordVaultDraft, PasswordVaultEntry, PasswordVaultImportResult, PasswordVaultKind, PasswordVaultPreview, PasswordVaultVersion } from "./types";
import type { BugDraft, ZentaoBug, ZentaoBugCreateOptions, ZentaoBugDraft } from "./types";
import type { EntityKind, Base, Snapshot, Requirement, TaskAttachment, RequirementDraft, RequirementSummary, StorageInfo, ZentaoTaskAssignment, ZentaoBugHistory, ZentaoAssignee, NatappState, NatappSaveInput, NatappLogs } from "./types";
import type { TaskPageQuery, TaskPageResult } from "./task-page";
import type {
  AgentHubAttachment,
  AgentHubCompactInput,
  AgentHubConnection,
  AgentHubConnectionSaveInput,
  AgentHubConversation,
  AgentHubConversationDetail,
  AgentHubConversationListItem,
  AgentHubConversationTokenStats,
  AgentHubGitFileDiff,
  AgentHubModel,
  AgentHubProbeResult,
  AgentHubProject,
  AgentHubSendInput,
  AgentHubUsagePreferences,
  AgentHubUsageSnapshot,
} from "./agent-hub";
import type {
  VideoDownloadRequest,
  VideoDownloaderEnv,
  VideoParseResult,
  VideoPreviewFrameRequest,
  VideoPreviewFrameResult,
} from "./video-downloader";
import type {
  HttpCollection,
  HttpCollectionInput,
  HttpEnvironment,
  HttpEnvironmentInput,
  HttpImportPayload,
  HttpSavedRequest,
  HttpSavedRequestInput,
  HttpSendInput,
  HttpSendResult,
  HttpWorkspaceState,
} from "./http-client";
export const native = isTauri();
export const appVersion = version;
export const emptySnapshot: Snapshot = {
  bugs: [],
  tasks: [],
  projects: [],
  apps: [],
  categories: [],
  providers: [],
  models: [],
  agents: [],
  skills: [],
  knowledge: [],
  documents: [],
  conversations: [],
  messages: [],
  connections: [],
};
export async function command<T>(
  name: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  if (!native) throw new Error("此功能需要在桌面应用中使用");
  try {
    return await invoke<T>(name, args);
  } catch (error) {
    throw new Error(typeof error === "string" ? error : JSON.stringify(error));
  }
}
export interface MeetingRealtimeEvent {
  sessionId: string; workspaceId: string; meetingId: string;
  type: "delta" | "error" | "speakerError";
  text?: string; message?: string;
  lines?: MeetingSegment[];
  speakerNames?: Record<string, string>;
}
export interface MeetingSpeakerProfile {
  id: string;
  name: string;
  revision: number;
}
export interface MeetingSpeakerMark {
  singleSegment?: boolean;
  sampleRange?: { startMs: number; endMs: number };
  segmentId: string;
  startMs: number;
  endMs: number;
  sessionId?: string;
  revision?: number;
  name?: string;
  profileId?: string;
  remember: boolean;
}
export interface MeetingSpeechStatus {
  state: "missing" | "downloading" | "ready" | "error";
  downloadedBytes: number;
  totalBytes: number;
  error?: string | null;
  runtime?: "cold" | "loading" | "ready" | "error";
  runtimeError?: string | null;
  unsupportedReason?: string | null;
  modelPath: string;
  canUninstall: boolean;
}
export interface EnvironmentSnapshot {
  revision: string;
  entries: { name: string; source: "zshrc" | "process" | "complex" }[];
  writable: boolean;
}

export type MeetingGroup = { id: string; name: string; collapsed: boolean; members: string[] };
export type MeetingGroups = { revision: number; groups: MeetingGroup[] };
export type MeetingGroupChange =
  | { type: "create"; name: string }
  | { type: "rename"; id: string; name: string }
  | { type: "collapse"; id: string; collapsed: boolean }
  | { type: "sort"; id: string; target: string }
  | { type: "move"; meeting: string; group: string | null };

export const api = {
  environmentApply: (revision: string) => command<void>("environment_apply", { revision }),
  environmentList: () => command<EnvironmentSnapshot>("environment_list"),
  environmentReveal: (revision: string, names: string[]) =>
    command<[string, string | null][]>("environment_reveal", { revision, names }),
  environmentChange: (revision: string, name: string, value: string | null) =>
    command<EnvironmentSnapshot>("environment_change", { revision, name, value }),
  listPasswordVault: (workspaceId: string, kind: PasswordVaultKind) =>
    command<PasswordVaultEntry[]>("list_password_vault", { workspaceId, kind }),
  savePasswordVault: (workspaceId: string, input: PasswordVaultDraft) =>
    command<PasswordVaultEntry>("save_password_vault", { workspaceId, input }),
  deletePasswordVault: (workspaceId: string, kind: PasswordVaultKind, id: string, revision: number) =>
    command<void>("delete_password_vault", { workspaceId, kind, id, revision }),
  revealPasswordVault: (workspaceId: string, kind: PasswordVaultKind, records: PasswordVaultVersion[]) =>
    command<{ id: string; password: string }[]>("reveal_password_vault", { workspaceId, kind, records }),
  copyPasswordVault: (workspaceId: string, kind: PasswordVaultKind, record: PasswordVaultVersion, field: PasswordVaultCopyField) =>
    command<void>("copy_password_vault", { workspaceId, kind, record, field }),
  matchPasswordVaultByUrl: (workspaceId: string, url: string) =>
    command<PasswordVaultEntry[]>("match_password_vault_by_url", { workspaceId, url }),
  readPasswordVaultCredentials: (
    workspaceId: string,
    id: string,
    revision: number,
    accountSlot?: "account1" | "account2",
  ) =>
    command<AppCredentials>("read_password_vault_credentials", {
      workspaceId,
      id,
      revision,
      accountSlot,
    }),
  sendSystemNotification: (body: string, title?: string) =>
    command<void>("send_system_notification", { body, title }),
  previewPasswordVaultExcel: (kind: PasswordVaultKind, source: AppExcelSource) =>
    command<PasswordVaultPreview>("preview_password_vault_excel", { kind, ...source }),
  importPasswordVaultExcel: (workspaceId: string, kind: PasswordVaultKind, source: AppExcelSource) =>
    command<PasswordVaultImportResult>("import_password_vault_excel", { workspaceId, kind, ...source }),
  savePasswordVaultTemplate: (kind: PasswordVaultKind, path: string) =>
    command<void>("save_password_vault_template", { kind, path }),
  getAppCredentials: (workspaceId: string, appId: string) =>
    command<AppCredentials>("get_app_credentials", { workspaceId, appId }),
  saveAppDetails: (workspaceId: string, value: Application, credentials: AppCredentials) =>
    command<Application>("save_app_details", { workspaceId, value, credentials }),
  openEmbeddedApp: (workspaceId: string, appId: string) =>
    command<void>("open_embedded_app", { workspaceId, appId }),
  saveAppExcelTemplate: (path: string) => command<void>("save_app_excel_template", { path }),
  pickAppExcel: () => command<AppExcelSource | null>("pick_app_excel"),
  readAppExcelFile: async (file: File): Promise<AppExcelSource> => {
    if (!native) throw new Error("此功能需要在桌面应用中使用");
    if (file.size > 5 * 1024 * 1024) throw new Error("Excel 文件不能超过 5 MB。");
    const contents = await new Promise<string>((resolve, reject) => {
      const reader = new FileReader();
      reader.onerror = () => reject(new Error("无法读取选择的文件。"));
      reader.onload = () => {
        const data = reader.result;
        if (typeof data === "string" && data.includes(",")) {
          resolve(data.slice(data.indexOf(",") + 1));
        } else {
          reject(new Error("无法读取选择的文件。"));
        }
      };
      reader.readAsDataURL(file);
    });
    return { fileName: file.name, contents };
  },
  previewAppExcel: (source: AppExcelSource) =>
    command<AppExcelPreview>("preview_app_excel", { ...source }),
  importAppExcel: (workspaceId: string, source: AppExcelSource) =>
    command<BrowserBookmarkImportResult>("import_app_excel", { workspaceId, ...source }),
  readBrowserBookmarks: () => command<BrowserBookmarks[]>("read_browser_bookmarks"),
  importBrowserBookmarkApps: (workspaceId: string, items: BrowserBookmarkAppInput[]) =>
    command<BrowserBookmarkImportResult>("import_browser_bookmark_apps", { workspaceId, items }),
  listSharedTables: (workspaceId: string): Promise<SharedTable[]> =>
    native ? command<SharedTable[]>("list_shared_tables", { workspaceId }) : Promise.resolve([]),
  saveSharedTable: (workspaceId: string, input: SharedTableInput) =>
    command<SharedTable>("save_shared_table", { workspaceId, input }),
  deleteSharedTable: (workspaceId: string, id: string, revision: number) =>
    command<void>("delete_shared_table", { workspaceId, id, revision }),
  listSharedTableGroups: (workspaceId: string): Promise<SharedTableGroup[]> =>
    native ? command<SharedTableGroup[]>("list_shared_table_groups", { workspaceId }) : Promise.resolve([]),
  saveSharedTableGroup: (workspaceId: string, input: SharedTableGroupInput) =>
    command<SharedTableGroup>("save_shared_table_group", { workspaceId, input }),
  deleteSharedTableGroup: (workspaceId: string, id: string, revision: number) =>
    command<void>("delete_shared_table_group", { workspaceId, id, revision }),
  meetingRealtimeStart: (workspaceId: string, id: string, modelId: string, sessionId: string, onEvent: Channel<MeetingRealtimeEvent>) => command<void>("meeting_realtime_start", {workspaceId, id, modelId, sessionId, onEvent}),
  meetingLocalPreview: (workspaceId: string, id: string, options: { revision: number; requestId: string; model: LocalMeetingSpeechModelId; speakers: boolean }, onProgress: Channel<number>) =>
    command<Pick<Meeting, "segments" | "speakerNames">>("meeting_local_preview", { workspaceId, id, options, onProgress }),
  meetingLocalFinish: (workspaceId: string, id: string, requestId: string, apply: boolean) =>
    command<Meeting | null>("meeting_local_finish", { workspaceId, id, requestId, apply }),
  meetingSpeechStatus: (model?: LocalMeetingSpeechModelId) =>
    command<MeetingSpeechStatus>("meeting_speech_status", model ? { model } : undefined),
  meetingSpeechRecommendation: () =>
    command<MeetingSpeechRecommendation>("meeting_speech_recommendation"),
  meetingSpeechPrepare: (workspaceId: string) =>
    command<void>("prepare_meeting_speech_model", { workspaceId }),
  meetingSpeechInstall: (model?: LocalMeetingSpeechModelId) =>
    command<void>("install_meeting_speech_model", model ? { model } : undefined),
  meetingSpeakerModelStatus: () => command<MeetingSpeechStatus>("meeting_speaker_model_status"),
  meetingSpeakerModelInstall: () => command<void>("install_meeting_speaker_model"),
  meetingSpeechUninstall: (model: LocalMeetingSpeechModelId | "speaker") =>
    command<MeetingSpeechStatus>("uninstall_meeting_speech_model", { model }),
  meetingDiarize: (workspaceId: string, id: string, revision: number, syncNames = false) =>
    command<{ meeting: Meeting; assigned: number; pending?: number }>("meeting_diarize", { workspaceId, id, revision, syncNames }),
  meetingSpeakerProfiles: (workspaceId: string) =>
    command<MeetingSpeakerProfile[]>("meeting_speaker_profiles", { workspaceId }),
  meetingSpeakerProfileRename: (workspaceId: string, profileId: string, revision: number, name: string) =>
    command<MeetingSpeakerProfile>("meeting_speaker_profile_rename", { workspaceId, profileId, revision, name }),
  meetingSpeakerProfileDelete: (workspaceId: string, profileId: string, revision: number) =>
    command<void>("meeting_speaker_profile_delete", { workspaceId, profileId, revision }),
  meetingMarkSpeaker: (workspaceId: string, id: string, request: MeetingSpeakerMark) =>
    command<{ meeting: Meeting; warning?: string; remembered: boolean }>("meeting_mark_speaker", { workspaceId, id, request }),
  meetingSpeechPreferences: (workspaceId: string) =>
    command<MeetingSpeechPreferences>("meeting_speech_preferences", { workspaceId }),
  saveMeetingSpeechPreferences: (workspaceId: string, value: MeetingSpeechPreferences) =>
    command<void>("save_meeting_speech_preferences", { workspaceId, value }),
  meetingRealtimePush: (workspaceId: string, id: string, sessionId: string, chunkId: string) => command<void>("meeting_realtime_push", {workspaceId, id, sessionId, chunkId}),
  meetingRealtimeStop: (workspaceId: string, id: string, sessionId: string) => command<Meeting>("meeting_realtime_stop", {workspaceId, id, sessionId}),
  meetingNotchSync: (state: {
    active: boolean;
    elapsedSec: number;
    level: number;
    markCount: number;
    realtimeMode: boolean;
    title: string;
    subtitle: string;
  }) => command<void>("meeting_notch_sync", { state }),
  meetingGroups: (workspaceId: string, revision?: number, change?: MeetingGroupChange) =>
    command<MeetingGroups>("meeting_groups", { workspaceId, revision, change }),
  meetingList: (workspaceId: string) => command<Meeting[]>("meeting_list", { workspaceId }),
  meetingGet: (workspaceId: string, id: string) => command<Meeting>("meeting_get", { workspaceId, id }),
  meetingSave: (workspaceId: string, value: Meeting) => command<Meeting>("meeting_save", { workspaceId, value }),
  meetingDelete: (workspaceId: string, id: string, revision: number, discardUpload?: boolean) => command<void>("meeting_delete", { workspaceId, id, revision, discardUpload }),
  meetingAppendAudio: (workspaceId: string, id: string, chunkId: string, audioBase64: string) => command<Meeting>("meeting_append_audio", { workspaceId, id, chunkId, audioBase64 }),
  meetingTranscribe: (workspaceId: string, id: string, modelId: string, chunkId?: string) => command<Meeting>("meeting_transcribe", { workspaceId, id, modelId, chunkId }),
  meetingGenerate: (workspaceId: string, id: string, modelId: string, revision: number) => command<Meeting>("meeting_generate", { workspaceId, id, modelId, revision }),
  meetingActionComplete: (workspaceId: string, id: string, actionId: string, completed: boolean, revision: number) => command<Meeting>("meeting_action_complete", { workspaceId, id, actionId, completed, revision }),
  meetingActionTask: (workspaceId: string, id: string, actionId: string, revision: number) => command<{ meeting: Meeting; task: import("./types").Task }>("meeting_action_task", { workspaceId, id, actionId, revision }),
  meetingAddMarker: (workspaceId: string, id: string, markerId: string, atMs: number, text: string) => command<Meeting>("meeting_add_marker", { workspaceId, id, markerId, atMs, text }),
  meetingAudio: (workspaceId: string, id: string, sampleRange?: MeetingSpeakerMark["sampleRange"], playbackSegment?: string, playbackStartMs?: number) => command<{ audioBase64: string; mimeType: "audio/wav" }>("meeting_audio", { workspaceId, id, sampleRange, segmentId: playbackSegment, playbackStartMs }),
  meetingAudioStream: (workspaceId: string, id: string, segmentId?: string) => command<{ url: string; durationMs: number }>("meeting_audio_stream", { workspaceId, id, segmentId }),
  meetingAudioExport: (workspaceId: string, id: string, segmentId?: string, filename?: string) => command<boolean>("meeting_audio_export", { workspaceId, id, segmentId, filename }),
  promptList: () => command<PromptEntry[]>("prompt_list"),
  promptSave: (value: PromptEntry) => command<PromptEntry>("prompt_save", { value }),
  promptDelete: (id: string, revision?: number) => command<void>("prompt_delete", { id, revision }),
  promptGenerate: (request: PromptRequest, onProgress: (progress: PromptProgress) => void) => {
    const channel = new Channel<PromptProgress>();
    channel.onmessage = onProgress;
    return command<PromptResult>("prompt_generate", { request, channel });
  },
  promptCancel: (generationId: string) => command<void>("prompt_cancel", { generationId }),
  exchangeRates: (base: string) => command<ExchangeRateSnapshot>("get_exchange_rates", { base }),
  backupState: () => command<BackupState>("backup_state"),
  backupSave: (value: BackupSaveInput) =>
    command<BackupState>("backup_save", { value }),
  backupTest: (value: BackupSaveInput) =>
    command<void>("backup_test", { value }),
  backupRefresh: () => command<BackupState>("backup_refresh"),
  backupCreate: (id?: string) => command<BackupState>("backup_create", { id }),
  backupVerify: (id: string) => command<BackupState>("backup_verify", { id }),
  backupRetry: (id: string) => command<BackupState>("backup_retry", { id }),
  backupDownload: (id: string, destination: string) => command<void>("backup_download", { id, destination }),
  backupRestore: (id: string) => command<StorageInfo>("backup_restore", { id }),
  natappOpenConsole: (workspaceId: string, purchase = false) =>
    command<void>("natapp_open_console", { workspaceId, purchase }),
  natappAccountConfigured: (workspaceId: string) =>
    command<boolean>("natapp_account_configured", { workspaceId }),
  natappDisconnectAccount: (workspaceId: string) =>
    command<void>("natapp_disconnect_account", { workspaceId }),
  natappSyncTunnels: (workspaceId: string, loginInput?: NatappAccountInput) =>
    command<NatappState>("natapp_sync_tunnels", { workspaceId, loginInput }),
  natappCreateFreeTunnel: (workspaceId: string, value: NatappFreeTunnelInput) =>
    command<NatappState>("natapp_create_free_tunnel", { workspaceId, value }),
  natappReadTarget: (workspaceId: string, id: string, revision: number) =>
    command<NatappTunnelTarget | null>("natapp_read_target", { workspaceId, id, revision }),
  natappConfigureTarget: (workspaceId: string, value: NatappConfigureTargetInput) =>
    command<NatappState>("natapp_configure_target", { workspaceId, value }),
  natappState: () => command<NatappState>("natapp_state"),
  natappClientRelease: () => command<string>("natapp_client_release"),
  natappRevealToken: (workspaceId: string, id: string, revision: number) =>
    command<string>("natapp_reveal_token", { workspaceId, id, revision }),
  natappCopyToken: (workspaceId: string, id: string, revision: number) =>
    command<void>("natapp_copy_token", { workspaceId, id, revision }),
  natappInstall: (packagePath?: string, update?: boolean) =>
    command<NatappState>("natapp_install", { packagePath, update }),
  natappSave: (value: NatappSaveInput) => command<NatappState>("natapp_save", { value }),
  natappDelete: (id: string, revision: number) => command<NatappState>("natapp_delete", { id, revision }),
  natappStart: (id: string) => command<NatappState>("natapp_start", { id }),
  natappStop: (id: string) => command<NatappState>("natapp_stop", { id }),
  natappOpenInspection: (workspaceId: string, id: string) =>
    command<void>("natapp_open_inspection", { workspaceId, id }),
  natappLogs: (id: string) => command<NatappLogs>("natapp_logs", { id }),
  bugAssignees: (bugId: string) => command<ZentaoAssignee[]>("zentao_bug_assignees", { bugId }),
  localBugSave: (workspaceId: string, value: BugDraft & { revision?: number; status?: ZentaoBug["status"] }) =>
    command<ZentaoBug>("local_bug_save", { workspaceId, value }),
  localBugDelete: (workspaceId: string, id: string, revision: number) =>
    command<void>("local_bug_delete", { workspaceId, id, revision }),
  zentaoBugDelete: (id: string, revision: number) =>
    command<void>("zentao_bug_delete", { id, revision }),
  zentaoBugCreateOptions: (workspaceId: string, projectId: string) =>
    command<ZentaoBugCreateOptions>("zentao_bug_create_options", { workspaceId, projectId }),
  zentaoBugCreate: (workspaceId: string, value: ZentaoBugDraft) =>
    command<{ remoteId: string; assignedToSelf: boolean }>("zentao_bug_create", { workspaceId, value }),
  bugHistory: (bugId: string) => command<ZentaoBugHistory>("zentao_bug_history", { bugId }),
  copyImage: (dataUrl: string) => command<void>("image_clipboard_write", { dataUrl }),
  downloadImage: (dataUrl: string) => command<boolean>("image_download", { dataUrl }),
  taskReminderPermission: () => command<boolean>("task_reminder_permission"),
  taskAssignment: (taskId: string) =>
    command<ZentaoTaskAssignment>("zentao_task_assignment", { taskId }),
  snapshot: () =>
    native
      ? command<Snapshot>("workspace_snapshot")
      : Promise.resolve(emptySnapshot),
  downloadRequirementAttachment: (file: TaskAttachment) =>
    command<boolean>("download_requirement_attachment", { file }),
  listRequirements: (workspaceId: string) =>
    command<RequirementSummary[]>("list_requirements", { workspaceId }),
  getRequirement: (workspaceId: string, id: string) =>
    command<Requirement>("get_requirement", { workspaceId, id }),
  saveRequirement: (workspaceId: string, value: RequirementDraft) =>
    command<void>("save_requirement", { workspaceId, value }),
  deleteRequirement: (workspaceId: string, id: string, revision: number) =>
    command<void>("delete_requirement", { workspaceId, id, revision }),
  listOpenSourceTools: (workspaceId: string) =>
    native
      ? command<OpenSourceTool[]>("list_open_source_tools", { workspaceId })
      : Promise.resolve([]),
  saveOpenSourceTool: (workspaceId: string, value: OpenSourceToolInput) =>
    command<OpenSourceTool>("save_open_source_tool", { workspaceId, value }),
  deleteOpenSourceTool: (workspaceId: string, id: string, revision: number) =>
    command<void>("delete_open_source_tool", { workspaceId, id, revision }),
  listOpenSourceToolCategories: (workspaceId: string) =>
    native
      ? command<OpenSourceToolCategory[]>("list_open_source_tool_categories", { workspaceId })
      : Promise.resolve([]),
  saveOpenSourceToolCategory: (workspaceId: string, value: OpenSourceToolCategoryInput) =>
    command<OpenSourceToolCategory>("save_open_source_tool_category", { workspaceId, value }),
  deleteOpenSourceToolCategory: (workspaceId: string, id: string, revision: number) =>
    command<void>("delete_open_source_tool_category", { workspaceId, id, revision }),
  exportOpenSourceTools: (destination: string, content: string) =>
    command<void>("export_open_source_tools", { destination, content }),
  taskPage: (query: TaskPageQuery) =>
    command<TaskPageResult>("task_page", { query }),
  info: () =>
    native
      ? command<StorageInfo>("storage_info")
      : Promise.resolve({
          dataRoot: "~/.perch",
          defaultRoot: "~/.perch",
          workspaceId: "preview",
          version: appVersion,
        }),
  save: <T extends Base>(kind: EntityKind, value: T) =>
    command<T>(`save_${kind}`, { value }),
  remove: (kind: EntityKind, id: string, revision?: number) =>
    command<void>(`delete_${kind}`, { id, revision }),
  agentHubProjectsList: (includeArchived?: boolean) =>
    native
      ? command<AgentHubProject[]>("agent_hub_projects_list", { includeArchived })
      : Promise.resolve([]),
  agentHubProjectUpsert: (input: {
    id?: string;
    name?: string;
    paths: string[];
    linkedProjectId?: string;
  }) =>
    command<AgentHubProject>("agent_hub_project_upsert", {
      id: input.id,
      name: input.name,
      paths: input.paths,
      linkedProjectId: input.linkedProjectId,
    }),
  agentHubProjectPin: (id: string, pinned: boolean) =>
    command<AgentHubProject>("agent_hub_project_pin", { id, pinned }),
  agentHubProjectArchive: (id: string, archived: boolean) =>
    command<void>("agent_hub_project_archive", { id, archived }),
  agentHubProjectDelete: (id: string) =>
    command<void>("agent_hub_project_delete", { id }),
  agentHubConversationsList: (projectId?: string, includeArchived?: boolean, knownSeqs?: Record<string, number>) =>
    native
      ? command<AgentHubConversationListItem[]>("agent_hub_conversations_list", { projectId, includeArchived, knownSeqs })
      : Promise.resolve([]),
  agentHubConversationCreate: (
    projectId: string,
    title: string,
    objective?: string,
    mode?: string,
    connectionId?: string,
    modelId?: string,
    effort?: string,
    fastMode?: boolean,
    execConnectionId?: string,
    execModelId?: string,
    execEffort?: string,
    execFastMode?: boolean,
    autoHandoff?: boolean,
  ) =>
    command<AgentHubConversation>("agent_hub_conversation_create", {
      projectId,
      title,
      objective,
      mode,
      connectionId,
      modelId,
      effort,
      fastMode,
      execConnectionId,
      execModelId,
      execEffort,
      execFastMode,
      autoHandoff,
    }),
  agentHubConversationCollabSave: (input: {
    id: string;
    mode?: string;
    execConnectionId?: string;
    execModelId?: string;
    execEffort?: string;
    execFastMode?: boolean;
    autoHandoff?: boolean;
  }) => command<AgentHubConversation>("agent_hub_conversation_collab_save", input),
  agentHubConversationSelectionSave: (input: {
    id: string;
    connectionId?: string;
    modelId?: string;
    effort?: string;
    fastMode?: boolean;
  }) => command<AgentHubConversation>("agent_hub_conversation_selection_save", input),
  agentHubConversationGet: (id: string) =>
    command<AgentHubConversationDetail>("agent_hub_conversation_get", { id }),
  agentHubGitFileDiff: (conversationId: string, path: string) =>
    command<AgentHubGitFileDiff>("agent_hub_git_file_diff", {
      conversationId,
      path,
    }),
  agentHubConversationTokenStats: (conversationId: string) =>
    command<AgentHubConversationTokenStats>("agent_hub_conversation_token_stats", {
      conversationId,
    }),
  agentHubPinConstraint: (conversationId: string, text: string, sourceMsgId?: string) =>
    command<AgentHubConversation>("agent_hub_conversation_pin_constraint", {
      conversationId,
      text,
      sourceMsgId,
    }),
  agentHubUnpinConstraint: (conversationId: string, constraintId: string) =>
    command<AgentHubConversation>("agent_hub_conversation_unpin_constraint", {
      conversationId,
      constraintId,
    }),
  agentHubArchiveConversation: (id: string, archived: boolean) =>
    command<void>("agent_hub_conversation_archive", { id, archived }),
  agentHubRenameConversation: (id: string, title: string) =>
    command<void>("agent_hub_conversation_rename", { id, title }),
  agentHubConversationPin: (id: string, pinned: boolean) =>
    command<AgentHubConversation>("agent_hub_conversation_pin", { id, pinned }),
  agentHubConversationMove: (id: string, targetProjectId: string) =>
    command<AgentHubConversation>("agent_hub_conversation_move", {
      id,
      targetProjectId,
    }),
  agentHubConversationDelete: (id: string) =>
    command<void>("agent_hub_conversation_delete", { id }),
  agentHubApprovePlan: (conversationId: string, planMd: string) =>
    command<AgentHubConversation>("agent_hub_approve_plan", { conversationId, planMd }),
  agentHubConnectionsList: () =>
    native ? command<AgentHubConnection[]>("agent_hub_connections_list") : Promise.resolve([]),
  agentHubConnectionSave: (input: AgentHubConnectionSaveInput) =>
    command<AgentHubConnection>("agent_hub_connection_save", { input }),
  agentHubProbe: (id: string) =>
    command<AgentHubProbeResult>("agent_hub_probe", { id }),
  agentHubModelsList: (forceRefresh?: boolean) =>
    native
      ? command<AgentHubModel[]>("agent_hub_models_list", { forceRefresh })
      : Promise.resolve([]),
  agentHubUsageList: () =>
    native ? command<AgentHubUsageSnapshot[]>("agent_hub_usage_list") : Promise.resolve([]),
  agentHubUsageRefresh: (connectionId?: string) =>
    command<AgentHubUsageSnapshot[]>("agent_hub_usage_refresh", { connectionId }),
  agentHubUsagePreferences: () =>
    native
      ? command<AgentHubUsagePreferences>("agent_hub_usage_preferences")
      : Promise.resolve<AgentHubUsagePreferences>({
          showInGlobalStatusbar: false,
          autoRefreshMinutes: 15,
          defaultPermissionMode: "default",
        }),
  agentHubUsagePreferencesSave: (prefs: AgentHubUsagePreferences) =>
    command<AgentHubUsagePreferences>("agent_hub_usage_preferences_save", { prefs }),
  agentHubActiveCount: () =>
    native ? command<number>("agent_hub_active_count") : Promise.resolve(0),
  agentHubCancel: (runId: string) =>
    command<boolean>("agent_hub_cancel", { runId }),
  agentHubPermissionRespond: (requestId: string, decision: string) =>
    command<boolean>("agent_hub_permission_respond", { requestId, decision }),
  agentHubSaveAttachment: (input: {
    conversationId: string;
    fileName: string;
    mimeType?: string;
    dataBase64?: string;
    sourcePath?: string;
  }) => command<AgentHubAttachment>("agent_hub_save_attachment", input),
  agentHubOpenAttachment: (conversationId: string, messageId: string, attachmentId: string) =>
    command<boolean>("agent_hub_open_attachment", { conversationId, messageId, attachmentId }),
  agentHubReadLocalImage: (conversationId: string, rawPath: string) =>
    command<string>("agent_hub_read_local_image", { conversationId, rawPath }),
  agentHubCompact: (input: AgentHubCompactInput) =>
    command<string>("agent_hub_compact", { input }),
  agentHubSend: (input: AgentHubSendInput) =>
    command<string>("agent_hub_send", { input }),
  agentHubCreateFromWorkItem: (
    projectPath: string,
    title: string,
    contextMd: string,
    projectName?: string,
    linkedProjectId?: string,
  ) =>
    command<AgentHubConversation>("agent_hub_create_from_work_item", {
      projectPath,
      projectName,
      linkedProjectId,
      title,
      contextMd,
    }),
  videoDownloaderEnv: () =>
    command<VideoDownloaderEnv>("video_downloader_env"),
  videoDownloaderInstallEngine: () =>
    command<VideoDownloaderEnv>("video_downloader_install_engine"),
  videoDownloaderParse: (url: string, cookiesBrowser?: string) =>
    command<VideoParseResult>("video_downloader_parse", { url, cookiesBrowser }),
  videoDownloaderStart: (request: VideoDownloadRequest) =>
    command<void>("video_downloader_start", { request }),
  videoDownloaderCancel: (taskId: string) =>
    command<boolean>("video_downloader_cancel", { taskId }),
  videoDownloaderOpenPath: (path: string, reveal: boolean) =>
    command<void>("video_downloader_open_path", { path, reveal }),
  videoDownloaderPreviewFrame: (request: VideoPreviewFrameRequest) =>
    command<VideoPreviewFrameResult>("video_downloader_preview_frame", { request }),
  httpClientLoad: () => command<HttpWorkspaceState>("http_client_load"),
  httpClientSend: (input: HttpSendInput) =>
    command<HttpSendResult>("http_client_send", { input }),
  httpClientCancel: (requestId: string) =>
    command<boolean>("http_client_cancel", { requestId }),
  httpClientSaveCollection: (input: HttpCollectionInput) =>
    command<HttpCollection>("http_client_save_collection", { input }),
  httpClientDeleteCollection: (id: string, revision: number) =>
    command<void>("http_client_delete_collection", { id, revision }),
  httpClientSaveRequest: (input: HttpSavedRequestInput) =>
    command<HttpSavedRequest>("http_client_save_request", { input }),
  httpClientDeleteRequest: (id: string, revision: number) =>
    command<void>("http_client_delete_request", { id, revision }),
  httpClientSaveEnvironment: (input: HttpEnvironmentInput) =>
    command<HttpEnvironment>("http_client_save_environment", { input }),
  httpClientDeleteEnvironment: (id: string, revision: number) =>
    command<void>("http_client_delete_environment", { id, revision }),
  httpClientToggleHistoryStar: (id: string) =>
    command<boolean>("http_client_toggle_history_star", { id }),
  httpClientDeleteHistory: (id: string) =>
    command<void>("http_client_delete_history", { id }),
  httpClientClearHistory: (includeStarred: boolean) =>
    command<void>("http_client_clear_history", { includeStarred }),
  httpClientImportCollections: (payload: HttpImportPayload) =>
    command<HttpWorkspaceState>("http_client_import_collections", { payload }),
  httpClientSaveResponseFile: (path: string, content: string) =>
    command<void>("http_client_save_response_file", { path, content }),
};
