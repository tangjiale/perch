import { useEffect, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  Plus,
  Pencil,
  Trash2,
  Plug,
  Terminal,
  Globe,
  ShieldCheck,
  RefreshCw,
  Play,
  Square,
  Copy,
  Check,
  Eye,
  EyeOff,
  RotateCcw,
  Download,
  Sparkles,
  BookOpen,
} from "lucide-react";
import { command, native } from "../lib/api";
import Modal from "../components/Modal";
import GlassSelect from "../components/GlassSelect";
import {
  buildMcpPreviewSnippet,
  PERCH_MCP_TOOLS,
  type McpClientId,
  type McpServerStatus,
  type McpSnippetTarget,
} from "../lib/mcp-server-snippets";
import "./mcp-settings.css";

interface McpConnection {
  id: string;
  revision?: number;
  name: string;
  transport: "stdio" | "streamable-http";
  url: string;
  command: string;
  args: string[];
  enabled: boolean;
  hasSecrets?: boolean;
}

const PREVIEW_STATUS: McpServerStatus = {
  running: false,
  port: 19480,
  activePort: null,
  endpoint: "http://127.0.0.1:19480/mcp",
  autoStart: false,
  requireAuth: true,
  hasToken: false,
  tokenPreview: null,
  startedAt: null,
  lastError: null,
  clients: [
    { id: "claude_code", name: "Claude Code", path: "~/.claude.json", detected: false, status: "not_installed" },
    { id: "codex", name: "Codex CLI", path: "~/.codex/config.toml", detected: false, status: "not_installed" },
    { id: "cursor", name: "Cursor", path: "~/.cursor/mcp.json", detected: false, status: "not_installed" },
    { id: "antigravity", name: "Antigravity", path: "~/.gemini/config/mcp_config.json", detected: false, status: "not_installed" },
  ],
};

const SNIPPET_TABS: { id: McpSnippetTarget; label: string }[] = [
  { id: "claude_code", label: "Claude Code" },
  { id: "codex", label: "Codex CLI" },
  { id: "cursor", label: "Cursor" },
  { id: "antigravity", label: "Antigravity" },
  { id: "generic_json", label: "通用 JSON" },
  { id: "stdio_bridge", label: "STDIO 桥接" },
];

const INSTALL_STATUS_LABEL = {
  installed: "已安装",
  outdated: "配置需更新",
  not_installed: "未安装",
} as const;

export default function McpSettings({
  notify,
  workspaceKey,
}: {
  notify: (message: string) => void;
  workspaceKey: string;
}) {
  const [view, setView] = useState<"server" | "connections">("server");

  // Built-in local MCP server state
  const {
    data: serverStatus = PREVIEW_STATUS,
    error: serverLoadError,
    refetch: refetchServer,
  } = useQuery({
    queryKey: ["mcp-server-status", workspaceKey],
    queryFn: () =>
      native
        ? command<McpServerStatus>("mcp_server_status")
        : Promise.resolve(PREVIEW_STATUS),
    refetchInterval: (query) => (query.state.data?.running ? 8000 : false),
  });

  const [portInput, setPortInput] = useState("19480");
  const [autoStart, setAutoStart] = useState(false);
  const [requireAuth, setRequireAuth] = useState(true);
  const [serverBusy, setServerBusy] = useState<string | null>(null);
  const [serverError, setServerError] = useState("");
  const [revealedToken, setRevealedToken] = useState<string | null>(null);
  const [snippetTab, setSnippetTab] = useState<McpSnippetTarget>("claude_code");
  const [copiedKey, setCopiedKey] = useState<string | null>(null);

  useEffect(() => {
    setPortInput(String(serverStatus.port));
    setAutoStart(serverStatus.autoStart);
    setRequireAuth(serverStatus.requireAuth);
  }, [serverStatus.port, serverStatus.autoStart, serverStatus.requireAuth]);

  useEffect(() => {
    setRevealedToken(null);
  }, [workspaceKey]);

  const markCopied = (key: string, message: string) => {
    setCopiedKey(key);
    notify(message);
    window.setTimeout(() => {
      setCopiedKey((current) => (current === key ? null : current));
    }, 1800);
  };

  async function runServerAction(label: string, fn: () => Promise<McpServerStatus>, successMessage?: string) {
    if (!native) {
      notify("浏览器预览模式下无法操作本地 MCP 服务，请在栖点桌面端中使用");
      return;
    }
    setServerBusy(label);
    setServerError("");
    try {
      await fn();
      await refetchServer();
      if (successMessage) notify(successMessage);
    } catch (reason) {
      setServerError((reason as Error).message);
    } finally {
      setServerBusy(null);
    }
  }

  async function copySnippet(target: McpSnippetTarget | "endpoint" | "token", feedbackKey: string, label: string) {
    setServerError("");
    try {
      if (native) {
        await command("mcp_server_copy_snippet", { target });
      } else {
        const text =
          target === "endpoint"
            ? serverStatus.endpoint
            : target === "token"
              ? revealedToken || "<PERCH_MCP_TOKEN>"
              : buildMcpPreviewSnippet(target, serverStatus.endpoint, serverStatus.requireAuth, revealedToken);
        await navigator.clipboard.writeText(text);
      }
      markCopied(feedbackKey, `已复制${label}`);
    } catch (reason) {
      setServerError((reason as Error).message || "复制失败，请手动选中复制");
    }
  }

  async function saveServerConfig(event: React.FormEvent) {
    event.preventDefault();
    const parsedPort = Number(portInput.trim());
    if (!Number.isInteger(parsedPort) || parsedPort < 1024 || parsedPort > 65535) {
      setServerError("监听端口需为 1024–65535 之间的整数");
      return;
    }
    await runServerAction(
      "config",
      () =>
        command<McpServerStatus>("mcp_server_save_config", {
          port: parsedPort,
          autoStart,
          requireAuth,
        }),
      serverStatus.running && parsedPort !== serverStatus.activePort
        ? `已保存配置并重启服务至端口 ${parsedPort}`
        : "MCP 服务配置已保存",
    );
  }

  async function toggleRevealToken() {
    if (revealedToken) {
      setRevealedToken(null);
      return;
    }
    if (!native) {
      notify("浏览器预览模式下无本机加密凭据");
      return;
    }
    setServerBusy("reveal");
    setServerError("");
    try {
      const value = await command<string>("mcp_server_reveal_token");
      setRevealedToken(value);
      await refetchServer();
    } catch (reason) {
      setServerError((reason as Error).message);
    } finally {
      setServerBusy(null);
    }
  }

  async function installClient(client: McpClientId, name: string) {
    if (!native) {
      notify("浏览器预览模式下无法写入本机客户端配置");
      return;
    }
    setServerBusy(`install:${client}`);
    setServerError("");
    try {
      const res = await command<{ message: string }>("mcp_server_quick_install", { client });
      await refetchServer();
      notify(res.message || `已安装到 ${name}`);
    } catch (reason) {
      setServerError((reason as Error).message);
    } finally {
      setServerBusy(null);
    }
  }

  async function uninstallClient(client: McpClientId, name: string) {
    if (!native) {
      notify("浏览器预览模式下无法修改本机客户端配置");
      return;
    }
    setServerBusy(`uninstall:${client}`);
    setServerError("");
    try {
      const res = await command<{ message: string }>("mcp_server_quick_uninstall", { client });
      await refetchServer();
      notify(res.message || `已从 ${name} 移除配置`);
    } catch (reason) {
      setServerError((reason as Error).message);
    } finally {
      setServerBusy(null);
    }
  }

  const previewSnippet = buildMcpPreviewSnippet(
    snippetTab,
    serverStatus.endpoint,
    serverStatus.requireAuth,
    revealedToken,
  );

  // External MCP connections state (kept intact)
  const {
    data: connections = [],
    error: loadError,
    isPending,
    refetch,
  } = useQuery({
    queryKey: ["mcp", workspaceKey],
    queryFn: () =>
      native ? command<McpConnection[]>("mcp_list") : Promise.resolve([]),
  });
  const [draft, setDraft] = useState<McpConnection | null>(null);
  const [args, setArgs] = useState("");
  const [secret, setSecret] = useState("");
  const [replaceSecret, setReplaceSecret] = useState(false);
  const [remove, setRemove] = useState<McpConnection | null>(null);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  function edit(value: McpConnection) {
    setDraft(value);
    setArgs(value.args.join("\n"));
    setSecret("");
    setReplaceSecret(false);
    setError("");
  }

  async function save(event: React.FormEvent) {
    event.preventDefault();
    if (!draft || busy) return;
    setBusy(true);
    setError("");
    try {
      let secretJson: string | null = null;
      if (replaceSecret || secret.trim()) {
        if (secret.trim()) {
          const parsed: unknown = JSON.parse(secret);
          if (
            !parsed ||
            typeof parsed !== "object" ||
            Array.isArray(parsed) ||
            Object.values(parsed).some((value) => typeof value !== "string")
          )
            throw Error("请输入名称和值均为字符串的 JSON 对象");
          secretJson = JSON.stringify({
            [draft.transport === "stdio" ? "env" : "headers"]: parsed,
          });
        } else secretJson = "";
      }
      await command("mcp_save", {
        value: {
          ...draft,
          name: draft.name.trim(),
          args: args.split("\n").filter((line) => line.length > 0),
        },
        secretJson,
      });
      await refetch();
      setDraft(null);
      setSecret("");
      notify("MCP 配置已保存");
    } catch (reason) {
      setError((reason as Error).message);
    } finally {
      setBusy(false);
    }
  }

  return (
    <>
      <div className="mcp-view-bar">
        <div className="segmented" role="tablist" aria-label="MCP 功能切换">
          <button
            type="button"
            role="tab"
            aria-selected={view === "server"}
            className={view === "server" ? "active" : ""}
            onClick={() => setView("server")}
          >
            栖点 MCP 服务
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={view === "connections"}
            className={view === "connections" ? "active" : ""}
            onClick={() => setView("connections")}
          >
            外部 MCP 连接
          </button>
        </div>
        {view === "connections" && (
          <button
            className="primary"
            onClick={() =>
              edit({
                id: crypto.randomUUID(),
                name: "",
                transport: "streamable-http",
                url: "",
                command: "",
                args: [],
                enabled: true,
              })
            }
          >
            <Plus size={16} />
            添加连接
          </button>
        )}
      </div>

      {view === "server" ? (
        <div className="mcp-stack">
          {!native && (
            <div className="mcp-preview-banner">
              当前为浏览器预览模式，仅展示服务说明与配置模板；启停服务、生成令牌及快捷安装请在栖点桌面端中操作。
            </div>
          )}

          {(serverError || serverLoadError || serverStatus.lastError) && (
            <div className="error-panel" role="alert">
              {serverError || serverLoadError?.message || serverStatus.lastError}
            </div>
          )}

          {/* 1. 服务介绍与启停控制 */}
          <section className="mcp-card" aria-labelledby="perch-mcp-title">
            <div className="mcp-hero-header">
              <div>
                <div className="mcp-hero-title">
                  <h2 id="perch-mcp-title">栖点本地 MCP 服务</h2>
                  <span
                    className={`mcp-status-pill ${serverStatus.running ? "running" : ""}`}
                    role="status"
                  >
                    <span className="mcp-status-dot" aria-hidden="true" />
                    {serverStatus.running
                      ? `运行中 · 端口 ${serverStatus.activePort ?? serverStatus.port}`
                      : "已停止"}
                  </span>
                </div>
                <p className="mcp-hero-desc">
                  基于标准 Model Context Protocol（Streamable HTTP）将栖点的禅道 BUG 查询、解决与指派能力封装为本地工具，仅监听本机回环地址
                  <code> 127.0.0.1</code>。所有写入仍完整经过栖点的远端基线校验、乐观锁与单事务落库保护，不自动重放未知结果写请求。
                </p>
              </div>
              <div className="mcp-hero-actions">
                {serverStatus.running ? (
                  <button
                    type="button"
                    disabled={!!serverBusy}
                    onClick={() =>
                      void runServerAction(
                        "stop",
                        () => command<McpServerStatus>("mcp_server_stop"),
                        "栖点 MCP 服务已停止",
                      )
                    }
                  >
                    <Square size={13} className="mcp-icon-stop" fill="currentColor" aria-hidden="true" />
                    {serverBusy === "stop" ? "正在停止…" : "停止服务"}
                  </button>
                ) : (
                  <button
                    type="button"
                    className="primary"
                    disabled={!!serverBusy}
                    onClick={() =>
                      void runServerAction(
                        "start",
                        () => command<McpServerStatus>("mcp_server_start"),
                        "栖点 MCP 服务已启动",
                      )
                    }
                  >
                    <Play size={13} className="mcp-icon-start" fill="currentColor" aria-hidden="true" />
                    {serverBusy === "start" ? "正在启动…" : "启动服务"}
                  </button>
                )}
              </div>
            </div>

            <div className="mcp-meta-grid">
              <div className="mcp-field-box">
                <span className="mcp-field-label">Streamable HTTP 端点地址</span>
                <div className="mcp-field-row">
                  <code className="mcp-mono-value" title={serverStatus.endpoint}>
                    {serverStatus.endpoint}
                  </code>
                  <button
                    type="button"
                    className="mcp-inline-btn"
                    onClick={() => void copySnippet("endpoint", "endpoint", "服务地址")}
                  >
                    {copiedKey === "endpoint" ? <Check size={13} /> : <Copy size={13} />}
                    {copiedKey === "endpoint" ? "已复制" : "复制"}
                  </button>
                </div>
              </div>

              <div className="mcp-field-box">
                <span className="mcp-field-label">
                  访问令牌（Bearer Token · 本地 AES-256-GCM 加密保存）
                </span>
                <div className="mcp-field-row">
                  <code className="mcp-mono-value">
                    {revealedToken
                      ? revealedToken
                      : serverStatus.tokenPreview || (serverStatus.requireAuth ? "启动或复制时自动生成" : "当前未启用鉴权")}
                  </code>
                  <button
                    type="button"
                    className="icon-button"
                    title={revealedToken ? "隐藏令牌" : "查看令牌"}
                    disabled={!!serverBusy}
                    onClick={() => void toggleRevealToken()}
                  >
                    {revealedToken ? <EyeOff size={14} /> : <Eye size={14} />}
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    title="复制令牌"
                    disabled={!!serverBusy}
                    onClick={() => void copySnippet("token", "token", "访问令牌")}
                  >
                    {copiedKey === "token" ? <Check size={14} /> : <Copy size={14} />}
                  </button>
                  <button
                    type="button"
                    className="icon-button"
                    title="重新生成令牌（旧配置需同步更新）"
                    disabled={!!serverBusy}
                    onClick={() => {
                      setRevealedToken(null);
                      void runServerAction(
                        "regen",
                        () => command<McpServerStatus>("mcp_server_regenerate_token"),
                        "已重置访问令牌，请重新安装或更新 Agent 配置",
                      );
                    }}
                  >
                    <RotateCcw size={14} />
                  </button>
                </div>
              </div>
            </div>

            <form className="mcp-config-row" onSubmit={saveServerConfig}>
              <label className="mcp-port-field">
                监听端口
                <input
                  type="number"
                  min={1024}
                  max={65535}
                  value={portInput}
                  disabled={!!serverBusy}
                  onChange={(e) => setPortInput(e.target.value)}
                />
              </label>
              <div className="mcp-checks-group">
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={autoStart}
                    disabled={!!serverBusy}
                    onChange={(e) => setAutoStart(e.target.checked)}
                  />
                  应用启动时自动开启
                </label>
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={requireAuth}
                    disabled={!!serverBusy}
                    onChange={(e) => setRequireAuth(e.target.checked)}
                  />
                  启用 Bearer 令牌认证（推荐）
                </label>
              </div>
              <button type="submit" disabled={!!serverBusy}>
                {serverBusy === "config" ? "正在保存…" : "保存配置"}
              </button>
            </form>
          </section>

          {/* 2. 快捷安装到 Agent 客户端 */}
          <section className="mcp-card" aria-labelledby="perch-mcp-install-title">
            <div className="mcp-section-head">
              <div>
                <h3 id="perch-mcp-install-title">快捷安装到 Agent 工具</h3>
                <p>自动将栖点 MCP 条目合并写入客户端配置，保留已有其他 MCP 服务与注释；更换端口或重置令牌后点击更新即可。</p>
              </div>
            </div>
            <div className="mcp-client-grid">
              {serverStatus.clients.map((client) => {
                const installing = serverBusy === `install:${client.id}`;
                const uninstalling = serverBusy === `uninstall:${client.id}`;
                return (
                  <div className="mcp-client-card" key={client.id}>
                    <div className="mcp-client-head">
                      <strong>{client.name}</strong>
                      <span className={`mcp-install-badge ${client.status}`}>
                        {INSTALL_STATUS_LABEL[client.status]}
                      </span>
                    </div>
                    <span className="mcp-client-path">{client.path}</span>
                    <div className="mcp-client-actions">
                      <button
                        type="button"
                        className="mcp-inline-btn primary"
                        disabled={!!serverBusy}
                        onClick={() => void installClient(client.id, client.name)}
                      >
                        <Download size={13} />
                        {installing
                          ? "正在写入…"
                          : client.status === "installed"
                            ? "重新写入"
                            : client.status === "outdated"
                              ? "更新配置"
                              : "快捷安装"}
                      </button>
                      {client.status !== "not_installed" && (
                        <button
                          type="button"
                          className="mcp-inline-btn"
                          disabled={!!serverBusy}
                          onClick={() => void uninstallClient(client.id, client.name)}
                        >
                          <Trash2 size={13} />
                          {uninstalling ? "正在移除…" : "移除"}
                        </button>
                      )}
                    </div>
                  </div>
                );
              })}
            </div>
          </section>

          {/* 3. 一键复制给 Agent 的命令与接入指令 */}
          <section className="mcp-card" aria-labelledby="perch-mcp-copy-title">
            <div className="mcp-section-head">
              <div>
                <h3 id="perch-mcp-copy-title">一键复制给 Agent 工具</h3>
                <p>预览区默认隐藏真实令牌；点击复制按钮时由本机直接写入含真实令牌的完整命令或指令。</p>
              </div>
              <button
                type="button"
                className="primary"
                onClick={() => void copySnippet("agent_prompt", "agent_prompt", "给 Agent 的接入指令")}
              >
                {copiedKey === "agent_prompt" ? <Check size={15} /> : <Sparkles size={15} />}
                {copiedKey === "agent_prompt" ? "已复制接入指令" : "一键复制给 Agent 的接入指令"}
              </button>
            </div>

            <div className="mcp-snippet-controls">
              <div className="segmented mcp-snippet-tabs" role="tablist" aria-label="客户端命令格式">
                {SNIPPET_TABS.map((item) => (
                  <button
                    key={item.id}
                    type="button"
                    role="tab"
                    aria-selected={snippetTab === item.id}
                    className={snippetTab === item.id ? "active" : ""}
                    onClick={() => setSnippetTab(item.id)}
                  >
                    {item.label}
                  </button>
                ))}
              </div>
              <button
                type="button"
                className="mcp-inline-btn"
                onClick={() =>
                  void copySnippet(
                    snippetTab,
                    `tab:${snippetTab}`,
                    `${SNIPPET_TABS.find((item) => item.id === snippetTab)?.label || "配置"}命令`,
                  )
                }
              >
                {copiedKey === `tab:${snippetTab}` ? <Check size={13} /> : <Copy size={13} />}
                {copiedKey === `tab:${snippetTab}` ? "已复制" : "一键复制"}
              </button>
            </div>

            <div className="mcp-code-wrap">
              <pre className="mcp-code-block">{previewSnippet}</pre>
            </div>
          </section>

          {/* 4. 工具文档与安装说明 */}
          <section className="mcp-card" aria-labelledby="perch-mcp-docs-title">
            <div className="mcp-section-head">
              <div>
                <h3 id="perch-mcp-docs-title">
                  <BookOpen size={15} style={{ verticalAlign: "-2px", marginRight: 6 }} />
                  MCP 工具文档与安装说明
                </h3>
                <p>展开任意工具查看参数定义与调用示例。</p>
              </div>
            </div>

            <div className="mcp-tool-list">
              {PERCH_MCP_TOOLS.map((tool, index) => (
                <details className="mcp-tool-item" key={tool.name} open={index < 2}>
                  <summary>
                    <code className="mcp-tool-name">{tool.name}</code>
                    <strong>{tool.title}</strong>
                    <span className={`mcp-tool-kind ${tool.category === "写入" ? "write" : ""}`}>
                      {tool.category}
                    </span>
                  </summary>
                  <div className="mcp-tool-body">
                    <p>{tool.summary}</p>
                    <table className="mcp-param-table">
                      <thead>
                        <tr>
                          <th>参数</th>
                          <th>类型</th>
                          <th>说明</th>
                        </tr>
                      </thead>
                      <tbody>
                        {tool.params.map((param) => (
                          <tr key={param.name}>
                            <td>
                              <code>{param.name}</code>
                              {param.required ? " *" : ""}
                            </td>
                            <td>
                              <code>{param.type}</code>
                              {param.defaultValue ? ` (默认 ${param.defaultValue})` : ""}
                            </td>
                            <td>{param.description}</td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                    <div className="mcp-code-wrap">
                      <pre className="mcp-code-block">{tool.example}</pre>
                    </div>
                  </div>
                </details>
              ))}
            </div>

            <div className="mcp-section-head" style={{ marginTop: 18 }}>
              <h3>安装与使用步骤</h3>
            </div>
            <ol className="mcp-guide-steps">
              <li>先在「设置 → 禅道连接」完成禅道登录或令牌配置，并在「BUG 修复」页面同步一次 BUG 列表。</li>
              <li>回到本页点击「启动服务」（可勾选「应用启动时自动开启」，关闭窗口到托盘时服务仍可响应）。</li>
              <li>在「快捷安装到 Agent 工具」点击对应客户端按钮，或点击「一键复制给 Agent 的接入指令」粘贴给你的 AI Agent 工具。</li>
              <li>重启或刷新 Agent 工具的 MCP 连接后，即可让其调用 <code>zentao_list_bugs</code> 查看待解决 BUG，或调用 <code>zentao_resolve_bug</code> / <code>zentao_assign_bug</code> 完成解决与指派。</li>
            </ol>
            <div className="mcp-guide-note">
              安全说明：服务仅绑定本机 <code>127.0.0.1</code> 并校验 <code>Host</code> / <code>Origin</code> 与 Bearer Token；更换端口或重置令牌后，已安装的客户端配置会标记为「配置需更新」。如果所用客户端仅支持 STDIO，可切换到上方「STDIO 桥接」模板使用 <code>npx -y mcp-remote</code> 转发。
            </div>
          </section>
        </div>
      ) : (
        <>
          {isPending && <p role="status">正在读取连接配置…</p>}
          {loadError && (
            <p className="error" role="alert">
              {loadError.message}
              <button
                className="icon-button"
                title="重新读取"
                onClick={() => void refetch()}
              >
                <RefreshCw size={15} />
              </button>
            </p>
          )}
          {!isPending && !loadError && !connections.length && (
            <div className="empty">
              <Plug size={30} />
              <p>暂无 MCP 连接</p>
            </div>
          )}
          {!!connections.length && (
            <div className="table-wrap">
              <table className="mcp-table">
                <thead>
                  <tr>
                    <th>连接</th>
                    <th>传输方式</th>
                    <th>配置状态</th>
                    <th>认证</th>
                    <th>
                      <span className="sr-only">操作</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {connections.map((connection) => (
                    <tr key={connection.id}>
                      <td>
                        <strong>{connection.name}</strong>
                        <small
                          className="mcp-endpoint"
                          title={
                            connection.transport === "stdio"
                              ? [connection.command, ...connection.args].join(" ")
                              : connection.url
                          }
                        >
                          {connection.transport === "stdio"
                            ? connection.command
                            : connection.url}
                        </small>
                      </td>
                      <td>
                        {connection.transport === "stdio" ? (
                          <>
                            <Terminal size={14} /> STDIO
                          </>
                        ) : (
                          <>
                            <Globe size={14} /> Streamable HTTP
                          </>
                        )}
                      </td>
                      <td>
                        <span className={`tag ${connection.enabled ? "done" : ""}`}>
                          {connection.enabled ? "已启用" : "已停用"}
                        </span>
                      </td>
                      <td>
                        {connection.hasSecrets ? (
                          <span title="凭据加密保存在本机">
                            <ShieldCheck size={14} /> 已配置
                          </span>
                        ) : (
                          <span className="muted">未配置</span>
                        )}
                      </td>
                      <td>
                        <div className="row-actions">
                          <button
                            className="icon-button"
                            title={`编辑 ${connection.name}`}
                            onClick={() => edit(connection)}
                          >
                            <Pencil size={15} />
                          </button>
                          <button
                            className="icon-button"
                            title={`删除 ${connection.name}`}
                            onClick={() => {
                              setError("");
                              setRemove(connection);
                            }}
                          >
                            <Trash2 className="danger" size={15} />
                          </button>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {draft && (
            <Modal
              title={draft.revision ? "编辑 MCP 连接" : "添加 MCP 连接"}
              onClose={() => {
                if (!busy) {
                  setDraft(null);
                  setSecret("");
                }
              }}
            >
              <form className="form-grid" onSubmit={save}>
                <label>
                  名称
                  <input
                    required
                    maxLength={128}
                    value={draft.name}
                    onChange={(e) => setDraft({ ...draft, name: e.target.value })}
                  />
                </label>
                <label>
                  传输方式
                  <GlassSelect
                    aria-label="MCP 传输方式"
                    value={draft.transport}
                    onValueChange={(transport) => {
                      setDraft({
                        ...draft,
                        transport: transport as McpConnection["transport"],
                      });
                      setSecret("");
                      setReplaceSecret(false);
                    }}
                    options={[
                      { value: "streamable-http", label: "Streamable HTTP" },
                      { value: "stdio", label: "STDIO" },
                    ]}
                  />
                </label>
                {draft.transport === "streamable-http" ? (
                  <label>
                    服务地址
                    <input
                      type="url"
                      required
                      placeholder="https://mcp.example.com/mcp"
                      value={draft.url}
                      onChange={(e) => setDraft({ ...draft, url: e.target.value })}
                    />
                  </label>
                ) : (
                  <>
                    <label>
                      启动命令
                      <input
                        required
                        placeholder="/usr/local/bin/npx"
                        value={draft.command}
                        onChange={(e) =>
                          setDraft({ ...draft, command: e.target.value })
                        }
                      />
                    </label>
                    <label>
                      启动参数（每行一个）
                      <textarea
                        rows={3}
                        value={args}
                        onChange={(e) => setArgs(e.target.value)}
                        placeholder={
                          "-y\n@modelcontextprotocol/server-filesystem\n/Users/your-name/Documents"
                        }
                      />
                    </label>
                  </>
                )}
                {draft.hasSecrets && (
                  <label className="check-label">
                    <input
                      type="checkbox"
                      checked={replaceSecret}
                      onChange={(e) => {
                        setReplaceSecret(e.target.checked);
                        setSecret("");
                      }}
                    />
                    替换已保存的认证配置
                  </label>
                )}
                {(!draft.hasSecrets || replaceSecret) && (
                  <label>
                    {draft.transport === "stdio"
                      ? "环境变量（JSON）"
                      : "请求头（JSON）"}
                    <textarea
                      rows={4}
                      autoComplete="off"
                      spellCheck={false}
                      value={secret}
                      onChange={(e) => setSecret(e.target.value)}
                      placeholder={
                        draft.transport === "stdio"
                          ? '{"API_KEY": "..."}'
                          : '{"Authorization": "Bearer ..."}'
                      }
                    />
                    {replaceSecret && <small>留空将清除已保存的认证配置</small>}
                  </label>
                )}
                <label className="check-label">
                  <input
                    type="checkbox"
                    checked={draft.enabled}
                    onChange={(e) =>
                      setDraft({ ...draft, enabled: e.target.checked })
                    }
                  />
                  启用配置
                </label>
                {error && (
                  <p className="error" role="alert">
                    {error}
                  </p>
                )}
                <footer>
                  <button
                    type="button"
                    disabled={busy}
                    onClick={() => {
                      setDraft(null);
                      setSecret("");
                    }}
                  >
                    取消
                  </button>
                  <button className="primary" disabled={busy}>
                    {busy ? "正在保存…" : "保存配置"}
                  </button>
                </footer>
              </form>
            </Modal>
          )}
          {remove && (
            <Modal
              title="删除 MCP 连接"
              onClose={() => {
                if (!busy) setRemove(null);
              }}
            >
              <p>删除“{remove.name}”及其保存的认证配置？</p>
              {error && (
                <p className="error" role="alert">
                  {error}
                </p>
              )}
              <div className="modal-actions">
                <button disabled={busy} onClick={() => setRemove(null)}>
                  取消
                </button>
                <button
                  className="danger"
                  disabled={busy}
                  onClick={async () => {
                    setBusy(true);
                    try {
                      await command("mcp_delete", {
                        id: remove.id,
                        revision: remove.revision,
                      });
                      await refetch();
                      setRemove(null);
                      notify("MCP 配置已删除");
                    } catch (reason) {
                      setError((reason as Error).message);
                    } finally {
                      setBusy(false);
                    }
                  }}
                >
                  <Trash2 className="danger" size={14} />
                  {busy ? "正在删除…" : "删除连接"}
                </button>
              </div>
            </Modal>
          )}
        </>
      )}
    </>
  );
}
