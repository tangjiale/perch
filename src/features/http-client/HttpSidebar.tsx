import { useMemo, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  Eye,
  EyeOff,
  Folder,
  FolderPlus,
  History,
  Layers,
  Lock,
  Plus,
  Search,
  Settings2,
  Star,
  Trash2,
} from "lucide-react";
import {
  exportHoppscotchCollection,
  makeHttpId,
  methodBadgeTone,
  statusBadgeTone,
  type HttpCollection,
  type HttpEnvVariable,
  type HttpEnvironment,
  type HttpHistoryItem,
  type HttpSavedRequest,
} from "../../lib/http-client";

export type SidebarTab = "collections" | "environments" | "history";

interface HttpSidebarProps {
  collections: HttpCollection[];
  requests: HttpSavedRequest[];
  environments: HttpEnvironment[];
  history: HttpHistoryItem[];
  activeEnvId: string | null;
  onSelectEnv: (envId: string | null) => void;
  onOpenRequest: (req: HttpSavedRequest) => void;
  onOpenHistory: (item: HttpHistoryItem) => void;
  onNewRequestInCollection: (collectionId: string) => void;
  onCreateCollection: (parentId: string | null) => void;
  onEditCollection: (col: HttpCollection) => void;
  onDeleteCollection: (col: HttpCollection) => void;
  onDeleteRequest: (req: HttpSavedRequest) => void;
  onDuplicateRequest: (req: HttpSavedRequest) => void;
  onSaveEnvironment: (env: HttpEnvironment, nextVars?: HttpEnvVariable[], nextName?: string) => void;
  onCreateEnvironment: () => void;
  onDeleteEnvironment: (env: HttpEnvironment) => void;
  onToggleHistoryStar: (id: string) => void;
  onDeleteHistory: (id: string) => void;
  onClearHistory: (includeStarred: boolean) => void;
  notify: (text: string) => void;
}

export default function HttpSidebar({
  collections,
  requests,
  environments,
  history,
  activeEnvId,
  onSelectEnv,
  onOpenRequest,
  onOpenHistory,
  onNewRequestInCollection,
  onCreateCollection,
  onEditCollection,
  onDeleteCollection,
  onDeleteRequest,
  onDuplicateRequest,
  onSaveEnvironment,
  onCreateEnvironment,
  onDeleteEnvironment,
  onToggleHistoryStar,
  onDeleteHistory,
  onClearHistory,
  notify,
}: HttpSidebarProps) {
  const [tab, setTab] = useState<SidebarTab>("collections");
  const [search, setSearch] = useState("");
  const [onlyStarred, setOnlyStarred] = useState(false);
  const [expanded, setExpanded] = useState<Record<string, boolean>>({});
  const [editingEnvId, setEditingEnvId] = useState<string | null>(null);
  const [revealSecretIds, setRevealSecretIds] = useState<Record<string, boolean>>({});

  const query = search.trim().toLowerCase();

  const toggleExpand = (id: string) => {
    setExpanded((prev) => ({ ...prev, [id]: !(prev[id] ?? true) }));
  };

  const handleExportCollection = async (col: HttpCollection) => {
    try {
      const json = JSON.stringify(
        exportHoppscotchCollection(col.id, collections, requests),
        null,
        2,
      );
      await navigator.clipboard.writeText(json);
      notify(`已复制集合「${col.name}」的 Hoppscotch JSON（已脱敏）`);
    } catch (e) {
      notify(`导出失败：${e instanceof Error ? e.message : String(e)}`);
    }
  };

  const renderCollectionNode = (col: HttpCollection, depth: number) => {
    const childCols = collections.filter((c) => c.parentId === col.id);
    const childReqs = requests.filter((r) => {
      if (r.collectionId !== col.id) return false;
      if (!query) return true;
      return (
        r.name.toLowerCase().includes(query) ||
        r.url.toLowerCase().includes(query) ||
        r.method.toLowerCase().includes(query)
      );
    });
    const matchesSelf = !query || col.name.toLowerCase().includes(query);
    if (!matchesSelf && childReqs.length === 0 && childCols.length === 0) {
      return null;
    }
    const isOpen = query ? true : (expanded[col.id] ?? true);

    return (
      <div key={col.id} className="hc-tree-node">
        <div
          className="hc-tree-folder"
          style={{ paddingLeft: 8 + depth * 12 }}
          onClick={() => toggleExpand(col.id)}
        >
          <span className="hc-tree-chevron">
            {isOpen ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
          </span>
          <Folder size={13} className="hc-folder-icon" aria-hidden="true" />
          <span className="hc-tree-name" title={col.name}>
            {col.name}
          </span>
          <div className="hc-tree-actions" onClick={(e) => e.stopPropagation()}>
            <button
              type="button"
              className="icon-button"
              title="在此新建请求"
              onClick={() => onNewRequestInCollection(col.id)}
            >
              <Plus size={12} />
            </button>
            <button
              type="button"
              className="icon-button"
              title="新建子文件夹"
              onClick={() => onCreateCollection(col.id)}
            >
              <FolderPlus size={12} />
            </button>
            <button
              type="button"
              className="icon-button"
              title="集合认证与公共头"
              onClick={() => onEditCollection(col)}
            >
              <Settings2 size={12} />
            </button>
            <button
              type="button"
              className="icon-button"
              title="复制导出 Hoppscotch JSON"
              onClick={() => void handleExportCollection(col)}
            >
              <Download size={12} />
            </button>
            <button
              type="button"
              className="icon-button"
              title="删除集合"
              onClick={() => onDeleteCollection(col)}
            >
              <Trash2 size={12} />
            </button>
          </div>
        </div>

        {isOpen && (
          <div className="hc-tree-children">
            {childCols.map((sub) => renderCollectionNode(sub, depth + 1))}
            {childReqs.map((req) => (
              <div
                key={req.id}
                className="hc-tree-req"
                style={{ paddingLeft: 26 + depth * 12 }}
                onClick={() => onOpenRequest(req)}
              >
                <span className={`hc-method-tag is-${methodBadgeTone(req.method)}`}>
                  {req.method}
                </span>
                <span className="hc-tree-name" title={`${req.name}\n${req.url}`}>
                  {req.name}
                </span>
                <div className="hc-tree-actions" onClick={(e) => e.stopPropagation()}>
                  <button
                    type="button"
                    className="icon-button"
                    title="复制请求"
                    onClick={() => onDuplicateRequest(req)}
                  >
                    <Copy size={12} />
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    title="删除请求"
                    onClick={() => onDeleteRequest(req)}
                  >
                    <Trash2 size={12} />
                  </button>
                </div>
              </div>
            ))}
          </div>
        )}
      </div>
    );
  };

  const rootCollections = useMemo(
    () => collections.filter((c) => !c.parentId),
    [collections],
  );
  const rootRequests = useMemo(
    () =>
      requests.filter((r) => {
        if (r.collectionId) return false;
        if (!query) return true;
        return r.name.toLowerCase().includes(query) || r.url.toLowerCase().includes(query);
      }),
    [query, requests],
  );

  const filteredHistory = useMemo(
    () =>
      history.filter((item) => {
        if (onlyStarred && !item.starred) return false;
        if (!query) return true;
        return (
          item.url.toLowerCase().includes(query) ||
          item.method.toLowerCase().includes(query)
        );
      }),
    [history, onlyStarred, query],
  );

  const currentEditEnv =
    environments.find((e) => e.id === editingEnvId) ??
    environments.find((e) => e.id === activeEnvId) ??
    environments[0] ??
    null;

  return (
    <aside className="hc-sidebar">
      <div className="hc-sidebar-tabs" role="tablist">
        <button
          type="button"
          role="tab"
          aria-selected={tab === "collections"}
          className={tab === "collections" ? "is-active" : undefined}
          onClick={() => setTab("collections")}
        >
          <Folder size={13} aria-hidden="true" />
          集合
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "environments"}
          className={tab === "environments" ? "is-active" : undefined}
          onClick={() => setTab("environments")}
        >
          <Layers size={13} aria-hidden="true" />
          环境
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "history"}
          className={tab === "history" ? "is-active" : undefined}
          onClick={() => setTab("history")}
        >
          <History size={13} aria-hidden="true" />
          历史
        </button>
      </div>

      {tab === "collections" && (
        <div className="hc-sidebar-panel">
          <div className="hc-sidebar-bar">
            <div className="hc-search-box">
              <Search size={12} aria-hidden="true" />
              <input
                type="text"
                value={search}
                placeholder="筛选集合或请求…"
                onChange={(e) => setSearch(e.target.value)}
              />
            </div>
            <button
              type="button"
              className="icon-button"
              title="新建集合"
              onClick={() => onCreateCollection(null)}
            >
              <FolderPlus size={14} />
            </button>
          </div>
          <div className="hc-sidebar-scroll">
            {rootCollections.map((c) => renderCollectionNode(c, 0))}
            {rootRequests.map((req) => (
              <div
                key={req.id}
                className="hc-tree-req"
                style={{ paddingLeft: 10 }}
                onClick={() => onOpenRequest(req)}
              >
                <span className={`hc-method-tag is-${methodBadgeTone(req.method)}`}>
                  {req.method}
                </span>
                <span className="hc-tree-name" title={`${req.name}\n${req.url}`}>
                  {req.name}
                </span>
                <div className="hc-tree-actions" onClick={(e) => e.stopPropagation()}>
                  <button
                    type="button"
                    className="icon-button"
                    title="删除请求"
                    onClick={() => onDeleteRequest(req)}
                  >
                    <Trash2 size={12} />
                  </button>
                </div>
              </div>
            ))}
            {rootCollections.length === 0 && rootRequests.length === 0 && (
              <div className="hc-sidebar-empty">
                <p>暂无集合</p>
                <button type="button" onClick={() => onCreateCollection(null)}>
                  <Plus size={12} aria-hidden="true" />
                  新建集合
                </button>
              </div>
            )}
          </div>
        </div>
      )}

      {tab === "environments" && (
        <div className="hc-sidebar-panel">
          <div className="hc-sidebar-bar">
            <span className="hc-sidebar-subtitle">环境列表（变量用 {"<<key>>"}）</span>
            <button
              type="button"
              className="icon-button"
              title="新建环境"
              onClick={onCreateEnvironment}
            >
              <Plus size={14} />
            </button>
          </div>
          <div className="hc-env-list">
            {environments.map((env) => {
              const selected = currentEditEnv?.id === env.id;
              const active = env.isGlobal ? false : activeEnvId === env.id;
              return (
                <div
                  key={env.id}
                  className={`hc-env-item${selected ? " is-selected" : ""}`}
                  onClick={() => {
                    setEditingEnvId(env.id);
                    if (!env.isGlobal) onSelectEnv(env.id);
                  }}
                >
                  <span className="hc-env-name">
                    {env.name}
                    {env.isGlobal && <span className="hc-pill-muted">全局</span>}
                    {active && <span className="hc-pill-active">启用</span>}
                  </span>
                  {!env.isGlobal && (
                    <button
                      type="button"
                      className="icon-button"
                      title="删除环境"
                      onClick={(e) => {
                        e.stopPropagation();
                        onDeleteEnvironment(env);
                      }}
                    >
                      <Trash2 size={12} />
                    </button>
                  )}
                </div>
              );
            })}
          </div>

          {currentEditEnv && (
            <EnvVariableEditor
              env={currentEditEnv}
              revealSecretIds={revealSecretIds}
              onToggleReveal={(id) =>
                setRevealSecretIds((prev) => ({ ...prev, [id]: !prev[id] }))
              }
              onSave={(nextVars, nextName) =>
                onSaveEnvironment(currentEditEnv, nextVars, nextName)
              }
            />
          )}
        </div>
      )}

      {tab === "history" && (
        <div className="hc-sidebar-panel">
          <div className="hc-sidebar-bar">
            <div className="hc-search-box">
              <Search size={12} aria-hidden="true" />
              <input
                type="text"
                value={search}
                placeholder="筛选历史…"
                onChange={(e) => setSearch(e.target.value)}
              />
            </div>
            <button
              type="button"
              className={`icon-button${onlyStarred ? " is-starred" : ""}`}
              title={onlyStarred ? "显示全部" : "仅看星标"}
              onClick={() => setOnlyStarred((v) => !v)}
            >
              <Star size={13} fill={onlyStarred ? "currentColor" : "none"} />
            </button>
            <button
              type="button"
              className="icon-button"
              title="清空非星标历史"
              onClick={() => onClearHistory(false)}
            >
              <Trash2 size={13} />
            </button>
          </div>
          <div className="hc-sidebar-scroll">
            {filteredHistory.map((item) => (
              <div
                key={item.id}
                className="hc-history-item"
                onClick={() => onOpenHistory(item)}
              >
                <div className="hc-history-top">
                  <span className={`hc-method-tag is-${methodBadgeTone(item.method)}`}>
                    {item.method}
                  </span>
                  {item.status != null && (
                    <span className={`hc-status-dot is-${statusBadgeTone(item.status)}`}>
                      {item.status}
                    </span>
                  )}
                  <span className="hc-history-ms">{item.durationMs}ms</span>
                  <div className="hc-tree-actions" onClick={(e) => e.stopPropagation()}>
                    <button
                      type="button"
                      className={`icon-button${item.starred ? " is-starred" : ""}`}
                      title={item.starred ? "取消星标" : "星标"}
                      onClick={() => onToggleHistoryStar(item.id)}
                    >
                      <Star size={11} fill={item.starred ? "currentColor" : "none"} />
                    </button>
                    <button
                      type="button"
                      className="icon-button"
                      title="删除"
                      onClick={() => onDeleteHistory(item.id)}
                    >
                      <Trash2 size={11} />
                    </button>
                  </div>
                </div>
                <div className="hc-history-url" title={item.url}>
                  {item.url}
                </div>
              </div>
            ))}
            {filteredHistory.length === 0 && (
              <div className="hc-sidebar-empty">
                <p>暂无请求历史</p>
              </div>
            )}
          </div>
        </div>
      )}
    </aside>
  );
}

function EnvVariableEditor({
  env,
  revealSecretIds,
  onToggleReveal,
  onSave,
}: {
  env: HttpEnvironment;
  revealSecretIds: Record<string, boolean>;
  onToggleReveal: (id: string) => void;
  onSave: (vars: HttpEnvVariable[], name: string) => void;
}) {
  const [name, setName] = useState(env.name);
  const [vars, setVars] = useState<HttpEnvVariable[]>(env.variables);
  const [dirty, setDirty] = useState(false);

  // 当切换编辑环境或后端刷新后同步
  const keySig = `${env.id}:${env.revision}`;
  const [lastSig, setLastSig] = useState(keySig);
  if (lastSig !== keySig) {
    setLastSig(keySig);
    setName(env.name);
    setVars(env.variables);
    setDirty(false);
  }

  const updateVar = (id: string, patch: Partial<HttpEnvVariable>) => {
    setDirty(true);
    setVars((prev) =>
      prev.map((v) => {
        if (v.id !== id) return v;
        const next = { ...v, ...patch };
        if (patch.value !== undefined && next.secret && patch.value.length > 0) {
          next.keepSecret = false;
        }
        return next;
      }),
    );
  };

  return (
    <div className="hc-env-editor">
      <div className="hc-env-editor-head">
        <input
          type="text"
          value={name}
          disabled={env.isGlobal}
          onChange={(e) => {
            setName(e.target.value);
            setDirty(true);
          }}
        />
        <button
          type="button"
          className="primary"
          disabled={!dirty}
          onClick={() => onSave(vars, name)}
        >
          保存
        </button>
      </div>
      <div className="hc-env-vars-scroll">
        {vars.map((v) => (
          <div key={v.id} className="hc-env-var-row">
            <input
              type="checkbox"
              checked={v.enabled}
              onChange={(e) => updateVar(v.id, { enabled: e.target.checked })}
            />
            <input
              type="text"
              value={v.key}
              placeholder="变量名"
              spellCheck={false}
              onChange={(e) => updateVar(v.id, { key: e.target.value })}
            />
            <input
              type={v.secret && !revealSecretIds[v.id] ? "password" : "text"}
              value={v.value}
              placeholder={
                v.secret && v.hasSecret ? "已加密保存（留空保留）" : "变量值"
              }
              spellCheck={false}
              onChange={(e) => updateVar(v.id, { value: e.target.value })}
            />
            <button
              type="button"
              className={`icon-button${v.secret ? " is-active-secret" : ""}`}
              title={v.secret ? "敏感变量（AES-256-GCM 加密）" : "设为敏感变量"}
              onClick={() => updateVar(v.id, { secret: !v.secret })}
            >
              <Lock size={11} />
            </button>
            {v.secret && (
              <button
                type="button"
                className="icon-button"
                title="显示/隐藏输入"
                onClick={() => onToggleReveal(v.id)}
              >
                {revealSecretIds[v.id] ? <EyeOff size={11} /> : <Eye size={11} />}
              </button>
            )}
            <button
              type="button"
              className="icon-button"
              title="删除变量"
              onClick={() => {
                setDirty(true);
                setVars((prev) => prev.filter((x) => x.id !== v.id));
              }}
            >
              <Trash2 size={11} />
            </button>
          </div>
        ))}
      </div>
      <button
        type="button"
        className="hc-env-add-btn"
        onClick={() => {
          setDirty(true);
          setVars((prev) => [
            ...prev,
            {
              id: makeHttpId("ev"),
              key: "",
              value: "",
              secret: false,
              enabled: true,
              hasSecret: false,
              keepSecret: false,
            },
          ]);
        }}
      >
        <Plus size={12} aria-hidden="true" />
        添加变量
      </button>
    </div>
  );
}
