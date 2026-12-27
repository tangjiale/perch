export type EntityKind =
  | "task"
  | "project"
  | "app"
  | "category"
  | "provider"
  | "model"
  | "agent"
  | "skill"
  | "knowledge"
  | "document"
  | "conversation"
  | "message"
  | "connection";
export interface Base {
  id: string;
  revision?: number;
  createdAt?: number;
  updatedAt?: number;
}
export type Status = "todo" | "doing" | "done" | "closed";
export type TaskStatus = "todo" | "doing" | "suspended" | "done";
export interface Schedule {
  kind: "timed" | "all_day";
  timezone: string;
  start: string;
  end?: string;
}
export interface Task extends Base {
  attachments?: TaskAttachment[];
  title: string;
  notes: string;
  source: "local" | "zentao";
  status: TaskStatus;
  priority: "low" | "normal" | "high";
  projectId?: string;
  schedule?: Schedule;
  reminder?: { enabled: boolean; advanceMinutes: number };
  sortOrder: number;
  remoteType?: string;
  remoteId?: string;
  remoteStatus?: string;
  remoteBegin?: string;
  remoteEnd?: string;
  remoteDescription?: string;
  remoteScheduleManaged?: boolean;
  remoteExecutionOwner?: string;
  remoteExecutionOwnerAccount?: string;
  connectionId?: string;
  completedAt?: number | null;
  completedAtSource?: "local" | "remote";
  closedWithoutCompletion?: boolean;
}
export interface RequirementAttachment {
  name: string;
  dataUrl: string;
}

export type TaskAttachment = RequirementAttachment | { name: string; fileId: string; size: number };

export interface RequirementDraft {
  attachments?: RequirementAttachment[];
  id: string;
  revision: number;
  title: string;
  description: string;
  priority: Task["priority"];
  projectId?: string | null;
  estimatedStart?: string | null;
}

export interface Requirement extends RequirementDraft {
  createdAt: number;
  updatedAt: number;
  taskId?: string | null;
  convertedAt?: number | null;
}

export type RequirementSummary = Omit<Requirement, "description" | "attachments"> & {
  summary: string;
  attachmentCount: number;
};

export interface ZentaoTaskAssignment {
  assignedBy: string | null;
  assignedAt: string | null;
  createdBy: string | null;
}
export interface ZentaoBugHistoryEntry {
  id: string;
  actor: string;
  action: string;
  date: string | null;
  extra: string;
  comment: string;
  changes: { field: string; old: string; new: string }[];
}
export interface ZentaoBugHistory {
  assignedBy: string | null;
  assignedByAccount?: string | null;
  assignedAt: string | null;
  createdBy: string | null;
  createdByAccount?: string | null;
  entries: ZentaoBugHistoryEntry[];
}
export interface Project extends Base {
  name: string;
  description: string;
  source: "local" | "zentao";
  status: Status;
  owner: string;
  dueDate?: string;
  plannedStartDate?: string;
  plannedEndDate?: string;
  remoteId?: string;
  connectionId?: string;
}
export interface Application extends Base {
  name: string;
  url: string;
  description: string;
  categoryId?: string;
  logo?: string;
  favorite: boolean;
  sortOrder: number;
}
export interface SharedTable {
  id: string;
  name: string;
  creator: string;
  groupId: string | null;
  url: string;
  createdAt: string;
  updatedAt: string;
  revision: number;
}
type SharedTableWriteVersion =
  | { id?: never; revision?: never }
  | { id: string; revision: number };
export type SharedTableInput = Pick<SharedTable, "name" | "creator" | "groupId" | "url"> &
  SharedTableWriteVersion;
export interface SharedTableGroup {
  id: string;
  name: string;
  revision: number;
}
export type SharedTableGroupInput = Pick<SharedTableGroup, "name"> & SharedTableWriteVersion;
export type OpenSourceToolKind = "opensource" | "plugin" | "software" | "tool" | "mcp" | "skill";
export interface OpenSourceTool {
  id: string;
  name: string;
  kind: OpenSourceToolKind;
  categoryId: string | null;
  url: string;
  description: string;
  tags: string[];
  logo: string;
  favorite: boolean;
  createdAt: string;
  updatedAt: string;
  revision: number;
}
export type OpenSourceToolInput = Pick<
  OpenSourceTool,
  "name" | "kind" | "categoryId" | "url" | "description" | "tags" | "logo" | "favorite"
> &
  SharedTableWriteVersion;
export interface OpenSourceToolCategory {
  id: string;
  name: string;
  createdAt: string;
  updatedAt: string;
  revision: number;
}
export type OpenSourceToolCategoryInput = Pick<OpenSourceToolCategory, "name"> &
  SharedTableWriteVersion;
export interface Category extends Base {
  name: string;
}
export type BookmarkNode = { id: string; name: string } & (
  | { kind: "folder"; children: BookmarkNode[] }
  | { kind: "bookmark"; url: string; group: string | null }
);
export interface BrowserBookmarks {
  id: string;
  name: string;
  status: "ready" | "unavailable" | "error";
  message?: string;
  profiles: { id: string; name: string; nodes: BookmarkNode[] }[];
}
export interface BrowserBookmarkAppInput {
  name: string;
  url: string;
  category: { kind: "existing"; id: string } | { kind: "name"; name: string } | null;
}
export interface BrowserBookmarkImportResult {
  created: number;
  skipped: number;
  categoriesCreated: number;
}
export interface AppExcelRow {
  row: number;
  name: string;
  url: string;
  category: string;
  description: string;
}
export interface AppExcelPreview {
  rows: AppExcelRow[];
  errors: { row: number; message: string }[];
}
export interface AppExcelSource {
  fileName: string;
  contents: string;
}
export interface AppCredentials {
  account: string;
  password: string;
}
export type PasswordVaultAppType = "WEB" | "APP" | "PC";
export type PasswordVaultFields =
  | {
    kind: "application";
    appName: string;
    appCode: string;
    address: string;
    account1: string;
    account2: string;
    appTypes: PasswordVaultAppType[];
    notes: string;
  }
  | { kind: "server"; ip: string; account: string; environment: "dev" | "test" | "prod"; notes: string };
export type PasswordVaultKind = PasswordVaultFields["kind"];
export type PasswordVaultCopyField = "account" | "account1" | "account2" | "address" | "password" | "summary";
export type PasswordVaultDraft = PasswordVaultFields & { password: string; id?: string; revision?: number };
export interface PasswordVaultVersion {
  id: string;
  revision: number;
}
export type PasswordVaultEntry = PasswordVaultFields & PasswordVaultVersion & { hasPassword: boolean };
export interface PasswordVaultPreview {
  rows: (PasswordVaultFields & { row: number; hasPassword: boolean })[];
  errors: AppExcelPreview["errors"];
}
export interface PasswordVaultImportResult {
  created: number;
  skipped: number;
}
export interface Provider extends Base {
  name: string;
  baseUrl: string;
  protocol: "openai-completions" | "openai-responses" | "anthropic-messages";
  enabled: boolean;
  hasCredential?: boolean;
}
export interface Model extends Base {
  providerId: string;
  name: string;
  remoteModelId: string;
  capability: "chat" | "vision" | "embedding" | "speech";
  speechMode?: "transcription" | "diarization";
  enabled: boolean;
  dimensions?: number;
}
export interface Agent extends Base {
  name: string;
  description: string;
  systemPrompt: string;
  modelId: string;
  temperature: number;
  maxTokens: number;
  enabled: boolean;
  skillIds: string[];
}
export interface Skill extends Base {
  source?: string;
  sourceGroup?: string;
  sourcePath?: string;
  name: string;
  description: string;
  content: string;
  enabled: boolean;
}
export interface Knowledge extends Base {
  name: string;
  description: string;
  modelId: string;
  activeGenerationId?: string;
  status?: string;
}
export interface Document extends Base {
  knowledgeId: string;
  name: string;
  size: number;
  assetPath?: string;
  sha256?: string;
  text?: string;
  status: string;
  error?: string;
  chunks?: number;
}
export interface Conversation extends Base {
  title: string;
  agentId: string;
  groupId?: string;
  groupName?: string;
  agentSnapshot?: Agent & {
    model?: Model;
    provider?: Provider;
    skills?: Skill[];
  };
  knowledgeId?: string;
}
export interface Citation {
  documentId: string;
  name: string;
  excerpt: string;
  locator?: string;
}
export interface ChatImage {
  name: string;
  dataUrl: string;
}
export interface Message extends Base {
  usage?: { inputTokens?: number; outputTokens?: number; totalTokens?: number };
  durationMs?: number;
  finishedAt?: number;
  conversationId: string;
  role: "user" | "assistant";
  content: string;
  status: string;
  generationId?: string;
  citations?: Citation[];
  images?: ChatImage[];
}
export interface Connection extends Base {
  name: string;
  baseUrl: string;
  apiVersion: "v1" | "v2";
  enabled: boolean;
  managementEnabled: boolean;
  hasCredential?: boolean;
  rememberCredentials?: boolean;
  loginAccount?: string;
  authMode?: "account" | "token";
  syncAccount?: string;
  lastSync?: number;
  lastBugSync?: number;
  syncIntervalMinutes?: number;
  error?: string;
}
export interface Snapshot {
  bugs?: ZentaoBug[];
  tasks: Task[];
  projects: Project[];
  apps: Application[];
  categories: Category[];
  providers: Provider[];
  models: Model[];
  agents: Agent[];
  skills: Skill[];
  knowledge: Knowledge[];
  documents: Document[];
  conversations: Conversation[];
  messages: Message[];
  connections: Connection[];
}

export interface ZentaoAssignee {
  account: string;
  realname: string;
}

export interface ZentaoBug extends Base {
  source?: "local";
  bugType?: string;
  resolvedByMe?: boolean;
  readOnly?: boolean;
  connectionId: string;
  remoteId: string;
  title: string;
  steps: string;
  stepsFormat?: "html";
  status: "active" | "resolved" | "closed";
  confirmed?: boolean | null;
  assignedTo: string;
  assignedToName?: string;
  lastAssignedTo?: string;
  openedBy?: string;
  openedByName?: string;
  severity: number;
  priority: number;
  productId?: string;
  productName?: string;
  projectId?: string;
  projectName?: string;
  resolution?: string;
  openedDate?: string;
  resolvedDate?: string;
  deadline?: string;
}

export interface BugDraft {
  id: string;
  title: string;
  steps: string;
  stepsFormat?: "html";
  bugType: string;
  severity: number;
  priority: number;
  deadline?: string;
}

export interface ZentaoBugCreateOptions {
  products: { id: string; name: string }[];
  executions: { id: string; name: string; productIds?: string[] }[];
  assignees: ZentaoAssignee[];
}

export interface ZentaoBugDraft extends BugDraft {
  projectId: string;
  productId: string;
  executionId?: string;
  assignedTo: string;
  openedBuild: string[];
  mailto: string[];
}
export interface NatappTunnel {
  forwardingUrl?: string | null;
  localAddress?: string | null;
  id: string;
  name: string;
  revision: number;
  hasAuthToken: boolean;
  status: "stopped" | "starting" | "running" | "error";
  pid?: number | null;
  lastError?: string | null;
  startedAt?: string | null;
  remoteId?: string | null;
  remoteDetails?: NatappRemoteDetails | null;
  configuredTarget?: NatappTunnelTarget | null;
  inspectionPort?: number | null;
}
export interface NatappRemoteDetails {
  endpoint?: string | null;
  protocol?: string | null;
  plan?: string | null;
  status?: "online" | "offline" | "disabled" | null;
  usedBytes?: number | null;
  limitBytes?: number | null;
  createdAt?: string | null;
  expiresOn?: string | null;
  permanent: boolean;
  trialExpiresAt?: number | null;
  syncedAt: string;
}
export interface NatappState {
  installed: boolean;
  installing: boolean;
  platform: string;
  version: string;
  dataDir: string;
  downloadedBytes: number;
  totalBytes?: number | null;
  tunnels: NatappTunnel[];
}
export interface NatappSaveInput {
  id?: string;
  name: string;
  revision?: number;
  authToken?: string;
}
export interface NatappAccountInput {
  account: string;
  password: string;
}
export interface NatappTunnelTarget {
  localIp: string;
  localPort: number;
  inspection?: { enabled: boolean; port: number } | null;
}
export interface NatappFreeTunnelInput extends NatappTunnelTarget {
  name: string;
  protocol: "http" | "tcp" | "udp";
}
export interface NatappConfigureTargetInput {
  id: string;
  revision: number;
  name: string;
  previous: NatappTunnelTarget;
  target: NatappTunnelTarget;
}
export interface NatappLogs {
  text: string;
  truncated: boolean;
}
export interface StorageInfo {
  generationId?: string;
  dataRoot: string;
  defaultRoot: string;
  workspaceId: string;
  version: string;
}
export interface PageProps {
  data: Snapshot;
  refresh: () => Promise<unknown>;
  notify: (text: string, target?: "statusbar") => void;
}
export const statuses: Record<Status, string> = {
  todo: "待做",
  doing: "正在做",
  done: "已完成",
  closed: "已关闭",
};

export const taskStatuses: Record<TaskStatus, string> = {
  todo: "待做",
  doing: "正在做",
  suspended: "已挂起",
  done: "已完成",
};
