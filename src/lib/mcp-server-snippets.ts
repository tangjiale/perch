export type McpClientId = "claude_code" | "codex" | "cursor" | "antigravity";

export interface McpClientInstallState {
  id: McpClientId;
  name: string;
  path: string;
  detected: boolean;
  status: "installed" | "outdated" | "not_installed";
}

export interface McpServerStatus {
  running: boolean;
  port: number;
  activePort: number | null;
  endpoint: string;
  autoStart: boolean;
  requireAuth: boolean;
  hasToken: boolean;
  tokenPreview: string | null;
  startedAt: string | null;
  lastError: string | null;
  clients: McpClientInstallState[];
}

export type McpSnippetTarget =
  | "claude_code"
  | "codex"
  | "cursor"
  | "antigravity"
  | "generic_json"
  | "stdio_bridge"
  | "agent_prompt";

export interface McpToolParam {
  name: string;
  type: string;
  required: boolean;
  defaultValue?: string;
  description: string;
}

export interface McpToolDoc {
  name: string;
  title: string;
  category: "写入" | "读取";
  summary: string;
  params: McpToolParam[];
  example: string;
}

export const PERCH_MCP_TOOLS: McpToolDoc[] = [
  {
    name: "zentao_resolve_bug",
    title: "解决禅道 BUG",
    category: "写入",
    summary:
      "将禅道 BUG 标记为已解决。未传 assigned_to 时默认指派给该 BUG 的创建人；完整复用栖点的远端基线校验、乐观锁与单事务落库保护。",
    params: [
      { name: "bug_id", type: "string", required: true, description: "栖点内部 bug id 或禅道远程编号（如 \"1024\" 或 \"#1024\"）。" },
      { name: "connection_id", type: "string", required: false, description: "多个禅道连接存在相同远程编号时用于区分。" },
      { name: "resolution", type: "string", required: false, defaultValue: "fixed", description: "fixed / notrepro / bydesign / duplicate / external / postponed / willnotfix / tostory。" },
      { name: "resolved_build", type: "string", required: false, defaultValue: "trunk", description: "解决版本（resolution 为 fixed 时生效）。" },
      { name: "duplicate_bug", type: "string", required: false, description: "重复 BUG 的禅道编号（resolution 为 duplicate 时必填）。" },
      { name: "assigned_to", type: "string", required: false, description: "解决后指派给的禅道账号；留空则默认指派给 BUG 创建人。" },
      { name: "comment", type: "string", required: false, description: "可选，操作备注。" },
    ],
    example: `{
  "bug_id": "1024",
  "resolution": "fixed",
  "resolved_build": "trunk",
  "comment": "已修复空指针问题并补充单测"
}`,
  },
  {
    name: "zentao_assign_bug",
    title: "指派禅道 BUG",
    category: "写入",
    summary:
      "指派禅道 BUG。未传 assigned_to 时自动按历史解析「将此 BUG 指派给我的人」（姓名仅在人员列表中唯一匹配，重名时报错要求显式传入账号）；无独立指派记录时回退创建人。",
    params: [
      { name: "bug_id", type: "string", required: true, description: "栖点内部 bug id 或禅道远程编号。" },
      { name: "connection_id", type: "string", required: false, description: "多个禅道连接存在相同远程编号时用于区分。" },
      { name: "assigned_to", type: "string", required: false, description: "目标禅道账号；留空则自动指派给将该 BUG 指派给我的人。" },
      { name: "comment", type: "string", required: false, description: "可选，操作备注。" },
    ],
    example: `{
  "bug_id": "1024",
  "comment": "已定位为上游接口字段变更，请协助排查"
}`,
  },
  {
    name: "zentao_list_bugs",
    title: "查询 BUG 列表",
    category: "读取",
    summary: "查询当前工作空间缓存的禅道 BUG（不含本地 BUG），支持按状态与关键词筛选。",
    params: [
      { name: "status", type: "string", required: false, defaultValue: "active", description: "active / resolved / closed / all。" },
      { name: "query", type: "string", required: false, description: "按标题、远程编号、项目或产品名模糊匹配。" },
      { name: "limit", type: "integer", required: false, defaultValue: "20", description: "返回数量上限（1–100）。" },
    ],
    example: `{
  "status": "active",
  "query": "登录",
  "limit": 10
}`,
  },
  {
    name: "zentao_get_bug",
    title: "读取 BUG 详情与历史",
    category: "读取",
    summary: "获取指定禅道 BUG 详情，默认同时读取远端历史记录（含创建人与指派人账号/姓名）。",
    params: [
      { name: "bug_id", type: "string", required: true, description: "栖点内部 bug id 或禅道远程编号。" },
      { name: "connection_id", type: "string", required: false, description: "可选，多连接区分标识。" },
      { name: "include_history", type: "boolean", required: false, defaultValue: "true", description: "是否同时读取远端历史记录。" },
    ],
    example: `{
  "bug_id": "#1024",
  "include_history": true
}`,
  },
  {
    name: "zentao_list_bug_assignees",
    title: "查询可指派人员",
    category: "读取",
    summary: "获取指定 BUG 对应禅道实例的可指派人员账号与姓名，方便在重名或转派前核对。",
    params: [
      { name: "bug_id", type: "string", required: true, description: "栖点内部 bug id 或禅道远程编号。" },
      { name: "connection_id", type: "string", required: false, description: "可选，多连接区分标识。" },
      { name: "query", type: "string", required: false, description: "按账号或姓名关键字过滤。" },
    ],
    example: `{
  "bug_id": "1024",
  "query": "张"
}`,
  },
];

function shellQuote(value: string): string {
  if (/^[A-Za-z0-9\-_.:/]+$/.test(value)) return value;
  return `'${value.replace(/'/g, `'\\''`)}'`;
}

function tomlString(value: string): string {
  return `"${value
    .replace(/\\/g, "\\\\")
    .replace(/"/g, '\\"')
    .replace(/\n/g, "\\n")
    .replace(/\r/g, "\\r")
    .replace(/\t/g, "\\t")}"`;
}

function buildJsonConfig(
  includeType: boolean,
  endpoint: string,
  token: string | null,
): string {
  const server: Record<string, unknown> = {};
  if (includeType) server.type = "http";
  server.url = endpoint;
  if (token) {
    server.headers = { Authorization: `Bearer ${token}` };
  }
  return JSON.stringify({ mcpServers: { perch: server } }, null, 2);
}

export function buildMcpPreviewSnippet(
  target: McpSnippetTarget,
  endpoint: string,
  requireAuth: boolean,
  revealedToken?: string | null,
): string {
  const token = requireAuth ? revealedToken?.trim() || "<PERCH_MCP_TOKEN>" : null;

  switch (target) {
    case "claude_code": {
      let cmd = `claude mcp add --transport http perch ${shellQuote(endpoint)}`;
      if (token) {
        cmd += ` --header ${shellQuote(`Authorization: Bearer ${token}`)}`;
      }
      return cmd;
    }
    case "codex": {
      const lines = ["[mcp_servers.perch]", `url = ${tomlString(endpoint)}`];
      if (token) {
        lines.push(
          `http_headers = { Authorization = ${tomlString(`Bearer ${token}`)} }`,
        );
      }
      return lines.join("\n");
    }
    case "cursor":
    case "antigravity":
      return buildJsonConfig(false, endpoint, token);
    case "generic_json":
      return buildJsonConfig(true, endpoint, token);
    case "stdio_bridge": {
      const args = ["-y", "mcp-remote", endpoint];
      if (token) {
        args.push("--header", `Authorization: Bearer ${token}`);
      }
      return JSON.stringify(
        {
          mcpServers: {
            perch: {
              command: "npx",
              args,
            },
          },
        },
        null,
        2,
      );
    }
    case "agent_prompt": {
      const authLines = token
        ? `- 认证方式：Bearer Token\n- 请求头：\`Authorization: Bearer ${token}\``
        : "- 认证方式：未开启（仅限本机 127.0.0.1 访问）";
      const claudeCmd = buildMcpPreviewSnippet("claude_code", endpoint, requireAuth, revealedToken);
      const codexCfg = buildMcpPreviewSnippet("codex", endpoint, requireAuth, revealedToken);
      const jsonCfg = buildMcpPreviewSnippet("generic_json", endpoint, requireAuth, revealedToken);
      return [
        "请帮我接入本地运行的「栖点（Perch）MCP 服务」：",
        "",
        "- 传输协议：Streamable HTTP",
        `- 服务地址：\`${endpoint}\``,
        authLines,
        "",
        "### 快捷接入方式",
        "- **Claude Code**：",
        "```sh",
        claudeCmd,
        "```",
        "- **Codex CLI（`~/.codex/config.toml`）**：",
        "```toml",
        codexCfg,
        "```",
        "- **Cursor / Antigravity / 其他 MCP 客户端**：",
        "```json",
        jsonCfg,
        "```",
        "",
        "### 可用工具",
        "1. `zentao_list_bugs`：查询本地同步的禅道 BUG 列表（支持状态/关键词筛选）",
        "2. `zentao_get_bug`：读取 BUG 详情与历史记录（含创建人和指派人）",
        "3. `zentao_list_bug_assignees`：获取可指派的禅道人员列表",
        "4. `zentao_resolve_bug`：解决禅道 BUG（未传 `assigned_to` 时默认指派给创建人）",
        "5. `zentao_assign_bug`：指派禅道 BUG（未传 `assigned_to` 时默认指派给将此 BUG 指派给我的人）",
        "",
        "请先配置好连接并调用 `zentao_list_bugs` 验证连通性。",
      ].join("\n");
    }
  }
}
