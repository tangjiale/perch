import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { open, save } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  Code2,
  Copy,
  Download,
  FolderOpen,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  Save,
  Send,
  Square,
  Trash2,
  Upload,
  WrapText,
  X,
  XCircle,
} from "lucide-react";
import GlassSelect from "../../components/GlassSelect";
import { api, native } from "../../lib/api";
import {
  HTTP_METHODS,
  createEmptyRequest,
  evaluateJsonPathFilter,
  formatHttpSize,
  makeHttpId,
  methodBadgeTone,
  parseCurlCommand,
  statusBadgeTone,
  syncParamsToUrl,
  syncUrlToParams,
  tokenizeJsonPretty,
  type HttpAssertionOperator,
  type HttpAssertionRule,
  type HttpAssertionSource,
  type HttpBodyKind,
  type HttpCollection,
  type HttpEnvVariable,
  type HttpEnvironment,
  type HttpExtractRule,
  type HttpHistoryItem,
  type HttpImportPayload,
  type HttpRequestSnapshot,
  type HttpSavedRequest,
  type HttpSendResult,
  type HttpWorkspaceState,
} from "../../lib/http-client";
import { AuthFields, CodeGeneratorModal, CollectionSettingsModal, ImportModal, SaveRequestModal } from "./HttpModals";
import HttpSidebar from "./HttpSidebar";
import { KeyValueEditor, MultipartEditor } from "./KeyValueEditor";
import "./http-client.css";

type ReqSubTab = "params" | "body" | "headers" | "auth" | "tests" | "options";
type RespSubTab = "pretty" | "raw" | "preview" | "headers" | "cookies" | "tests";

interface RequestTab {
  tabId: string;
  savedId: string | null;
  revision: number | null;
  collectionId: string | null;
  dirty: boolean;
  sending: boolean;
  request: HttpRequestSnapshot;
  response: HttpSendResult | null;
  reqTab: ReqSubTab;
  respTab: RespSubTab;
}

const makeTab = (
  req?: HttpRequestSnapshot,
  meta?: { savedId?: string | null; revision?: number | null; collectionId?: string | null },
): RequestTab => ({
  tabId: makeHttpId("tab"),
  savedId: meta?.savedId ?? null,
  revision: meta?.revision ?? null,
  collectionId: meta?.collectionId ?? null,
  dirty: false,
  sending: false,
  request: req ? structuredClone(req) : createEmptyRequest(),
  response: null,
  reqTab: "params",
  respTab: "pretty",
});

const errText = (e: unknown) => (e instanceof Error ? e.message : String(e));

export default function HttpClientTool({
  notify,
}: {
  notify: (text: string) => void;
}) {
  const [workspace, setWorkspace] = useState<HttpWorkspaceState>({
    collections: [],
    requests: [],
    environments: [],
    history: [],
  });
  const [activeEnvId, setActiveEnvId] = useState<string | null>(null);
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [tabs, setTabs] = useState<RequestTab[]>(() => [makeTab()]);
  const [activeTabId, setActiveTabId] = useState<string>(() => "");
  const [wrapLines, setWrapLines] = useState(true);
  const [jsonPathFilter, setJsonPathFilter] = useState("");
  const [detectedCurl, setDetectedCurl] = useState<string | null>(null);
  const [bodyJsonError, setBodyJsonError] = useState<string | null>(null);

  const [saveModalOpen, setSaveModalOpen] = useState(false);
  const [codeModalOpen, setCodeModalOpen] = useState(false);
  const [importModalOpen, setImportModalOpen] = useState(false);
  const [editingCollection, setEditingCollection] = useState<HttpCollection | null>(null);

  const activeTab = useMemo(
    () => tabs.find((t) => t.tabId === activeTabId) ?? tabs[0],
    [activeTabId, tabs],
  );

  useEffect(() => {
    if (!activeTabId && tabs[0]) {
      setActiveTabId(tabs[0].tabId);
    }
  }, [activeTabId, tabs]);

  const loadWorkspace = useCallback(async () => {
    if (!native) return;
    try {
      const state = await api.httpClientLoad();
      setWorkspace(state);
    } catch (e) {
      notify(`加载 HTTP API 工作台失败：${errText(e)}`);
    }
  }, [notify]);

  useEffect(() => {
    void loadWorkspace();
  }, [loadWorkspace]);

  const updateTab = useCallback(
    (tabId: string, updater: (prev: RequestTab) => RequestTab) => {
      setTabs((prev) => prev.map((t) => (t.tabId === tabId ? updater(t) : t)));
    },
    [],
  );

  const updateRequest = useCallback(
    (patch: Partial<HttpRequestSnapshot>) => {
      if (!activeTab) return;
      updateTab(activeTab.tabId, (prev) => ({
        ...prev,
        dirty: true,
        request: { ...prev.request, ...patch },
      }));
    },
    [activeTab, updateTab],
  );

  const envMap = useMemo(() => {
    const out: Record<string, string> = {};
    const globalEnv = workspace.environments.find((e) => e.isGlobal);
    const activeEnv = workspace.environments.find((e) => e.id === activeEnvId && !e.isGlobal);
    for (const env of [globalEnv, activeEnv]) {
      if (!env) continue;
      for (const v of env.variables) {
        if (v.enabled && !v.secret && v.key.trim()) {
          out[v.key.trim()] = v.value;
        }
      }
    }
    return out;
  }, [activeEnvId, workspace.environments]);

  const envSelectOptions = useMemo(
    () => [
      { value: "__none__", label: "仅全局变量" },
      ...workspace.environments
        .filter((e) => !e.isGlobal)
        .map((e) => ({ value: e.id, label: e.name })),
    ],
    [workspace.environments],
  );

  const handleSend = useCallback(async () => {
    if (!native || !activeTab || activeTab.sending) return;
    if (!activeTab.request.url.trim()) {
      notify("请先输入请求 URL");
      return;
    }
    const tabId = activeTab.tabId;
    const reqId = makeHttpId("req");
    sendIdRef.current[tabId] = reqId;
    updateTab(tabId, (prev) => ({ ...prev, sending: true }));
    try {
      const result = await api.httpClientSend({
        requestId: reqId,
        savedRequestId: activeTab.savedId,
        collectionId: activeTab.collectionId,
        environmentId: activeEnvId,
        ...activeTab.request,
        recordHistory: true,
      });
      updateTab(tabId, (prev) => ({
        ...prev,
        sending: false,
        response: result,
        respTab:
          result.assertionResults.some((a) => !a.passed)
            ? "tests"
            : result.previewImageDataUrl
              ? "preview"
              : "pretty",
      }));
      if (result.historyItem) {
        setWorkspace((prev) => ({
          ...prev,
          history: [result.historyItem!, ...prev.history].slice(0, 200),
        }));
      }
      if (result.updatedEnvironments) {
        setWorkspace((prev) => ({
          ...prev,
          environments: result.updatedEnvironments!,
        }));
      }
      if (result.extractedVars.some((v) => v.applied)) {
        notify(`已自动提取 ${result.extractedVars.filter((v) => v.applied).length} 个变量到环境`);
      }
    } catch (e) {
      updateTab(tabId, (prev) => ({
        ...prev,
        sending: false,
        response: {
          ok: false,
          cancelled: false,
          error: errText(e),
          finalUrl: activeTab.request.url,
          status: null,
          statusText: "",
          durationMs: 0,
          sizeBytes: 0,
          headers: [],
          cookies: [],
          contentType: "",
          bodyText: "",
          bodyTruncated: false,
          isBinary: false,
          assertionResults: [],
          extractedVars: [],
        },
      }));
    } finally {
      delete sendIdRef.current[tabId];
    }
  }, [activeEnvId, activeTab, notify, updateTab]);

  const sendIdRef = useRef<Record<string, string>>({});

  const handleCancel = async () => {
    if (!native || !activeTab) return;
    const reqId = sendIdRef.current[activeTab.tabId];
    if (reqId) {
      await api.httpClientCancel(reqId);
    }
  };

  const handleSaveCurrent = useCallback(async () => {
    if (!native || !activeTab) return;
    if (!activeTab.savedId || activeTab.revision == null) {
      setSaveModalOpen(true);
      return;
    }
    try {
      const saved = await api.httpClientSaveRequest({
        id: activeTab.savedId,
        revision: activeTab.revision,
        collectionId: activeTab.collectionId,
        ...activeTab.request,
      });
      setWorkspace((prev) => ({
        ...prev,
        requests: prev.requests.map((r) => (r.id === saved.id ? saved : r)),
      }));
      updateTab(activeTab.tabId, (prev) => ({
        ...prev,
        dirty: false,
        revision: saved.revision,
      }));
      notify("请求已保存");
    } catch (e) {
      notify(`保存失败：${errText(e)}`);
    }
  }, [activeTab, notify, updateTab]);

  const handleSaveFromModal = async (name: string, collectionId: string | null) => {
    if (!native || !activeTab) return;
    try {
      const saved = await api.httpClientSaveRequest({
        id: activeTab.savedId,
        revision: activeTab.revision,
        collectionId,
        ...activeTab.request,
        name,
      });
      setWorkspace((prev) => {
        const exists = prev.requests.some((r) => r.id === saved.id);
        return {
          ...prev,
          requests: exists
            ? prev.requests.map((r) => (r.id === saved.id ? saved : r))
            : [...prev.requests, saved],
        };
      });
      updateTab(activeTab.tabId, (prev) => ({
        ...prev,
        savedId: saved.id,
        revision: saved.revision,
        collectionId: saved.collectionId ?? null,
        dirty: false,
        request: { ...prev.request, name: saved.name },
      }));
      setSaveModalOpen(false);
      notify(`已保存请求「${saved.name}」`);
    } catch (e) {
      notify(`保存失败：${errText(e)}`);
    }
  };

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
        e.preventDefault();
        void handleSend();
      } else if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "s") {
        e.preventDefault();
        void handleSaveCurrent();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [handleSaveCurrent, handleSend]);

  const openSavedRequest = (req: HttpSavedRequest) => {
    const existing = tabs.find((t) => t.savedId === req.id);
    if (existing) {
      setActiveTabId(existing.tabId);
      return;
    }
    const next = makeTab(
      {
        name: req.name,
        method: req.method,
        url: req.url,
        params: req.params,
        headers: req.headers,
        auth: req.auth,
        body: req.body,
        tests: req.tests,
        extracts: req.extracts,
        options: req.options,
      },
      { savedId: req.id, revision: req.revision, collectionId: req.collectionId ?? null },
    );
    setTabs((prev) => [...prev, next]);
    setActiveTabId(next.tabId);
  };

  const openHistoryItem = (item: HttpHistoryItem) => {
    const next = makeTab(item.request);
    setTabs((prev) => [...prev, next]);
    setActiveTabId(next.tabId);
  };

  const createCollection = async (parentId: string | null) => {
    if (!native) return;
    const name = parentId ? "新建文件夹" : "新建集合";
    try {
      const created = await api.httpClientSaveCollection({
        parentId,
        name,
        auth: createEmptyRequest().auth,
        headers: [],
      });
      setWorkspace((prev) => ({ ...prev, collections: [...prev.collections, created] }));
      setEditingCollection(created);
    } catch (e) {
      notify(`创建集合失败：${errText(e)}`);
    }
  };

  const createEnvironment = async () => {
    if (!native) return;
    try {
      const created = await api.httpClientSaveEnvironment({
        name: `环境 ${workspace.environments.length}`,
        variables: [],
      });
      setWorkspace((prev) => ({ ...prev, environments: [...prev.environments, created] }));
      setActiveEnvId(created.id);
      notify(`已创建环境「${created.name}」`);
    } catch (e) {
      notify(`创建环境失败：${errText(e)}`);
    }
  };

  const handleSaveEnvironment = async (
    env: HttpEnvironment,
    nextVars?: HttpEnvVariable[],
    nextName?: string,
  ) => {
    if (!native) return;
    try {
      const saved = await api.httpClientSaveEnvironment({
        id: env.id,
        revision: env.revision,
        name: (nextName ?? env.name).trim() || env.name,
        isGlobal: env.isGlobal,
        variables: nextVars ?? env.variables,
        sortOrder: env.sortOrder,
      });
      setWorkspace((prev) => ({
        ...prev,
        environments: prev.environments.map((e) => (e.id === saved.id ? saved : e)),
      }));
      notify("环境变量已保存");
    } catch (e) {
      notify(`保存环境失败：${errText(e)}`);
    }
  };

  const handleImportCollections = async (payload: HttpImportPayload, format: string) => {
    if (!native) return;
    try {
      const next = await api.httpClientImportCollections(payload);
      setWorkspace(next);
      setImportModalOpen(false);
      notify(`已导入 ${format.toUpperCase()} 集合`);
    } catch (e) {
      notify(`导入失败：${errText(e)}`);
    }
  };

  const formatJsonBody = () => {
    if (!activeTab) return;
    try {
      const formatted = JSON.stringify(JSON.parse(activeTab.request.body.text), null, 2);
      updateRequest({ body: { ...activeTab.request.body, text: formatted } });
      setBodyJsonError(null);
    } catch (e) {
      setBodyJsonError(e instanceof Error ? e.message : "JSON 语法错误");
    }
  };

  const pickBinaryBody = async () => {
    if (!native || !activeTab) return;
    const picked = await open({ multiple: false, directory: false, title: "选择二进制文件" });
    if (typeof picked === "string") {
      updateRequest({ body: { ...activeTab.request.body, binaryPath: picked } });
    }
  };

  const saveResponseToFile = async () => {
    if (!native || !activeTab?.response) return;
    const picked = await save({
      title: "保存响应内容",
      defaultPath: activeTab.response.contentType.includes("json")
        ? "response.json"
        : "response.txt",
    });
    if (typeof picked !== "string") return;
    try {
      await api.httpClientSaveResponseFile(picked, activeTab.response.bodyText);
      notify("响应内容已保存");
    } catch (e) {
      notify(`保存失败：${errText(e)}`);
    }
  };

  const prettyDisplay = useMemo(() => {
    const raw = activeTab?.response?.bodyText ?? "";
    if (!raw) return "";
    let formatted = raw;
    let isJson = false;
    try {
      formatted = JSON.stringify(JSON.parse(raw), null, 2);
      isJson = true;
    } catch {
      isJson = false;
    }
    if (isJson && jsonPathFilter.trim()) {
      return evaluateJsonPathFilter(formatted, jsonPathFilter);
    }
    return formatted;
  }, [activeTab?.response?.bodyText, jsonPathFilter]);

  const jsonTokens = useMemo(() => {
    if (!prettyDisplay) return [];
    const t = prettyDisplay.trim();
    if (
      (t.startsWith("{") && t.endsWith("}")) ||
      (t.startsWith("[") && t.endsWith("]"))
    ) {
      return tokenizeJsonPretty(prettyDisplay);
    }
    return [];
  }, [prettyDisplay]);

  if (!activeTab) return null;

  const isHtmlResponse = activeTab.response?.contentType.toLowerCase().includes("html");
  const passedCount =
    activeTab.response?.assertionResults.filter((r) => r.passed).length ?? 0;

  return (
    <div className="hc-shell">
      {sidebarOpen && (
        <HttpSidebar
          collections={workspace.collections}
          requests={workspace.requests}
          environments={workspace.environments}
          history={workspace.history}
          activeEnvId={activeEnvId}
          onSelectEnv={setActiveEnvId}
          onOpenRequest={openSavedRequest}
          onOpenHistory={openHistoryItem}
          onNewRequestInCollection={(collectionId) => {
            const next = makeTab(createEmptyRequest(), { collectionId });
            setTabs((prev) => [...prev, next]);
            setActiveTabId(next.tabId);
          }}
          onCreateCollection={(parentId) => void createCollection(parentId)}
          onEditCollection={setEditingCollection}
          onDeleteCollection={async (col) => {
            if (!native) return;
            try {
              await api.httpClientDeleteCollection(col.id, col.revision);
              await loadWorkspace();
              notify(`已删除集合「${col.name}」`);
            } catch (e) {
              notify(`删除失败：${errText(e)}`);
            }
          }}
          onDeleteRequest={async (req) => {
            if (!native) return;
            try {
              await api.httpClientDeleteRequest(req.id, req.revision);
              await loadWorkspace();
              notify(`已删除请求「${req.name}」`);
            } catch (e) {
              notify(`删除失败：${errText(e)}`);
            }
          }}
          onDuplicateRequest={async (req) => {
            if (!native) return;
            try {
              const dup = await api.httpClientSaveRequest({
                collectionId: req.collectionId,
                name: `${req.name} 副本`,
                method: req.method,
                url: req.url,
                params: req.params,
                headers: req.headers,
                auth: req.auth,
                body: req.body,
                tests: req.tests,
                extracts: req.extracts,
                options: req.options,
              });
              setWorkspace((prev) => ({ ...prev, requests: [...prev.requests, dup] }));
              notify("已复制请求");
            } catch (e) {
              notify(`复制失败：${errText(e)}`);
            }
          }}
          onSaveEnvironment={(env, nextVars, nextName) =>
            void handleSaveEnvironment(env, nextVars, nextName)
          }
          onCreateEnvironment={() => void createEnvironment()}
          onDeleteEnvironment={async (env) => {
            if (!native) return;
            try {
              await api.httpClientDeleteEnvironment(env.id, env.revision);
              if (activeEnvId === env.id) setActiveEnvId(null);
              await loadWorkspace();
              notify(`已删除环境「${env.name}」`);
            } catch (e) {
              notify(`删除失败：${errText(e)}`);
            }
          }}
          onToggleHistoryStar={async (id) => {
            if (!native) return;
            try {
              const starred = await api.httpClientToggleHistoryStar(id);
              setWorkspace((prev) => ({
                ...prev,
                history: prev.history.map((h) => (h.id === id ? { ...h, starred } : h)),
              }));
            } catch (e) {
              notify(`操作失败：${errText(e)}`);
            }
          }}
          onDeleteHistory={async (id) => {
            if (!native) return;
            try {
              await api.httpClientDeleteHistory(id);
              setWorkspace((prev) => ({
                ...prev,
                history: prev.history.filter((h) => h.id !== id),
              }));
            } catch (e) {
              notify(`删除失败：${errText(e)}`);
            }
          }}
          onClearHistory={async (includeStarred) => {
            if (!native) return;
            try {
              await api.httpClientClearHistory(includeStarred);
              await loadWorkspace();
              notify("已清空历史记录");
            } catch (e) {
              notify(`清空失败：${errText(e)}`);
            }
          }}
          notify={notify}
        />
      )}

      <div className="hc-main">
        {/* 顶部标签页与全局控制 */}
        <div className="hc-topbar">
          <button
            type="button"
            className="icon-button"
            title={sidebarOpen ? "收起侧栏" : "展开侧栏"}
            onClick={() => setSidebarOpen((v) => !v)}
          >
            {sidebarOpen ? <PanelLeftClose size={15} /> : <PanelLeftOpen size={15} />}
          </button>

          <div className="hc-tabs-strip">
            {tabs.map((tab) => (
              <div
                key={tab.tabId}
                className={`hc-req-tab${tab.tabId === activeTab.tabId ? " is-active" : ""}`}
                onClick={() => setActiveTabId(tab.tabId)}
              >
                <span className={`hc-method-tag is-${methodBadgeTone(tab.request.method)}`}>
                  {tab.request.method}
                </span>
                <span className="hc-tab-name" title={tab.request.url || tab.request.name}>
                  {tab.request.name || tab.request.url || "未命名请求"}
                </span>
                {tab.dirty && <span className="hc-dirty-dot" title="未保存修改" />}
                {tabs.length > 1 && (
                  <button
                    type="button"
                    className="hc-tab-close"
                    aria-label="关闭标签"
                    onClick={(e) => {
                      e.stopPropagation();
                      const remain = tabs.filter((t) => t.tabId !== tab.tabId);
                      setTabs(remain);
                      if (activeTab.tabId === tab.tabId) {
                        setActiveTabId(remain[remain.length - 1].tabId);
                      }
                    }}
                  >
                    <X size={11} />
                  </button>
                )}
              </div>
            ))}
            <button
              type="button"
              className="icon-button hc-tab-add"
              title="新建标签页"
              onClick={() => {
                const next = makeTab();
                setTabs((prev) => [...prev, next]);
                setActiveTabId(next.tabId);
              }}
            >
              <Plus size={14} />
            </button>
          </div>

          <div className="hc-topbar-right">
            <div className="hc-env-select">
              <GlassSelect
                aria-label="选择当前环境"
                options={envSelectOptions}
                value={activeEnvId ?? "__none__"}
                onValueChange={(val) => setActiveEnvId(val === "__none__" ? null : val)}
              />
            </div>
            <button type="button" onClick={() => setImportModalOpen(true)}>
              <Upload size={13} aria-hidden="true" />
              导入
            </button>
            <button type="button" onClick={() => setCodeModalOpen(true)}>
              <Code2 size={13} aria-hidden="true" />
              代码
            </button>
          </div>
        </div>

        {/* URL 请求栏 */}
        <div className="hc-url-bar">
          <div className="hc-method-select">
            <GlassSelect
              aria-label="HTTP 请求方法"
              options={HTTP_METHODS.map((m) => ({ value: m, label: m }))}
              value={activeTab.request.method}
              onValueChange={(val) => updateRequest({ method: val })}
            />
          </div>
          <input
            type="text"
            className="hc-url-input"
            value={activeTab.request.url}
            spellCheck={false}
            placeholder="输入请求地址，支持 <<baseUrl>> 或 {{baseUrl}} 变量（可粘贴 cURL）"
            onChange={(e) => {
              const nextUrl = e.target.value;
              const synced = syncUrlToParams(nextUrl, activeTab.request.params);
              updateRequest({ url: nextUrl, params: synced });
              if (detectedCurl) setDetectedCurl(null);
            }}
            onPaste={(e) => {
              const pasted = e.clipboardData.getData("text").trim();
              if (/^curl\s+/i.test(pasted)) {
                setDetectedCurl(pasted);
              }
            }}
          />
          {activeTab.sending ? (
            <button type="button" className="hc-cancel-btn" onClick={() => void handleCancel()}>
              <Square size={13} aria-hidden="true" />
              取消
            </button>
          ) : (
            <button
              type="button"
              className="primary hc-send-btn"
              disabled={!native}
              onClick={() => void handleSend()}
            >
              <Send size={13} aria-hidden="true" />
              发送
            </button>
          )}
          <button
            type="button"
            disabled={!native}
            onClick={() => void handleSaveCurrent()}
            title="保存请求 (Cmd/Ctrl+S)"
          >
            <Save size={13} aria-hidden="true" />
            保存
          </button>
        </div>

        {detectedCurl && (
          <div className="hc-curl-banner">
            <span>检测到粘贴了 cURL 命令，是否自动解析填充到当前标签？</span>
            <div>
              <button
                type="button"
                className="primary"
                onClick={() => {
                  try {
                    const parsed = parseCurlCommand(detectedCurl);
                    updateRequest(parsed);
                    notify("已解析 cURL 命令");
                  } catch (e) {
                    notify(`解析失败：${errText(e)}`);
                  } finally {
                    setDetectedCurl(null);
                  }
                }}
              >
                立即导入
              </button>
              <button type="button" onClick={() => setDetectedCurl(null)}>
                忽略
              </button>
            </div>
          </div>
        )}

        {/* 主体上下分栏：请求编辑区 + 响应区 */}
        <div className="hc-split">
          <section className="hc-pane hc-req-pane">
            <div className="hc-subtabs" role="tablist">
              {(
                [
                  ["params", `参数${activeTab.request.params.filter((i) => i.enabled && i.key).length ? ` (${activeTab.request.params.filter((i) => i.enabled && i.key).length})` : ""}`],
                  ["body", "请求体"],
                  ["headers", `请求头${activeTab.request.headers.filter((i) => i.enabled && i.key).length ? ` (${activeTab.request.headers.filter((i) => i.enabled && i.key).length})` : ""}`],
                  ["auth", "认证"],
                  ["tests", `测试与提取${activeTab.request.tests.length + activeTab.request.extracts.length ? ` (${activeTab.request.tests.length + activeTab.request.extracts.length})` : ""}`],
                  ["options", "选项"],
                ] as Array<[ReqSubTab, string]>
              ).map(([key, label]) => (
                <button
                  key={key}
                  type="button"
                  role="tab"
                  aria-selected={activeTab.reqTab === key}
                  className={activeTab.reqTab === key ? "is-active" : undefined}
                  onClick={() => updateTab(activeTab.tabId, (p) => ({ ...p, reqTab: key }))}
                >
                  {label}
                </button>
              ))}
            </div>

            <div className="hc-pane-body">
              {activeTab.reqTab === "params" && (
                <KeyValueEditor
                  items={activeTab.request.params}
                  onChange={(params) =>
                    updateRequest({
                      params,
                      url: syncParamsToUrl(activeTab.request.url, params),
                    })
                  }
                />
              )}

              {activeTab.reqTab === "headers" && (
                <KeyValueEditor
                  items={activeTab.request.headers}
                  onChange={(headers) => updateRequest({ headers })}
                  keyPlaceholder="Header 名称"
                  headerAutocomplete
                />
              )}

              {activeTab.reqTab === "auth" && (
                <AuthFields
                  auth={activeTab.request.auth}
                  onChange={(auth) => updateRequest({ auth })}
                />
              )}

              {activeTab.reqTab === "body" && (
                <div className="hc-body-editor">
                  <div className="hc-body-toolbar">
                    {(
                      [
                        ["none", "无"],
                        ["json", "JSON"],
                        ["raw", "原始文本"],
                        ["form_urlencoded", "x-www-form-urlencoded"],
                        ["multipart", "Multipart 表单"],
                        ["binary", "二进制文件"],
                      ] as Array<[HttpBodyKind, string]>
                    ).map(([kind, label]) => (
                      <button
                        key={kind}
                        type="button"
                        className={activeTab.request.body.kind === kind ? "is-active" : undefined}
                        onClick={() =>
                          updateRequest({
                            body: { ...activeTab.request.body, kind },
                          })
                        }
                      >
                        {label}
                      </button>
                    ))}
                    {activeTab.request.body.kind === "json" && (
                      <button type="button" className="hc-body-fmt" onClick={formatJsonBody}>
                        格式化 JSON
                      </button>
                    )}
                    {activeTab.request.body.kind === "raw" && (
                      <input
                        type="text"
                        className="hc-ct-input"
                        value={activeTab.request.body.contentType}
                        placeholder="Content-Type"
                        onChange={(e) =>
                          updateRequest({
                            body: { ...activeTab.request.body, contentType: e.target.value },
                          })
                        }
                      />
                    )}
                  </div>

                  {activeTab.request.body.kind === "none" && (
                    <div className="hc-kv-empty">该请求不包含请求体。</div>
                  )}

                  {(activeTab.request.body.kind === "json" ||
                    activeTab.request.body.kind === "raw") && (
                    <>
                      <textarea
                        className="hc-body-textarea"
                        value={activeTab.request.body.text}
                        spellCheck={false}
                        placeholder={
                          activeTab.request.body.kind === "json"
                            ? '{\n  "key": "value"\n}'
                            : "输入原始请求体…"
                        }
                        onChange={(e) => {
                          setBodyJsonError(null);
                          updateRequest({
                            body: { ...activeTab.request.body, text: e.target.value },
                          });
                        }}
                      />
                      {bodyJsonError && (
                        <div className="hc-inline-error">JSON 格式错误：{bodyJsonError}</div>
                      )}
                    </>
                  )}

                  {activeTab.request.body.kind === "form_urlencoded" && (
                    <KeyValueEditor
                      items={activeTab.request.body.formItems}
                      onChange={(formItems) =>
                        updateRequest({
                          body: { ...activeTab.request.body, formItems },
                        })
                      }
                    />
                  )}

                  {activeTab.request.body.kind === "multipart" && (
                    <MultipartEditor
                      items={activeTab.request.body.multipartItems}
                      onChange={(multipartItems) =>
                        updateRequest({
                          body: { ...activeTab.request.body, multipartItems },
                        })
                      }
                    />
                  )}

                  {activeTab.request.body.kind === "binary" && (
                    <div className="hc-binary-box">
                      <span>
                        {activeTab.request.body.binaryPath || "尚未选择本地二进制文件"}
                      </span>
                      <button type="button" disabled={!native} onClick={() => void pickBinaryBody()}>
                        <FolderOpen size={13} aria-hidden="true" />
                        选择文件
                      </button>
                    </div>
                  )}
                </div>
              )}

              {activeTab.reqTab === "tests" && (
                <TestsAndExtractsEditor
                  tests={activeTab.request.tests}
                  extracts={activeTab.request.extracts}
                  onChangeTests={(tests) => updateRequest({ tests })}
                  onChangeExtracts={(extracts) => updateRequest({ extracts })}
                />
              )}

              {activeTab.reqTab === "options" && (
                <div className="hc-options-grid">
                  <label className="tool-field">
                    请求超时（毫秒）
                    <input
                      type="number"
                      min={1000}
                      max={300000}
                      step={1000}
                      value={activeTab.request.options.timeoutMs}
                      onChange={(e) =>
                        updateRequest({
                          options: {
                            ...activeTab.request.options,
                            timeoutMs: Math.max(1000, Number(e.target.value) || 30000),
                          },
                        })
                      }
                    />
                  </label>
                  <label className="tool-field">
                    代理地址（可选）
                    <input
                      type="text"
                      value={activeTab.request.options.proxyUrl ?? ""}
                      placeholder="例如 http://127.0.0.1:7890"
                      onChange={(e) =>
                        updateRequest({
                          options: {
                            ...activeTab.request.options,
                            proxyUrl: e.target.value,
                          },
                        })
                      }
                    />
                  </label>
                  <label className="hc-inline-check">
                    <input
                      type="checkbox"
                      checked={activeTab.request.options.followRedirects}
                      onChange={(e) =>
                        updateRequest({
                          options: {
                            ...activeTab.request.options,
                            followRedirects: e.target.checked,
                          },
                        })
                      }
                    />
                    <span>自动跟随 3xx 重定向（最多 10 次）</span>
                  </label>
                  <label className="hc-inline-check">
                    <input
                      type="checkbox"
                      checked={activeTab.request.options.verifyTls}
                      onChange={(e) =>
                        updateRequest({
                          options: {
                            ...activeTab.request.options,
                            verifyTls: e.target.checked,
                          },
                        })
                      }
                    />
                    <span>校验证书（关闭可调试本地自签名 HTTPS）</span>
                  </label>
                </div>
              )}
            </div>
          </section>

          <section className="hc-pane hc-resp-pane">
            <div className="hc-resp-head">
              <div className="hc-subtabs" role="tablist">
                {(
                  [
                    ["pretty", "格式化"],
                    ["raw", "原始"],
                    ["preview", "预览"],
                    ["headers", `响应头${activeTab.response ? ` (${activeTab.response.headers.length})` : ""}`],
                    ["cookies", `Cookies${activeTab.response?.cookies.length ? ` (${activeTab.response.cookies.length})` : ""}`],
                    ["tests", `测试结果${activeTab.response?.assertionResults.length ? ` (${passedCount}/${activeTab.response.assertionResults.length})` : ""}`],
                  ] as Array<[RespSubTab, string]>
                ).map(([key, label]) => (
                  <button
                    key={key}
                    type="button"
                    role="tab"
                    aria-selected={activeTab.respTab === key}
                    className={activeTab.respTab === key ? "is-active" : undefined}
                    onClick={() => updateTab(activeTab.tabId, (p) => ({ ...p, respTab: key }))}
                  >
                    {label}
                  </button>
                ))}
              </div>

              {activeTab.response && (
                <div className="hc-resp-meta">
                  {activeTab.response.status != null && (
                    <span className={`hc-status-badge is-${statusBadgeTone(activeTab.response.status)}`}>
                      {activeTab.response.status} {activeTab.response.statusText}
                    </span>
                  )}
                  <span className="hc-meta-text">{activeTab.response.durationMs} ms</span>
                  <span className="hc-meta-text">{formatHttpSize(activeTab.response.sizeBytes)}</span>
                  <button
                    type="button"
                    className="icon-button"
                    title="自动换行"
                    onClick={() => setWrapLines((v) => !v)}
                  >
                    <WrapText size={13} />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    title="复制响应体"
                    onClick={async () => {
                      await navigator.clipboard.writeText(activeTab.response?.bodyText ?? "");
                      notify("已复制响应内容");
                    }}
                  >
                    <Copy size={13} />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    title="保存到文件"
                    onClick={() => void saveResponseToFile()}
                  >
                    <Download size={13} />
                  </button>
                </div>
              )}
            </div>

            <div className="hc-pane-body">
              {!activeTab.response ? (
                <div className="hc-kv-empty">
                  点击「发送」或按 Cmd/Ctrl + Enter 发起原生 HTTP 请求（无浏览器 CORS 限制）。
                </div>
              ) : !activeTab.response.ok ? (
                <div className="hc-inline-error is-block">
                  {activeTab.response.cancelled ? "已取消本次请求" : activeTab.response.error}
                </div>
              ) : activeTab.respTab === "pretty" ? (
                <div className="hc-resp-pretty-wrap">
                  <div className="hc-jsonpath-bar">
                    <input
                      type="text"
                      value={jsonPathFilter}
                      onChange={(e) => setJsonPathFilter(e.target.value)}
                      placeholder="JSONPath 实时过滤，例如 $.data.items[0].name"
                      spellCheck={false}
                    />
                    {activeTab.response.bodyTruncated && (
                      <span className="hc-trunc-badge">内容过大，已截断预览</span>
                    )}
                  </div>
                  <pre className={`hc-resp-pre${wrapLines ? " is-wrap" : ""}`}>
                    {jsonTokens.length > 0
                      ? jsonTokens.map((tok, i) =>
                          tok.type === "plain" ? (
                            tok.text
                          ) : (
                            <span key={i} className={`hc-tok-${tok.type}`}>
                              {tok.text}
                            </span>
                          ),
                        )
                      : prettyDisplay}
                  </pre>
                </div>
              ) : activeTab.respTab === "raw" ? (
                <pre className={`hc-resp-pre${wrapLines ? " is-wrap" : ""}`}>
                  {activeTab.response.bodyText}
                </pre>
              ) : activeTab.respTab === "preview" ? (
                activeTab.response.previewImageDataUrl ? (
                  <div className="hc-img-preview">
                    <img src={activeTab.response.previewImageDataUrl} alt="响应图片预览" />
                  </div>
                ) : isHtmlResponse ? (
                  <div className="hc-html-safe">
                    <p className="hc-auth-hint">
                      为防止执行不可信脚本或加载远程资源，HTML 响应仅以纯文本安全展示：
                    </p>
                    <pre className="hc-resp-pre is-wrap">{activeTab.response.bodyText}</pre>
                  </div>
                ) : (
                  <div className="hc-kv-empty">
                    当前响应类型（{activeTab.response.contentType || "未知"}）暂不支持富媒体预览，请查看「格式化」或「原始」。
                  </div>
                )
              ) : activeTab.respTab === "headers" ? (
                <div className="hc-kv-table">
                  {activeTab.response.headers.map((h) => (
                    <div key={h.id} className="hc-kv-static-row">
                      <span className="hc-kv-static-key">{h.key}</span>
                      <span className="hc-kv-static-val">{h.value}</span>
                    </div>
                  ))}
                </div>
              ) : activeTab.respTab === "cookies" ? (
                activeTab.response.cookies.length === 0 ? (
                  <div className="hc-kv-empty">响应未包含 Set-Cookie。</div>
                ) : (
                  <div className="hc-kv-table">
                    {activeTab.response.cookies.map((c, idx) => (
                      <div key={`${c.name}-${idx}`} className="hc-kv-static-row">
                        <span className="hc-kv-static-key">{c.name}</span>
                        <span className="hc-kv-static-val">
                          {c.value}
                          {c.domain ? ` · Domain=${c.domain}` : ""}
                          {c.path ? ` · Path=${c.path}` : ""}
                          {c.httpOnly ? " · HttpOnly" : ""}
                          {c.secure ? " · Secure" : ""}
                        </span>
                      </div>
                    ))}
                  </div>
                )
              ) : (
                <div className="hc-test-results">
                  {activeTab.response.assertionResults.length === 0 &&
                    activeTab.response.extractedVars.length === 0 && (
                      <div className="hc-kv-empty">未配置断言规则或变量提取规则。</div>
                    )}
                  {activeTab.response.assertionResults.map((r) => (
                    <div key={r.ruleId} className={`hc-test-row ${r.passed ? "is-pass" : "is-fail"}`}>
                      {r.passed ? <CheckCircle2 size={14} /> : <XCircle size={14} />}
                      <span className="hc-test-label">{r.label}</span>
                      <span className="hc-test-msg">{r.message}</span>
                    </div>
                  ))}
                  {activeTab.response.extractedVars.map((v, idx) => (
                    <div key={`${v.targetVar}-${idx}`} className="hc-test-row is-extract">
                      <span className="hc-pill-active">提取变量</span>
                      <span className="hc-test-label">{"<<" + v.targetVar + ">>"}</span>
                      <span className="hc-test-msg">{v.value}</span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </section>
        </div>
      </div>

      {saveModalOpen && (
        <SaveRequestModal
          initialName={activeTab.request.name}
          initialCollectionId={activeTab.collectionId}
          collections={workspace.collections}
          onClose={() => setSaveModalOpen(false)}
          onSave={(name, colId) => void handleSaveFromModal(name, colId)}
        />
      )}

      {editingCollection && (
        <CollectionSettingsModal
          collection={editingCollection}
          onClose={() => setEditingCollection(null)}
          onSave={async (name, description, auth, headers) => {
            if (!native) return;
            try {
              const saved = await api.httpClientSaveCollection({
                id: editingCollection.id,
                revision: editingCollection.revision,
                parentId: editingCollection.parentId,
                name,
                description,
                auth,
                headers,
                sortOrder: editingCollection.sortOrder,
              });
              setWorkspace((prev) => ({
                ...prev,
                collections: prev.collections.map((c) => (c.id === saved.id ? saved : c)),
              }));
              setEditingCollection(null);
              notify("集合设置已保存");
            } catch (e) {
              notify(`保存集合失败：${errText(e)}`);
            }
          }}
        />
      )}

      {codeModalOpen && (
        <CodeGeneratorModal
          request={activeTab.request}
          envMap={envMap}
          onClose={() => setCodeModalOpen(false)}
          notify={notify}
        />
      )}

      {importModalOpen && (
        <ImportModal
          onClose={() => setImportModalOpen(false)}
          onImportCurl={(req) => {
            const next = makeTab(req);
            setTabs((prev) => [...prev, next]);
            setActiveTabId(next.tabId);
            setImportModalOpen(false);
            notify("已导入 cURL 请求");
          }}
          onImportCollections={(payload, format) =>
            void handleImportCollections(payload, format)
          }
        />
      )}
    </div>
  );
}

function TestsAndExtractsEditor({
  tests,
  extracts,
  onChangeTests,
  onChangeExtracts,
}: {
  tests: HttpAssertionRule[];
  extracts: HttpExtractRule[];
  onChangeTests: (next: HttpAssertionRule[]) => void;
  onChangeExtracts: (next: HttpExtractRule[]) => void;
}) {
  return (
    <div className="hc-tests-editor">
      <div className="hc-kv-toolbar">
        <span className="hc-kv-count">响应断言（{tests.length}）</span>
        <button
          type="button"
          onClick={() =>
            onChangeTests([
              ...tests,
              {
                id: makeHttpId("ar"),
                source: "status",
                property: "",
                operator: "is_2xx",
                expected: "",
                enabled: true,
              },
            ])
          }
        >
          <Plus size={12} aria-hidden="true" />
          添加断言
        </button>
      </div>
      {tests.map((rule) => (
        <div key={rule.id} className="hc-rule-row">
          <input
            type="checkbox"
            checked={rule.enabled}
            onChange={(e) =>
              onChangeTests(
                tests.map((r) => (r.id === rule.id ? { ...r, enabled: e.target.checked } : r)),
              )
            }
          />
          <select
            value={rule.source}
            onChange={(e) =>
              onChangeTests(
                tests.map((r) =>
                  r.id === rule.id ? { ...r, source: e.target.value as HttpAssertionSource } : r,
                ),
              )
            }
          >
            <option value="status">状态码</option>
            <option value="duration">耗时(ms)</option>
            <option value="header">响应头</option>
            <option value="json_path">JSONPath</option>
            <option value="body">响应正文</option>
          </select>
          <input
            type="text"
            value={rule.property}
            placeholder={
              rule.source === "json_path"
                ? "$.data.id"
                : rule.source === "header"
                  ? "Content-Type"
                  : "（无需填写）"
            }
            disabled={rule.source === "status" || rule.source === "duration" || rule.source === "body"}
            onChange={(e) =>
              onChangeTests(
                tests.map((r) => (r.id === rule.id ? { ...r, property: e.target.value } : r)),
              )
            }
          />
          <select
            value={rule.operator}
            onChange={(e) =>
              onChangeTests(
                tests.map((r) =>
                  r.id === rule.id ? { ...r, operator: e.target.value as HttpAssertionOperator } : r,
                ),
              )
            }
          >
            <option value="is_2xx">属于 2xx</option>
            <option value="eq">等于</option>
            <option value="neq">不等于</option>
            <option value="contains">包含</option>
            <option value="exists">存在</option>
            <option value="gt">大于</option>
            <option value="lt">小于</option>
          </select>
          <input
            type="text"
            value={rule.expected}
            disabled={rule.operator === "is_2xx" || rule.operator === "exists"}
            placeholder="期望值"
            onChange={(e) =>
              onChangeTests(
                tests.map((r) => (r.id === rule.id ? { ...r, expected: e.target.value } : r)),
              )
            }
          />
          <button
            type="button"
            className="icon-button"
            onClick={() => onChangeTests(tests.filter((r) => r.id !== rule.id))}
          >
            <Trash2 size={12} />
          </button>
        </div>
      ))}

      <div className="hc-kv-toolbar" style={{ marginTop: 12 }}>
        <span className="hc-kv-count">响应变量提取到当前环境（{extracts.length}）</span>
        <button
          type="button"
          onClick={() =>
            onChangeExtracts([
              ...extracts,
              {
                id: makeHttpId("ex"),
                source: "json_path",
                property: "$.data.token",
                targetVar: "token",
                enabled: true,
              },
            ])
          }
        >
          <Plus size={12} aria-hidden="true" />
          添加提取
        </button>
      </div>
      {extracts.map((rule) => (
        <div key={rule.id} className="hc-rule-row is-extract">
          <input
            type="checkbox"
            checked={rule.enabled}
            onChange={(e) =>
              onChangeExtracts(
                extracts.map((r) => (r.id === rule.id ? { ...r, enabled: e.target.checked } : r)),
              )
            }
          />
          <select
            value={rule.source}
            onChange={(e) =>
              onChangeExtracts(
                extracts.map((r) =>
                  r.id === rule.id
                    ? { ...r, source: e.target.value === "header" ? "header" : "json_path" }
                    : r,
                ),
              )
            }
          >
            <option value="json_path">JSONPath</option>
            <option value="header">响应头</option>
          </select>
          <input
            type="text"
            value={rule.property}
            placeholder="$.data.token"
            onChange={(e) =>
              onChangeExtracts(
                extracts.map((r) => (r.id === rule.id ? { ...r, property: e.target.value } : r)),
              )
            }
          />
          <span className="hc-rule-arrow">→</span>
          <input
            type="text"
            value={rule.targetVar}
            placeholder="环境变量名"
            onChange={(e) =>
              onChangeExtracts(
                extracts.map((r) => (r.id === rule.id ? { ...r, targetVar: e.target.value } : r)),
              )
            }
          />
          <button
            type="button"
            className="icon-button"
            onClick={() => onChangeExtracts(extracts.filter((r) => r.id !== rule.id))}
          >
            <Trash2 size={12} />
          </button>
        </div>
      ))}
    </div>
  );
}
