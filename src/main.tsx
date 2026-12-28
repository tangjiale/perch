import React, { useEffect, useRef, useState, lazy, Suspense } from "react";
import AssignmentNotifications from "./components/AssignmentNotifications";
import ErrorBoundary from "./components/ErrorBoundary";
import { assignmentApi, assignmentKey } from "./lib/assignment-notifications";
import TopbarClock from "./components/TopbarClock";
import { createRoot } from "react-dom/client";
import {
  HashRouter,
  Link,
  NavLink,
  Routes,
  Route,
  useLocation,
  Navigate,
  useNavigate,
} from "react-router-dom";
import {
  QueryClient,
  QueryClientProvider,
  useQuery,
} from "@tanstack/react-query";
import {
  House,
  FolderKanban,
  ListTodo,
  SquareCheckBig,
  Bug,
  LayoutGrid,
  Link2,
  Package,
  KeyRound,
  Wrench,
  MessagesSquare,
  Settings2,
  Smartphone,
  Search,
  RefreshCw,
  ChartNoAxesCombined,
  Mail as MailIcon,
  Mic,
  Cpu,
  PanelLeftClose,
  PanelLeftOpen,
} from "lucide-react";
import { api, native, emptySnapshot, appVersion } from "./lib/api";
import {
  getAppearance,
  initializeAppearance,
  type AppearanceMode,
} from "./lib/appearance";
import { getCurrentWindow } from "@tauri-apps/api/window";
import UpdatePopover from "./components/UpdatePopover";
import MobilePairingDialog from "./features/MobilePairingDialog";
import { mobileRefreshKeys, type MobileUpdate } from "./lib/mobile-updates";
import { subscribeNative } from "./lib/native-listener";
import { switchWorkspace, workspaceKey } from "./lib/workspace-switch";
import { mailApi, mailKeys } from "./lib/mail";
import {
  DEFAULT_USAGE_PREFERENCES,
  type AgentHubConnection,
  type AgentHubUsagePreferences,
  type AgentHubUsageSnapshot,
} from "./lib/agent-hub";
import UsageBar from "./features/agent-hub/UsageBar";
import "./features/agent-hub/agent-hub.css";
import "./features/mail.css";
function isModuleLoadFailure(error: unknown) {
  return (
    error instanceof Error &&
    /importing a module script failed|failed to fetch dynamically imported module|loading chunk|outdated optimize dep/i.test(
      error.message,
    )
  );
}

// eslint-disable-next-line @typescript-eslint/no-explicit-any
function lazyRoute<T extends React.ComponentType<any>>(
  loader: () => Promise<{ default: T }>,
) {
  return lazy(async () => {
    try {
      return await loader();
    } catch (error) {
      if (!isModuleLoadFailure(error)) throw error;
      await new Promise((resolve) => window.setTimeout(resolve, 150));
      return await loader();
    }
  });
}

const Mail = lazyRoute(() => import("./features/Mail"));
const Meetings = lazyRoute(() => import("./features/Meetings"));
const RequirementPool = lazyRoute(() => import("./features/RequirementPool"));
const Work = lazyRoute(() => import("./features/Work"));
const Bugs = lazyRoute(() => import("./features/Bugs"));
const Projects = lazyRoute(() =>
  import("./features/Work").then((m) => ({ default: m.Projects })),
);
const Apps = lazyRoute(() =>
  import("./features/Resources").then((m) => ({ default: m.Apps })),
);
const SharedTables = lazyRoute(() => import("./features/SharedTables"));
const OpenSourceTools = lazyRoute(() => import("./features/OpenSourceTools"));
const PasswordVault = lazyRoute(() => import("./features/PasswordVault"));
const Settings = lazyRoute(() => import("./features/Settings"));
const Chat = lazyRoute(() => import("./features/Chat"));
const AgentHub = lazyRoute(() => import("./features/AgentHub"));
const Statistics = lazyRoute(() => import("./features/Statistics"));
const Tools = lazyRoute(() => import("./features/Tools"));
import "./styles.css";
import "./glass.css";
import "./theme.css";
import "./liquid-motion.css";
let nativeAppearance: AppearanceMode | undefined;
const disposeAppearance = initializeAppearance(() => {
  const mode = getAppearance().mode;
  if (native && nativeAppearance !== mode) {
    nativeAppearance = mode;
    // null 交还系统控制，避免将跟随系统固定成当前解析出的颜色。
    void getCurrentWindow()
      .setTheme(mode === "system" ? null : mode)
      .catch(() => {
        nativeAppearance = undefined;
      });
  }
});
if (import.meta.hot) import.meta.hot.dispose(disposeAppearance);
const client = new QueryClient({
  defaultOptions: { queries: { retry: false, refetchOnWindowFocus: true } },
});
function preventFileNavigation(event: React.DragEvent) {
  if (event.dataTransfer.types.includes("Files")) event.preventDefault();
}
const navigation = [
  ["/", "总览", House],
  ["/projects", "项目", FolderKanban],
  ["/requirements", "需求池", ListTodo],
  ["/tasks", "我的任务", SquareCheckBig],
  ["/bugs", "BUG 修复", Bug],
  ["/apps", "应用中心", LayoutGrid],
  ["/shared-tables", "共享链接", Link2],
  ["/open-source-tools", "开源工具", Package],
  ["/password-vault", "密码库", KeyRound],
  ["/tools", "工具箱", Wrench],
  ["/chat", "聊天", MessagesSquare],
  ["/agent-hub", "Agent Hub", Cpu],
  ["/meetings", "会议助手", Mic],
  ["/mail", "邮件", MailIcon],
  ["/statistics", "统计", ChartNoAxesCombined],
] as const;
function App() {
  const {
    data = emptySnapshot,
    error,
    refetch,
  } = useQuery({ queryKey: ["workspace"], queryFn: api.snapshot });
  const {
    data: info = {
      dataRoot: "~/.perch",
      defaultRoot: "~/.perch",
      workspaceId: "",
      version: appVersion,
    },
    refetch: refreshInfo,
  } = useQuery({ queryKey: ["storage"], queryFn: api.info });
  const instanceKey = workspaceKey(info);
  const [search, setSearch] = useState("");
  const [showMobile, setShowMobile] = useState(() => {
    try { return localStorage.getItem("perch:show-mobile") !== "0"; }
    catch { return true; }
  });
  const [sidebarCollapsed, setSidebarCollapsed] = useState(() => {
    try {
      return localStorage.getItem("perch:sidebar-collapsed") === "1";
    } catch {
      return false;
    }
  });
  const toggleSidebar = () => {
    setSidebarCollapsed((previous) => {
      const next = !previous;
      try {
        localStorage.setItem("perch:sidebar-collapsed", next ? "1" : "0");
      } catch {
        // 存储不可用时仍允许当前会话折叠。
      }
      return next;
    });
  };
  const [statusMessage, setStatusMessage] = useState<{
    text: string;
    workspaceId: string;
    dataRoot: string;
  } | null>(null);
  const [usagePrefs, setUsagePrefs] = useState<AgentHubUsagePreferences>(
    DEFAULT_USAGE_PREFERENCES,
  );
  const [agentConnections, setAgentConnections] = useState<AgentHubConnection[]>([]);
  const [agentUsage, setAgentUsage] = useState<AgentHubUsageSnapshot[]>([]);
  const [refreshingAgentUsage, setRefreshingAgentUsage] = useState(false);
  const [refreshingAgentUsageId, setRefreshingAgentUsageId] = useState<string | null>(null);
  useEffect(() => {
    if (!statusMessage) return;
    const timer = window.setTimeout(() => setStatusMessage(null), 6000);
    return () => window.clearTimeout(timer);
  }, [statusMessage]);
  useEffect(() => {
    setStatusMessage(null);
  }, [info.workspaceId, info.dataRoot]);
  const location = useLocation();
  const [mobileMeetingsVersion, setMobileMeetingsVersion] = useState(0);
  const [meetingsVisited, setMeetingsVisited] = useState(location.pathname === "/meetings");
  const [meetingRecording, setMeetingRecording] = useState(false);
  useEffect(() => {
    if (location.pathname === "/meetings") setMeetingsVisited(true);
  }, [location.pathname]);
  useEffect(() => { setMeetingRecording(false); }, [instanceKey]);
  const navigate = useNavigate();
  const { data: mailUnread } = useQuery({
    queryKey: mailKeys.unread,
    queryFn: mailApi.unread,
    refetchInterval: 15000,
  });
  useEffect(() => {
    void client.resetQueries({ queryKey: ["mail"] });
  }, [info.workspaceId, info.dataRoot]);
  useEffect(() => {
    if (!native) return;
    const subscribeUpdate = (event: string, key: string) =>
      subscribeNative<{ workspaceId: string }>(event, ({ payload }) => {
        if (payload.workspaceId === info.workspaceId)
          void client.invalidateQueries({ queryKey: [key] });
      });
    const disposers = [
      subscribeNative<MobileUpdate>("mobile-updated", ({ payload }) => {
        for (const queryKey of mobileRefreshKeys(info, payload)) {
          if (queryKey[0] === "meetings") setMobileMeetingsVersion(v => v + 1);
          else void client.invalidateQueries({ queryKey });
        }
      }),
      subscribeUpdate("mail-updated", "mail"),
      subscribeUpdate("zentao-updated", "workspace"),
      subscribeUpdate("apps-updated", "workspace"),
      subscribeUpdate("password-vault-updated", "password-vault"),
      subscribeNative<AgentHubUsageSnapshot[]>("agent-hub-usage-updated", ({ payload }) => {
        if (Array.isArray(payload)) {
          setAgentUsage(payload);
          void api.agentHubConnectionsList().then(setAgentConnections).catch(() => {});
        }
      }),
      subscribeNative<AgentHubUsagePreferences>("agent-hub-usage-prefs-updated", ({ payload }) => {
        if (payload && typeof payload.showInGlobalStatusbar === "boolean") {
          setUsagePrefs(payload);
        }
      }),
      subscribeNative<AgentHubConnection>("agent-hub-connections-updated", () => {
        void api.agentHubConnectionsList().then(setAgentConnections).catch(() => {});
      }),
      subscribeNative<string>("tray-navigate", ({ payload }) => {
        if (payload === "/tasks") navigate("/tasks");
      }),
    ];
    return () => disposers.forEach(dispose => dispose());
  }, [instanceKey, navigate]);
  useEffect(() => {
    if (!native) return;
    let cancelled = false;
    void Promise.all([
      api.agentHubUsagePreferences(),
      api.agentHubConnectionsList(),
      api.agentHubUsageList(),
    ])
      .then(([prefs, conns, snaps]) => {
        if (cancelled) return;
        setUsagePrefs(prefs);
        setAgentConnections(conns);
        setAgentUsage(snaps);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [instanceKey]);
  const refreshGlobalUsage = async () => {
    if (!native) return;
    setRefreshingAgentUsage(true);
    try {
      const snaps = await api.agentHubUsageRefresh();
      setAgentUsage(snaps);
      const conns = await api.agentHubConnectionsList();
      setAgentConnections(conns);
    } catch (e) {
      notify(String(e));
    } finally {
      setRefreshingAgentUsage(false);
    }
  };
  const refreshGlobalUsageOne = async (connId: string) => {
    if (!native) return;
    setRefreshingAgentUsageId(connId);
    try {
      const snaps = await api.agentHubUsageRefresh(connId);
      setAgentUsage(snaps);
      const conns = await api.agentHubConnectionsList();
      setAgentConnections(conns);
    } catch (e) {
      notify(String(e));
    } finally {
      setRefreshingAgentUsageId(null);
    }
  };
  const toggleGlobalUsageBar = async (next: boolean) => {
    if (!native) return;
    try {
      const saved = await api.agentHubUsagePreferencesSave({
        ...usagePrefs,
        showInGlobalStatusbar: next,
      });
      setUsagePrefs(saved);
      notify(
        next
          ? "已将用量固定到最底部全局状态栏"
          : "已将用量移回 Agent Hub 页面底栏",
        "statusbar",
      );
    } catch (e) {
      notify(String(e));
    }
  };
  const notify = (text: string, target?: "statusbar") => {
    const clean = text.trim();
    if (!clean) return;
    const showStatus = () => {
      setStatusMessage({
        text: clean,
        workspaceId: info.workspaceId,
        dataRoot: info.dataRoot,
      });
    };
    if (target === "statusbar") {
      showStatus();
      return;
    }
    if (native) {
      void api.sendSystemNotification(clean).catch(showStatus);
      return;
    }
    if (typeof Notification !== "undefined" && Notification.permission === "granted") {
      try {
        new Notification("栖点", { body: clean });
        return;
      } catch {
        // 浏览器预览环境回退到状态栏。
      }
    }
    showStatus();
  };
  const inSettings = location.pathname === "/settings";
  const inMobile = showMobile && inSettings && new URLSearchParams(location.search).get("tab") === "mobile";
  const props = { data, refresh: refetch, notify, workspaceId: info.workspaceId };
  const statusText =
    statusMessage?.workspaceId === info.workspaceId &&
    statusMessage.dataRoot === info.dataRoot
      ? statusMessage.text
      : "";
  const { data: assignmentInbox } = useQuery({queryKey: assignmentKey(info.workspaceId), queryFn: () => assignmentApi.list(info.workspaceId), enabled: !!info.workspaceId});
  return (
    <div className="app-shell" onDragOver={preventFileNavigation} onDrop={preventFileNavigation}>
      <MobilePairingDialog key={instanceKey} />
      <aside className={sidebarCollapsed ? "sidebar collapsed" : "sidebar"}>
        <div className="sidebar-header">
          <div className="brand">
            <NavLink to="/" aria-label="栖点首页" title="栖点首页">
              <span className="brandmark">
                <img src="/workbench-logo.svg" alt="" />
              </span>
            </NavLink>
            <div>
              <div className="brand-title">
                <NavLink to="/">栖点</NavLink>{" "}
                <UpdatePopover version={info.version} />
              </div>
              <small>PERCH</small>
            </div>
          </div>
          <button
            type="button"
            className="icon-button sidebar-collapse-btn"
            aria-label={sidebarCollapsed ? "展开侧边栏" : "收起侧边栏"}
            title={sidebarCollapsed ? "展开侧边栏" : "收起侧边栏"}
            aria-expanded={!sidebarCollapsed}
            onClick={toggleSidebar}
          >
            {sidebarCollapsed ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
          </button>
        </div>
        <nav>
          {navigation.map(([path, label, Icon]) => (
            <NavLink
              end={path === "/"}
              to={path}
              key={path}
              aria-label={label}
              title={sidebarCollapsed ? label : undefined}
              data-recording={path === "/meetings" && meetingRecording ? "true" : undefined}
              onClick={() => setSearch("")}
            >
              <Icon size={18} />
              <span>{label}</span>
              {((path === "/tasks" && !!assignmentInbox?.taskCount) || (path === "/bugs" && !!assignmentInbox?.bugCount)) && <i className="assignment-nav-dot" aria-label="有未读指派" title="有未读指派"/>}
              {path === "/bugs" && (
                <small title="待解决 BUG">
                  {
                    (data.bugs || []).filter((bug) => bug.status === "active")
                      .length
                  }
                </small>
              )}
              {path === "/mail" && !!mailUnread?.total && (
                <small
                  className="mail-nav-badge"
                  aria-label={`${mailUnread.total} 封未读邮件`}
                >
                  {mailUnread.total > 99 ? "99+" : mailUnread.total}
                </small>
              )}
              {path === "/tasks" && (
                <small>
                  {
                    data.tasks.filter(
                      (t) => t.status === "todo" || t.status === "doing",
                    ).length
                  }
                </small>
              )}
              {path === "/meetings" && meetingRecording && <small aria-label="会议录音中">录音中</small>}
            </NavLink>
          ))}
        </nav>
        <div className="sidebar-bottom">
          {showMobile && (
            <Link to="/settings?tab=mobile" className={inMobile ? "active" : undefined}
              aria-current={inMobile ? "page" : undefined} aria-label="移动端连接"
              title={sidebarCollapsed ? "移动端连接" : undefined}>
              <Smartphone size={18} />
              <span>移动端连接</span>
            </Link>
          )}
          <Link to="/settings" className={inSettings && !inMobile ? "active" : undefined}
            aria-current={inSettings && !inMobile ? "page" : undefined} aria-label="设置与连接"
            title={sidebarCollapsed ? "设置与连接" : undefined}>
            <Settings2 size={18} />
            <span>设置与连接</span>
          </Link>
          <div className="identity">
            <span>我</span>
            <div>
              我的工作空间<small>本地个人空间</small>
            </div>
          </div>
        </div>
      </aside>
      <div className="workspace">
        <header className="topbar">
          <span>
            我的空间 <span className="muted"> / </span>{" "}
            <b>
              {navigation.find((n) => n[0] === location.pathname || (n[0] !== "/" && location.pathname.startsWith(`${n[0]}/`)))?.[1] ||
                "设置"}
            </b>
          </span>
          <TopbarClock />
          <AssignmentNotifications key={`${info.workspaceId}:${info.dataRoot}`} workspaceId={info.workspaceId} notify={notify} />
          <label className="global-search">
            <Search size={16} />
            <input
              aria-label="全局搜索"
              placeholder={location.pathname === "/requirements" ? "搜索需求" : "搜索任务、BUG、项目或应用"}
              value={search}
              onChange={(e) => setSearch(e.target.value)}
            />
          </label>
          <button
            className="icon-button"
            title="刷新数据"
            onClick={() => {
              void refetch();
              if (location.pathname === "/requirements") {
                void client.invalidateQueries({ queryKey: ["requirements", info.workspaceId] });
              }
              if (location.pathname === "/shared-tables") {
                void client.invalidateQueries({
                  queryKey: ["shared-tables", info.workspaceId, info.dataRoot],
                });
                void client.invalidateQueries({
                  queryKey: ["shared-table-groups", info.workspaceId, info.dataRoot],
                });
              }
              if (location.pathname === "/open-source-tools") {
                void client.invalidateQueries({
                  queryKey: ["open-source-tools", info.workspaceId, info.dataRoot],
                });
                void client.invalidateQueries({
                  queryKey: ["open-source-tool-categories", info.workspaceId, info.dataRoot],
                });
              }
              if (location.pathname === "/password-vault") {
                void client.invalidateQueries({
                  queryKey: ["password-vault", info.workspaceId, info.dataRoot],
                });
              }
            }}
          >
            <RefreshCw size={16} />
          </button>
        </header>
        {!native && (
          <div className="preview-notice">
            浏览器界面预览 · 数据操作请在桌面应用中进行
          </div>
        )}
        {error ? (
          <div className="error-panel" role="alert">
            <h2>无法读取工作空间</h2>
            <p>{error.message}</p>
            <button onClick={() => void refetch()}>重新读取</button>
          </div>
        ) : (
          <main
            className={
              location.pathname === "/chat"
                ? "chat-page"
                : location.pathname === "/agent-hub"
                  ? "agent-hub-page"
                  : location.pathname === "/mail"
                    ? "mail-page"
                    : location.pathname === "/meetings"
                      ? "meetings-route"
                      : ""
            }
          >
            <Suspense
              fallback={
                <div className="empty" role="status">
                  正在加载…
                </div>
              }
            >
              {meetingsVisited && (
                <ErrorBoundary resetKey={info.workspaceId}>
                  <div className="meeting-route-view" hidden={location.pathname !== "/meetings"}>
                    <Meetings
                      key={instanceKey}
                      data={data}
                      workspaceId={info.workspaceId}
                      notify={notify}
                      mobileVersion={mobileMeetingsVersion}
                      onRecordingChange={setMeetingRecording}
                      onTasksChanged={refetch}
                      onOpenTask={(id) => navigate(`/tasks?taskId=${encodeURIComponent(id)}`)}
                    />
                  </div>
                </ErrorBoundary>
              )}
              {location.pathname !== "/meetings" && (
                <ErrorBoundary resetKey={`${info.workspaceId}:${location.pathname}`}>
                  <div className="route-stage" key={location.pathname}>
                    <Routes>
                <Route path="/meetings" element={null} />
                <Route
                  path="/"
                  element={<Work key={`${info.workspaceId}:${info.dataRoot}`} {...props} page="overview" search={search} />}
                />
                <Route
                  path="/requirements"
                  element={<RequirementPool key={`${info.workspaceId}:${info.dataRoot}`} {...props} search={search} />}
                />
                <Route
                  path="/tasks"
                  element={<Work key={`${info.workspaceId}:${info.dataRoot}`} {...props} search={search} />}
                />
                <Route
                  path="/projects"
                  element={<Projects {...props} search={search} />}
                />
                <Route
                  path="/bugs"
                  element={<Bugs key={`${info.workspaceId}:${info.dataRoot}`} {...props} search={search} />}
                />
                <Route
                  path="/agent-hub"
                  element={<AgentHub key={`${info.workspaceId}:${info.dataRoot}`} notify={notify} />}
                />
                <Route
                  path="/calendar"
                  element={<Navigate to="/tasks?view=calendar" replace />}
                />
                <Route
                  path="/apps"
                  element={<Apps key={`${info.workspaceId}:${info.dataRoot}`} {...props} search={search} />}
                />
                <Route
                  path="/shared-tables"
                  element={
                    <SharedTables
                      key={`${info.workspaceId}:${info.dataRoot}`}
                      workspaceId={info.workspaceId}
                      dataRoot={info.dataRoot}
                      notify={notify}
                    />
                  }
                />
                <Route
                  path="/open-source-tools"
                  element={
                    <OpenSourceTools
                      key={`${info.workspaceId}:${info.dataRoot}`}
                      workspaceId={info.workspaceId}
                      dataRoot={info.dataRoot}
                      search={search}
                      notify={notify}
                    />
                  }
                />
                <Route
                  path="/password-vault"
                  element={
                    <PasswordVault
                      key={`${info.workspaceId}:${info.dataRoot}`}
                      workspaceId={info.workspaceId}
                      dataRoot={info.dataRoot}
                      notify={notify}
                    />
                  }
                />
                <Route
                  path="/tools/*"
                  element={<Tools key={`${info.workspaceId}:${info.dataRoot}`} info={info} notify={notify} />}
                />
                <Route
                  path="/agents"
                  element={<Navigate to="/settings?tab=agents" replace />}
                />
                <Route
                  path="/skills"
                  element={<Navigate to="/settings?tab=skills" replace />}
                />
                <Route
                  path="/knowledge"
                  element={<Navigate to="/settings?tab=knowledge" replace />}
                />
                <Route path="/chat" element={<Chat {...props} />} />
                <Route
                  path="/mail"
                  element={<Mail key={instanceKey} notify={notify} />}
                />
                <Route
                  path="/statistics"
                  element={
                    <Statistics {...props} workspaceId={info.workspaceId} />
                  }
                />
                <Route
                  path="/settings"
                  element={
                    <Settings
                      key={instanceKey}
                      mobileShortcut={{ shown: showMobile, toggle: () => {
                        setShowMobile(!showMobile);
                        try { localStorage.setItem("perch:show-mobile", showMobile ? "0" : "1"); }
                        catch { /* 只在本次会话中生效。 */ }
                      } }}
                      {...props}
                      info={info}
                      onInfo={next => next ? switchWorkspace(client, next) : refreshInfo()}
                      search={search}
                    />
                  }
                />
                  </Routes>
                  </div>
                </ErrorBoundary>
              )}
            </Suspense>
          </main>
        )}
        <footer className="statusbar">
          {native && usagePrefs.showInGlobalStatusbar ? (
            <div className="statusbar-usage-slot">
              <UsageBar
                variant="statusbar"
                connections={agentConnections}
                snapshots={agentUsage}
                refreshing={refreshingAgentUsage}
                refreshingId={refreshingAgentUsageId}
                showInGlobalStatusbar={usagePrefs.showInGlobalStatusbar}
                onToggleGlobalStatusbar={next => void toggleGlobalUsageBar(next)}
                onRefresh={() => void refreshGlobalUsage()}
                onRefreshOne={id => void refreshGlobalUsageOne(id)}
              />
            </div>
          ) : (
            <span className="statusbar-workspace">
              <i />
              {native ? "本地工作空间" : "界面预览"}
            </span>
          )}
          <span
            className="statusbar-message"
            role="status"
            aria-live="polite"
            aria-atomic="true"
            title={statusText || undefined}
          >
            {statusText}
          </span>
          <span className="statusbar-storage">
            SQLite ·{" "}
            {data.connections.length
              ? "已配置 " + data.connections.length + " 个禅道连接"
              : "禅道未连接"}
          </span>
        </footer>
      </div>
    </div>
  );
}
createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <QueryClientProvider client={client}>
      <HashRouter>
        <App />
      </HashRouter>
    </QueryClientProvider>
  </React.StrictMode>,
);
