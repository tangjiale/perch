export type HttpAuthKind =
  | "inherit"
  | "none"
  | "bearer"
  | "basic"
  | "api_key"
  | "oauth2";

export type HttpBodyKind =
  | "none"
  | "json"
  | "raw"
  | "form_urlencoded"
  | "multipart"
  | "binary";

export type HttpAssertionSource =
  | "status"
  | "duration"
  | "header"
  | "json_path"
  | "body";

export type HttpAssertionOperator =
  | "eq"
  | "neq"
  | "gt"
  | "lt"
  | "contains"
  | "exists"
  | "is_2xx";

export type CodeSnippetLang =
  | "curl"
  | "js-fetch"
  | "ts-axios"
  | "python-requests"
  | "go-http"
  | "rust-reqwest"
  | "java-http";

export interface HttpKvItem {
  id: string;
  key: string;
  value: string;
  description: string;
  enabled: boolean;
}

export interface HttpFormPart {
  id: string;
  key: string;
  value: string;
  kind: "text" | "file";
  filePath?: string | null;
  enabled: boolean;
}

export interface HttpAuth {
  kind: HttpAuthKind;
  token: string;
  username: string;
  password: string;
  apiKeyName: string;
  apiKeyValue: string;
  apiKeyIn: "header" | "query";
  prefix: string;
}

export interface HttpBody {
  kind: HttpBodyKind;
  contentType: string;
  text: string;
  formItems: HttpKvItem[];
  multipartItems: HttpFormPart[];
  binaryPath?: string | null;
}

export interface HttpAssertionRule {
  id: string;
  source: HttpAssertionSource;
  property: string;
  operator: HttpAssertionOperator;
  expected: string;
  enabled: boolean;
}

export interface HttpAssertionResult {
  ruleId: string;
  label: string;
  passed: boolean;
  actual: string;
  message: string;
}

export interface HttpExtractRule {
  id: string;
  source: "json_path" | "header";
  property: string;
  targetVar: string;
  enabled: boolean;
}

export interface HttpExtractedVar {
  targetVar: string;
  value: string;
  applied: boolean;
  message: string;
}

export interface HttpRequestOptions {
  timeoutMs: number;
  followRedirects: boolean;
  verifyTls: boolean;
  proxyUrl?: string | null;
}

export interface HttpCollection {
  id: string;
  parentId?: string | null;
  name: string;
  description: string;
  auth: HttpAuth;
  headers: HttpKvItem[];
  sortOrder: number;
  revision: number;
  createdAt: number;
  updatedAt: number;
}

export interface HttpCollectionInput {
  id?: string | null;
  revision?: number | null;
  parentId?: string | null;
  name: string;
  description?: string;
  auth: HttpAuth;
  headers: HttpKvItem[];
  sortOrder?: number;
}

export interface HttpRequestSnapshot {
  name: string;
  method: string;
  url: string;
  params: HttpKvItem[];
  headers: HttpKvItem[];
  auth: HttpAuth;
  body: HttpBody;
  tests: HttpAssertionRule[];
  extracts: HttpExtractRule[];
  options: HttpRequestOptions;
}

export interface HttpSavedRequest extends HttpRequestSnapshot {
  id: string;
  collectionId?: string | null;
  sortOrder: number;
  revision: number;
  createdAt: number;
  updatedAt: number;
}

export interface HttpSavedRequestInput extends HttpRequestSnapshot {
  id?: string | null;
  revision?: number | null;
  collectionId?: string | null;
  sortOrder?: number;
}

export interface HttpEnvVariable {
  id: string;
  key: string;
  value: string;
  secret: boolean;
  enabled: boolean;
  hasSecret: boolean;
  keepSecret: boolean;
}

export interface HttpEnvironment {
  id: string;
  name: string;
  isGlobal: boolean;
  variables: HttpEnvVariable[];
  sortOrder: number;
  revision: number;
  createdAt: number;
  updatedAt: number;
}

export interface HttpEnvironmentInput {
  id?: string | null;
  revision?: number | null;
  name: string;
  isGlobal?: boolean;
  variables: HttpEnvVariable[];
  sortOrder?: number;
}

export interface HttpHistoryItem {
  id: string;
  method: string;
  url: string;
  request: HttpRequestSnapshot;
  status?: number | null;
  statusText?: string | null;
  durationMs: number;
  responseBytes: number;
  responsePreview: string;
  starred: boolean;
  createdAt: number;
}

export interface HttpWorkspaceState {
  collections: HttpCollection[];
  requests: HttpSavedRequest[];
  environments: HttpEnvironment[];
  history: HttpHistoryItem[];
}

export interface HttpImportCollectionNode {
  name: string;
  description?: string;
  auth: HttpAuth;
  headers: HttpKvItem[];
  folders: HttpImportCollectionNode[];
  requests: HttpSavedRequestInput[];
}

export interface HttpImportPayload {
  collections: HttpImportCollectionNode[];
}

export interface HttpSendInput extends HttpRequestSnapshot {
  requestId: string;
  savedRequestId?: string | null;
  collectionId?: string | null;
  environmentId?: string | null;
  recordHistory: boolean;
}

export interface HttpCookie {
  name: string;
  value: string;
  domain?: string | null;
  path?: string | null;
  expires?: string | null;
  httpOnly: boolean;
  secure: boolean;
  sameSite?: string | null;
}

export interface HttpSendResult {
  ok: boolean;
  cancelled: boolean;
  error?: string | null;
  finalUrl: string;
  status?: number | null;
  statusText: string;
  durationMs: number;
  sizeBytes: number;
  headers: HttpKvItem[];
  cookies: HttpCookie[];
  contentType: string;
  bodyText: string;
  bodyTruncated: boolean;
  isBinary: boolean;
  previewImageDataUrl?: string | null;
  assertionResults: HttpAssertionResult[];
  extractedVars: HttpExtractedVar[];
  historyItem?: HttpHistoryItem | null;
  updatedEnvironments?: HttpEnvironment[] | null;
}

export const HTTP_METHODS = [
  "GET",
  "POST",
  "PUT",
  "PATCH",
  "DELETE",
  "HEAD",
  "OPTIONS",
] as const;

export const COMMON_HEADER_NAMES = [
  "Accept",
  "Accept-Encoding",
  "Accept-Language",
  "Authorization",
  "Cache-Control",
  "Content-Type",
  "Cookie",
  "Origin",
  "Referer",
  "User-Agent",
  "X-API-Key",
  "X-Requested-With",
  "X-Request-Id",
];

export const CODE_SNIPPET_LANGS: Array<{ value: CodeSnippetLang; label: string }> = [
  { value: "curl", label: "cURL" },
  { value: "js-fetch", label: "JavaScript (fetch)" },
  { value: "ts-axios", label: "TypeScript (axios)" },
  { value: "python-requests", label: "Python (requests)" },
  { value: "go-http", label: "Go (net/http)" },
  { value: "rust-reqwest", label: "Rust (reqwest)" },
  { value: "java-http", label: "Java (HttpClient)" },
];

export const makeHttpId = (prefix = "hc") =>
  typeof crypto !== "undefined" && typeof crypto.randomUUID === "function"
    ? crypto.randomUUID()
    : `${prefix}-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;

export const createEmptyKv = (key = "", value = "", enabled = true): HttpKvItem => ({
  id: makeHttpId("kv"),
  key,
  value,
  description: "",
  enabled,
});

export const createEmptyFormPart = (
  key = "",
  value = "",
  kind: "text" | "file" = "text",
): HttpFormPart => ({
  id: makeHttpId("fp"),
  key,
  value,
  kind,
  filePath: null,
  enabled: true,
});

export const createDefaultAuth = (kind: HttpAuthKind = "inherit"): HttpAuth => ({
  kind,
  token: "",
  username: "",
  password: "",
  apiKeyName: "",
  apiKeyValue: "",
  apiKeyIn: "header",
  prefix: "",
});

export const createDefaultBody = (): HttpBody => ({
  kind: "none",
  contentType: "text/plain",
  text: "",
  formItems: [],
  multipartItems: [],
  binaryPath: null,
});

export const createDefaultOptions = (): HttpRequestOptions => ({
  timeoutMs: 30_000,
  followRedirects: true,
  verifyTls: true,
  proxyUrl: "",
});

export const createEmptyRequest = (): HttpRequestSnapshot => ({
  name: "未命名请求",
  method: "GET",
  url: "",
  params: [],
  headers: [],
  auth: createDefaultAuth("inherit"),
  body: createDefaultBody(),
  tests: [],
  extracts: [],
  options: createDefaultOptions(),
});

export function methodBadgeTone(method: string): string {
  switch (method.toUpperCase()) {
    case "GET":
      return "get";
    case "POST":
      return "post";
    case "PUT":
      return "put";
    case "PATCH":
      return "patch";
    case "DELETE":
      return "delete";
    case "HEAD":
    case "OPTIONS":
      return "meta";
    default:
      return "custom";
  }
}

export function statusBadgeTone(status?: number | null): string {
  if (!status) return "err";
  if (status >= 200 && status < 300) return "ok";
  if (status >= 300 && status < 400) return "redir";
  if (status >= 400 && status < 500) return "warn";
  return "err";
}

export function formatHttpSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

/** 批量文本编辑互转（兼容 Hoppscotch 格式：每行 key: value，// 开头表示禁用）。 */
export function parseBulkKeyValues(text: string): HttpKvItem[] {
  const out: HttpKvItem[] = [];
  for (const rawLine of text.split(/\r?\n/)) {
    let line = rawLine.trim();
    if (!line) continue;
    let enabled = true;
    if (line.startsWith("#") || line.startsWith("//")) {
      enabled = false;
      line = line.replace(/^(#|\/\/)\s*/, "");
    }
    const idx = line.indexOf(":");
    if (idx === -1) {
      out.push(createEmptyKv(line.trim(), "", enabled));
    } else {
      out.push(
        createEmptyKv(
          line.slice(0, idx).trim(),
          line.slice(idx + 1).trim(),
          enabled,
        ),
      );
    }
  }
  return out;
}

export function formatBulkKeyValues(items: HttpKvItem[]): string {
  return items
    .filter((i) => i.key.trim() || i.value.trim())
    .map((i) => `${i.enabled ? "" : "// "}${i.key}: ${i.value}`)
    .join("\n");
}

/** 将 URL 中的查询参数同步到参数表，保留 `<<var>>` / `{{var}}` 占位符不被误编码。 */
export function syncUrlToParams(url: string, existing: HttpKvItem[]): HttpKvItem[] {
  const hashIdx = url.indexOf("#");
  const cleanUrl = hashIdx === -1 ? url : url.slice(0, hashIdx);
  const qIdx = cleanUrl.indexOf("?");
  if (qIdx === -1) return existing.filter((p) => !p.enabled);
  const query = cleanUrl.slice(qIdx + 1);
  if (!query.trim()) return existing.filter((p) => !p.enabled);

  const disabled = existing.filter((p) => !p.enabled);
  const parsed: HttpKvItem[] = [];
  for (const pair of query.split("&")) {
    if (!pair) continue;
    const eqIdx = pair.indexOf("=");
    const rawKey = eqIdx === -1 ? pair : pair.slice(0, eqIdx);
    const rawVal = eqIdx === -1 ? "" : pair.slice(eqIdx + 1);
    const safeDecode = (s: string) => {
      try {
        return decodeURIComponent(s.replace(/\+/g, " "));
      } catch {
        return s;
      }
    };
    parsed.push(createEmptyKv(safeDecode(rawKey), safeDecode(rawVal), true));
  }
  return [...parsed, ...disabled];
}

function encodePreservingVars(value: string): string {
  return value
    .split(/(<<[^>]+>>|\{\{[^}]+\}\})/g)
    .map((part) => {
      if (
        (part.startsWith("<<") && part.endsWith(">>")) ||
        (part.startsWith("{{") && part.endsWith("}}"))
      ) {
        return part;
      }
      return encodeURIComponent(part);
    })
    .join("");
}

export function syncParamsToUrl(url: string, params: HttpKvItem[]): string {
  const hashIdx = url.indexOf("#");
  const hash = hashIdx === -1 ? "" : url.slice(hashIdx);
  const withoutHash = hashIdx === -1 ? url : url.slice(0, hashIdx);
  const qIdx = withoutHash.indexOf("?");
  const base = qIdx === -1 ? withoutHash : withoutHash.slice(0, qIdx);
  const active = params.filter((p) => p.enabled && p.key.trim().length > 0);
  if (active.length === 0) return `${base}${hash}`;
  const qs = active
    .map((p) => `${encodePreservingVars(p.key.trim())}=${encodePreservingVars(p.value)}`)
    .join("&");
  return `${base}?${qs}${hash}`;
}

/** 分词解析 cURL 命令（支持反斜杠续行、单/双引号转义）。 */
function tokenizeShell(raw: string): string[] {
  const normalized = raw.replace(/\\\r?\n/g, " ").trim();
  const tokens: string[] = [];
  let cur = "";
  let quote: "'" | '"' | null = null;
  let inToken = false;

  for (let i = 0; i < normalized.length; i++) {
    const ch = normalized[i];
    if (quote === "'") {
      if (ch === "'") quote = null;
      else cur += ch;
      continue;
    }
    if (quote === '"') {
      if (ch === '"' ) quote = null;
      else if (ch === "\\" && i + 1 < normalized.length) {
        cur += normalized[++i];
      } else {
        cur += ch;
      }
      continue;
    }
    if (ch === "'" || ch === '"') {
      quote = ch;
      inToken = true;
      continue;
    }
    if (ch === "\\" && i + 1 < normalized.length) {
      cur += normalized[++i];
      inToken = true;
      continue;
    }
    if (/\s/.test(ch)) {
      if (inToken) {
        tokens.push(cur);
        cur = "";
        inToken = false;
      }
      continue;
    }
    cur += ch;
    inToken = true;
  }
  if (inToken) tokens.push(cur);
  return tokens;
}

export function parseCurlCommand(raw: string): HttpRequestSnapshot {
  const tokens = tokenizeShell(raw);
  if (tokens.length === 0) {
    throw new Error("cURL 命令为空");
  }
  const startIdx = tokens[0].toLowerCase() === "curl" ? 1 : 0;
  const req = createEmptyRequest();
  let explicitMethod = false;
  let rawDataParts: string[] = [];
  let urlEncodedParts: string[] = [];
  let hasMultipart = false;

  for (let i = startIdx; i < tokens.length; i++) {
    const t = tokens[i];
    const next = () => tokens[++i] ?? "";

    if (t === "-X" || t === "--request") {
      req.method = next().toUpperCase() || "GET";
      explicitMethod = true;
    } else if (t === "-H" || t === "--header") {
      const h = next();
      const colon = h.indexOf(":");
      if (colon > 0) {
        const key = h.slice(0, colon).trim();
        const val = h.slice(colon + 1).trim();
        if (key.toLowerCase() === "authorization" && /^bearer\s+/i.test(val)) {
          req.auth = {
            ...createDefaultAuth("bearer"),
            token: val.replace(/^bearer\s+/i, "").trim(),
          };
        } else {
          req.headers.push(createEmptyKv(key, val, true));
        }
      }
    } else if (
      t === "-d" ||
      t === "--data" ||
      t === "--data-raw" ||
      t === "--data-binary" ||
      t === "--data-ascii"
    ) {
      rawDataParts.push(next());
    } else if (t === "--data-urlencode") {
      urlEncodedParts.push(next());
    } else if (t === "-F" || t === "--form") {
      hasMultipart = true;
      const part = next();
      const eq = part.indexOf("=");
      if (eq > 0) {
        const k = part.slice(0, eq).trim();
        const v = part.slice(eq + 1);
        if (v.startsWith("@")) {
          const fp = createEmptyFormPart(k, "", "file");
          fp.filePath = v.slice(1);
          req.body.multipartItems.push(fp);
        } else {
          req.body.multipartItems.push(createEmptyFormPart(k, v, "text"));
        }
      }
    } else if (t === "-u" || t === "--user") {
      const cred = next();
      const colon = cred.indexOf(":");
      req.auth = {
        ...createDefaultAuth("basic"),
        username: colon === -1 ? cred : cred.slice(0, colon),
        password: colon === -1 ? "" : cred.slice(colon + 1),
      };
    } else if (t === "-A" || t === "--user-agent") {
      req.headers.push(createEmptyKv("User-Agent", next(), true));
    } else if (t === "-b" || t === "--cookie") {
      req.headers.push(createEmptyKv("Cookie", next(), true));
    } else if (t === "-k" || t === "--insecure") {
      req.options.verifyTls = false;
    } else if (t === "-L" || t === "--location") {
      req.options.followRedirects = true;
    } else if (t === "--url") {
      req.url = next();
    } else if (!t.startsWith("-") && !req.url && /^https?:\/\/|^<<|^\{\{/i.test(t)) {
      req.url = t;
    }
  }

  if (!req.url) {
    throw new Error("未在 cURL 命令中识别到有效的请求 URL");
  }
  req.params = syncUrlToParams(req.url, []);

  if (hasMultipart) {
    req.body.kind = "multipart";
    if (!explicitMethod) req.method = "POST";
  } else if (urlEncodedParts.length > 0) {
    req.body.kind = "form_urlencoded";
    req.body.formItems = urlEncodedParts.map((item) => {
      const eq = item.indexOf("=");
      return eq === -1
        ? createEmptyKv(item, "", true)
        : createEmptyKv(item.slice(0, eq), item.slice(eq + 1), true);
    });
    if (!explicitMethod) req.method = "POST";
  } else if (rawDataParts.length > 0) {
    const joined = rawDataParts.join("&");
    const ct = req.headers
      .find((h) => h.key.toLowerCase() === "content-type")
      ?.value.toLowerCase();
    if (ct?.includes("x-www-form-urlencoded")) {
      req.body.kind = "form_urlencoded";
      req.body.formItems = joined.split("&").map((p) => {
        const eq = p.indexOf("=");
        return eq === -1
          ? createEmptyKv(decodeURIComponent(p), "", true)
          : createEmptyKv(
              decodeURIComponent(p.slice(0, eq)),
              decodeURIComponent(p.slice(eq + 1)),
              true,
            );
      });
    } else {
      const trimmed = joined.trim();
      const looksJson =
        ct?.includes("json") ||
        ((trimmed.startsWith("{") && trimmed.endsWith("}")) ||
          (trimmed.startsWith("[") && trimmed.endsWith("]")));
      req.body.kind = looksJson ? "json" : "raw";
      req.body.contentType = ct || (looksJson ? "application/json" : "text/plain");
      req.body.text = joined;
    }
    if (!explicitMethod) req.method = "POST";
  }

  try {
    const path = new URL(req.url.replace(/<<[^>]+>>|\{\{[^}]+\}\}/g, "placeholder")).pathname;
    req.name = `${req.method} ${path || "/"}`;
  } catch {
    req.name = `${req.method} 导入请求`;
  }
  return req;
}

function expandForSnippet(
  input: string,
  envMap: Record<string, string>,
  expand: boolean,
): string {
  if (!expand) return input;
  return input
    .replace(/<<([^>]+)>>/g, (m, k) => envMap[String(k).trim()] ?? m)
    .replace(/\{\{([^}]+)\}\}/g, (m, k) => envMap[String(k).trim()] ?? m);
}

const escapeSingle = (s: string) => s.replace(/\\/g, "\\\\").replace(/'/g, "\\'");
const escapeDouble = (s: string) =>
  s.replace(/\\/g, "\\\\").replace(/"/g, '\\"').replace(/\n/g, "\\n");

export function generateCodeSnippet(
  req: HttpRequestSnapshot,
  lang: CodeSnippetLang,
  envMap: Record<string, string> = {},
  expandVars = false,
): string {
  const ex = (s: string) => expandForSnippet(s, envMap, expandVars);
  const method = (req.method || "GET").toUpperCase();
  const url = ex(syncParamsToUrl(req.url || "https://example.com", req.params));
  const headers: Array<[string, string]> = req.headers
    .filter((h) => h.enabled && h.key.trim())
    .map((h) => [ex(h.key.trim()), ex(h.value)]);

  if (req.auth.kind === "bearer" || req.auth.kind === "oauth2") {
    const prefix = req.auth.prefix.trim() || "Bearer";
    const token = ex(req.auth.token.trim());
    if (token) headers.push(["Authorization", `${prefix} ${token}`]);
  } else if (req.auth.kind === "basic") {
    const creds = `${ex(req.auth.username)}:${ex(req.auth.password)}`;
    const encoded = typeof btoa === "function" ? btoa(creds) : creds;
    headers.push(["Authorization", `Basic ${encoded}`]);
  } else if (req.auth.kind === "api_key" && req.auth.apiKeyIn !== "query") {
    const k = ex(req.auth.apiKeyName.trim());
    if (k) headers.push([k, ex(req.auth.apiKeyValue)]);
  }

  let bodyStr = "";
  if (req.body.kind === "json" || req.body.kind === "raw") {
    bodyStr = ex(req.body.text);
    if (!headers.some(([k]) => k.toLowerCase() === "content-type")) {
      headers.push([
        "Content-Type",
        req.body.kind === "json"
          ? "application/json"
          : req.body.contentType || "text/plain",
      ]);
    }
  } else if (req.body.kind === "form_urlencoded") {
    bodyStr = req.body.formItems
      .filter((i) => i.enabled && i.key.trim())
      .map((i) => `${encodeURIComponent(ex(i.key))}=${encodeURIComponent(ex(i.value))}`)
      .join("&");
    if (!headers.some(([k]) => k.toLowerCase() === "content-type")) {
      headers.push(["Content-Type", "application/x-www-form-urlencoded"]);
    }
  }

  switch (lang) {
    case "curl": {
      const lines = [`curl -X ${method} '${url.replace(/'/g, "'\\''")}'`];
      for (const [k, v] of headers) {
        lines.push(`  -H '${k}: ${v.replace(/'/g, "'\\''")}'`);
      }
      if (req.body.kind === "multipart") {
        for (const p of req.body.multipartItems.filter((i) => i.enabled && i.key.trim())) {
          const val = p.kind === "file" ? `@${p.filePath ?? ""}` : ex(p.value);
          lines.push(`  -F '${ex(p.key)}=${val.replace(/'/g, "'\\''")}'`);
        }
      } else if (bodyStr) {
        lines.push(`  -d '${bodyStr.replace(/'/g, "'\\''")}'`);
      }
      return lines.join(" \\\n");
    }
    case "js-fetch": {
      const hObj = Object.fromEntries(headers);
      const opts: Record<string, unknown> = { method };
      if (headers.length > 0) opts.headers = hObj;
      let optsText = JSON.stringify(opts, null, 2);
      if (bodyStr) {
        optsText = optsText.slice(0, -2) + `,\n  body: ${JSON.stringify(bodyStr)}\n}`;
      }
      return `const response = await fetch(${JSON.stringify(url)}, ${optsText});\nconst data = await response.text();\nconsole.log(response.status, data);`;
    }
    case "ts-axios": {
      const hObj = Object.fromEntries(headers);
      const cfg: Record<string, unknown> = {
        method: method.toLowerCase(),
        url,
      };
      if (headers.length > 0) cfg.headers = hObj;
      if (bodyStr) {
        try {
          cfg.data = req.body.kind === "json" ? JSON.parse(bodyStr) : bodyStr;
        } catch {
          cfg.data = bodyStr;
        }
      }
      return `import axios from "axios";\n\nconst response = await axios(${JSON.stringify(cfg, null, 2)});\nconsole.log(response.status, response.data);`;
    }
    case "python-requests": {
      const hLines = headers
        .map(([k, v]) => `    "${escapeDouble(k)}": "${escapeDouble(v)}",`)
        .join("\n");
      const parts = [
        "import requests",
        "",
        `url = "${escapeDouble(url)}"`,
        headers.length > 0 ? `headers = {\n${hLines}\n}` : "headers = {}",
      ];
      if (bodyStr) {
        parts.push(`data = '${escapeSingle(bodyStr)}'`);
        parts.push(
          `response = requests.request("${method}", url, headers=headers, data=data)`,
        );
      } else {
        parts.push(`response = requests.request("${method}", url, headers=headers)`);
      }
      parts.push("print(response.status_code, response.text)");
      return parts.join("\n");
    }
    case "go-http": {
      const hLines = headers
        .map(([k, v]) => `\treq.Header.Set("${escapeDouble(k)}", "${escapeDouble(v)}")`)
        .join("\n");
      const bodyInit = bodyStr
        ? `strings.NewReader("${escapeDouble(bodyStr)}")`
        : "nil";
      return [
        "package main",
        "",
        "import (",
        '\t"fmt"',
        '\t"io"',
        '\t"net/http"',
        bodyStr ? '\t"strings"' : null,
        ")",
        "",
        "func main() {",
        `\treq, _ := http.NewRequest("${method}", "${escapeDouble(url)}", ${bodyInit})`,
        hLines,
        "\tresp, err := http.DefaultClient.Do(req)",
        "\tif err != nil { panic(err) }",
        "\tdefer resp.Body.Close()",
        "\tbody, _ := io.ReadAll(resp.Body)",
        "\tfmt.Println(resp.StatusCode, string(body))",
        "}",
      ]
        .filter((l): l is string => l !== null && l !== "")
        .join("\n");
    }
    case "rust-reqwest": {
      const hLines = headers
        .map(([k, v]) => `        .header("${escapeDouble(k)}", "${escapeDouble(v)}")`)
        .join("\n");
      return [
        "let client = reqwest::Client::new();",
        `let res = client.${method.toLowerCase()}("${escapeDouble(url)}")`,
        hLines || null,
        bodyStr ? `        .body("${escapeDouble(bodyStr)}")` : null,
        "        .send()",
        "        .await?;",
        'println!("{} {}", res.status(), res.text().await?);',
      ]
        .filter((l): l is string => l !== null)
        .join("\n");
    }
    case "java-http": {
      const hLines = headers
        .map(([k, v]) => `    .header("${escapeDouble(k)}", "${escapeDouble(v)}")`)
        .join("\n");
      const bodyPub = bodyStr
        ? `HttpRequest.BodyPublishers.ofString("${escapeDouble(bodyStr)}")`
        : "HttpRequest.BodyPublishers.noBody()";
      return [
        "HttpClient client = HttpClient.newHttpClient();",
        "HttpRequest request = HttpRequest.newBuilder()",
        `    .uri(URI.create("${escapeDouble(url)}"))`,
        hLines || null,
        `    .method("${method}", ${bodyPub})`,
        "    .build();",
        "HttpResponse<String> response = client.send(request, HttpResponse.BodyHandlers.ofString());",
        "System.out.println(response.statusCode() + \" \" + response.body());",
      ]
        .filter((l): l is string => l !== null)
        .join("\n");
    }
  }
}

function mapImportedAuth(raw: Record<string, unknown> | undefined): HttpAuth {
  if (!raw || typeof raw !== "object") return createDefaultAuth("inherit");
  const authType = String(raw.authType ?? raw.type ?? "inherit").toLowerCase();
  if (authType === "bearer") {
    let token = String(raw.token ?? "");
    if (!token && Array.isArray(raw.bearer)) {
      const hit = raw.bearer.find((i) => (i as Record<string, unknown>)?.key === "token") as
        | Record<string, unknown>
        | undefined;
      token = String(hit?.value ?? "");
    }
    return { ...createDefaultAuth("bearer"), token };
  }
  if (authType === "basic") {
    let username = String(raw.username ?? "");
    let password = String(raw.password ?? "");
    if (Array.isArray(raw.basic)) {
      for (const item of raw.basic as Array<Record<string, unknown>>) {
        if (item.key === "username") username = String(item.value ?? "");
        if (item.key === "password") password = String(item.value ?? "");
      }
    }
    return { ...createDefaultAuth("basic"), username, password };
  }
  if (authType === "api-key" || authType === "apikey" || authType === "api_key") {
    let key = String(raw.key ?? "");
    let value = String(raw.value ?? "");
    let addTo = String(raw.addTo ?? raw.in ?? "header").toLowerCase();
    if (Array.isArray(raw.apikey)) {
      for (const item of raw.apikey as Array<Record<string, unknown>>) {
        if (item.key === "key") key = String(item.value ?? "");
        if (item.key === "value") value = String(item.value ?? "");
        if (item.key === "in") addTo = String(item.value ?? "header").toLowerCase();
      }
    }
    return {
      ...createDefaultAuth("api_key"),
      apiKeyName: key,
      apiKeyValue: value,
      apiKeyIn: addTo === "query" ? "query" : "header",
    };
  }
  if (authType === "none" || authType === "noauth") {
    return createDefaultAuth("none");
  }
  return createDefaultAuth("inherit");
}

function parseHoppscotchNode(raw: Record<string, unknown>): HttpImportCollectionNode {
  const requests: HttpSavedRequestInput[] = Array.isArray(raw.requests)
    ? (raw.requests as Array<Record<string, unknown>>).map((r) => {
        const bodyObj = (r.body ?? {}) as Record<string, unknown>;
        const ct = String(bodyObj.contentType ?? "");
        const body: HttpBody = createDefaultBody();
        if (ct.includes("json")) {
          body.kind = "json";
          body.contentType = ct;
          body.text = String(bodyObj.body ?? "");
        } else if (ct.includes("x-www-form-urlencoded")) {
          body.kind = "form_urlencoded";
          body.formItems = String(bodyObj.body ?? "")
            .split("&")
            .filter(Boolean)
            .map((p) => {
              const eq = p.indexOf("=");
              return eq === -1
                ? createEmptyKv(p, "", true)
                : createEmptyKv(p.slice(0, eq), p.slice(eq + 1), true);
            });
        } else if (ct && ct !== "none") {
          body.kind = "raw";
          body.contentType = ct;
          body.text = String(bodyObj.body ?? "");
        }
        return {
          name: String(r.name ?? "未命名请求"),
          method: String(r.method ?? "GET").toUpperCase(),
          url: String(r.endpoint ?? r.url ?? ""),
          params: Array.isArray(r.params)
            ? (r.params as Array<Record<string, unknown>>).map((p) =>
                createEmptyKv(
                  String(p.key ?? ""),
                  String(p.value ?? ""),
                  p.active !== false,
                ),
              )
            : [],
          headers: Array.isArray(r.headers)
            ? (r.headers as Array<Record<string, unknown>>).map((h) =>
                createEmptyKv(
                  String(h.key ?? ""),
                  String(h.value ?? ""),
                  h.active !== false,
                ),
              )
            : [],
          auth: mapImportedAuth(r.auth as Record<string, unknown> | undefined),
          body,
          tests: [],
          extracts: [],
          options: createDefaultOptions(),
        };
      })
    : [];

  return {
    name: String(raw.name ?? "导入集合"),
    description: String(raw.description ?? ""),
    auth: mapImportedAuth(raw.auth as Record<string, unknown> | undefined),
    headers: Array.isArray(raw.headers)
      ? (raw.headers as Array<Record<string, unknown>>).map((h) =>
          createEmptyKv(
            String(h.key ?? ""),
            String(h.value ?? ""),
            h.active !== false,
          ),
        )
      : [],
    folders: Array.isArray(raw.folders)
      ? (raw.folders as Array<Record<string, unknown>>).map(parseHoppscotchNode)
      : [],
    requests,
  };
}

function parsePostmanItems(
  items: Array<Record<string, unknown>>,
): { folders: HttpImportCollectionNode[]; requests: HttpSavedRequestInput[] } {
  const folders: HttpImportCollectionNode[] = [];
  const requests: HttpSavedRequestInput[] = [];
  for (const item of items) {
    if (Array.isArray(item.item)) {
      const sub = parsePostmanItems(item.item as Array<Record<string, unknown>>);
      folders.push({
        name: String(item.name ?? "文件夹"),
        description: String(item.description ?? ""),
        auth: mapImportedAuth(item.auth as Record<string, unknown> | undefined),
        headers: [],
        folders: sub.folders,
        requests: sub.requests,
      });
    } else if (item.request && typeof item.request === "object") {
      const r = item.request as Record<string, unknown>;
      const urlObj = r.url;
      const urlStr =
        typeof urlObj === "string"
          ? urlObj
          : String((urlObj as Record<string, unknown> | undefined)?.raw ?? "");
      const bodyRaw = (r.body ?? {}) as Record<string, unknown>;
      const body = createDefaultBody();
      if (bodyRaw.mode === "raw") {
        const text = String(bodyRaw.raw ?? "");
        const lang = String(
          ((bodyRaw.options as Record<string, unknown> | undefined)?.raw as Record<string, unknown> | undefined)?.language ?? "",
        );
        body.kind = lang === "json" || text.trim().startsWith("{") ? "json" : "raw";
        body.contentType = body.kind === "json" ? "application/json" : "text/plain";
        body.text = text;
      } else if (bodyRaw.mode === "urlencoded" && Array.isArray(bodyRaw.urlencoded)) {
        body.kind = "form_urlencoded";
        body.formItems = (bodyRaw.urlencoded as Array<Record<string, unknown>>).map((kv) =>
          createEmptyKv(String(kv.key ?? ""), String(kv.value ?? ""), !kv.disabled),
        );
      } else if (bodyRaw.mode === "formdata" && Array.isArray(bodyRaw.formdata)) {
        body.kind = "multipart";
        body.multipartItems = (bodyRaw.formdata as Array<Record<string, unknown>>).map((kv) =>
          createEmptyFormPart(
            String(kv.key ?? ""),
            String(kv.value ?? ""),
            kv.type === "file" ? "file" : "text",
          ),
        );
      }
      requests.push({
        name: String(item.name ?? "未命名请求"),
        method: String(r.method ?? "GET").toUpperCase(),
        url: urlStr,
        params: syncUrlToParams(urlStr, []),
        headers: Array.isArray(r.header)
          ? (r.header as Array<Record<string, unknown>>).map((h) =>
              createEmptyKv(String(h.key ?? ""), String(h.value ?? ""), !h.disabled),
            )
          : [],
        auth: mapImportedAuth(r.auth as Record<string, unknown> | undefined),
        body,
        tests: [],
        extracts: [],
        options: createDefaultOptions(),
      });
    }
  }
  return { folders, requests };
}

function parseOpenApiDoc(doc: Record<string, unknown>): HttpImportCollectionNode {
  const info = (doc.info ?? {}) as Record<string, unknown>;
  const servers = Array.isArray(doc.servers)
    ? (doc.servers as Array<Record<string, unknown>>)
    : [];
  const baseUrl = String(servers[0]?.url ?? "").replace(/\/$/, "");
  const paths = (doc.paths ?? {}) as Record<string, Record<string, unknown>>;
  const folderMap = new Map<string, HttpSavedRequestInput[]>();

  for (const [pathKey, methodsObj] of Object.entries(paths)) {
    if (!methodsObj || typeof methodsObj !== "object") continue;
    for (const [m, opRaw] of Object.entries(methodsObj)) {
      const upper = m.toUpperCase();
      if (!HTTP_METHODS.includes(upper as (typeof HTTP_METHODS)[number])) continue;
      const op = (opRaw ?? {}) as Record<string, unknown>;
      const tag =
        Array.isArray(op.tags) && op.tags.length > 0
          ? String(op.tags[0])
          : "默认分组";
      const params: HttpKvItem[] = [];
      const headers: HttpKvItem[] = [];
      if (Array.isArray(op.parameters)) {
        for (const pRaw of op.parameters as Array<Record<string, unknown>>) {
          if (pRaw.in === "query") {
            params.push(createEmptyKv(String(pRaw.name ?? ""), "", Boolean(pRaw.required)));
          } else if (pRaw.in === "header") {
            headers.push(createEmptyKv(String(pRaw.name ?? ""), "", Boolean(pRaw.required)));
          }
        }
      }
      const list = folderMap.get(tag) ?? [];
      list.push({
        name: String(op.summary ?? op.operationId ?? `${upper} ${pathKey}`),
        method: upper,
        url: `${baseUrl}${pathKey}`,
        params,
        headers,
        auth: createDefaultAuth("inherit"),
        body: createDefaultBody(),
        tests: [],
        extracts: [],
        options: createDefaultOptions(),
      });
      folderMap.set(tag, list);
    }
  }

  return {
    name: String(info.title ?? "OpenAPI 导入"),
    description: String(info.description ?? ""),
    auth: createDefaultAuth("inherit"),
    headers: [],
    folders: Array.from(folderMap.entries()).map(([tag, reqs]) => ({
      name: tag,
      auth: createDefaultAuth("inherit"),
      headers: [],
      folders: [],
      requests: reqs,
    })),
    requests: [],
  };
}

/** 自动识别 Hoppscotch / Postman v2.1 / OpenAPI 3.0 JSON 并转换为导入载荷。 */
export function parseImportDocument(rawJson: string): {
  format: "hoppscotch" | "postman" | "openapi";
  payload: HttpImportPayload;
} {
  let parsed: unknown;
  try {
    parsed = JSON.parse(rawJson);
  } catch {
    throw new Error("导入内容不是有效的 JSON 格式");
  }

  if (Array.isArray(parsed)) {
    return {
      format: "hoppscotch",
      payload: {
        collections: parsed.map((n) => parseHoppscotchNode(n as Record<string, unknown>)),
      },
    };
  }
  if (!parsed || typeof parsed !== "object") {
    throw new Error("不支持的 JSON 导入结构");
  }
  const obj = parsed as Record<string, unknown>;
  if (obj.openapi || obj.swagger) {
    return {
      format: "openapi",
      payload: { collections: [parseOpenApiDoc(obj)] },
    };
  }
  const info = obj.info as Record<string, unknown> | undefined;
  if (info && (String(info.schema ?? "").includes("getpostman") || Array.isArray(obj.item))) {
    const sub = parsePostmanItems((obj.item ?? []) as Array<Record<string, unknown>>);
    return {
      format: "postman",
      payload: {
        collections: [
          {
            name: String(info.name ?? "Postman 导入"),
            description: String(info.description ?? ""),
            auth: mapImportedAuth(obj.auth as Record<string, unknown> | undefined),
            headers: [],
            folders: sub.folders,
            requests: sub.requests,
          },
        ],
      },
    };
  }
  if (Array.isArray(obj.requests) || Array.isArray(obj.folders)) {
    return {
      format: "hoppscotch",
      payload: { collections: [parseHoppscotchNode(obj)] },
    };
  }
  throw new Error("未识别出 Hoppscotch、Postman 或 OpenAPI 集合格式");
}

/** 导出为 Hoppscotch 兼容 JSON（自动脱敏认证敏感值）。 */
export function exportHoppscotchCollection(
  collectionId: string,
  collections: HttpCollection[],
  requests: HttpSavedRequest[],
): Record<string, unknown> {
  const col = collections.find((c) => c.id === collectionId);
  if (!col) throw new Error("未找到要导出的集合");

  const buildNode = (c: HttpCollection): Record<string, unknown> => ({
    v: 1,
    name: c.name,
    folders: collections.filter((x) => x.parentId === c.id).map(buildNode),
    requests: requests
      .filter((r) => r.collectionId === c.id)
      .map((r) => ({
        v: "1",
        name: r.name,
        method: r.method,
        endpoint: r.url,
        params: r.params.map((p) => ({
          key: p.key,
          value: p.value,
          active: p.enabled,
          description: p.description,
        })),
        headers: r.headers.map((h) => ({
          key: h.key,
          value: h.value,
          active: h.enabled,
          description: h.description,
        })),
        auth: {
          authType: r.auth.kind === "api_key" ? "api-key" : r.auth.kind,
          authActive: r.auth.kind !== "none",
        },
        body: {
          contentType:
            r.body.kind === "json"
              ? "application/json"
              : r.body.kind === "form_urlencoded"
                ? "application/x-www-form-urlencoded"
                : r.body.kind === "raw"
                  ? r.body.contentType
                  : null,
          body: r.body.text,
        },
      })),
    auth: {
      authType: c.auth.kind === "api_key" ? "api-key" : c.auth.kind,
      authActive: c.auth.kind !== "none",
    },
    headers: c.headers.map((h) => ({
      key: h.key,
      value: h.value,
      active: h.enabled,
    })),
  });
  return buildNode(col);
}

/** 轻量 JSONPath 过滤，用于响应面板实时查询。 */
export function evaluateJsonPathFilter(jsonText: string, expr: string): string {
  const trimmed = expr.trim();
  if (!trimmed || trimmed === "$") return jsonText;
  let cur: unknown;
  try {
    cur = JSON.parse(jsonText);
  } catch {
    return "响应内容不是有效 JSON";
  }
  const path = trimmed.startsWith("$") ? trimmed.slice(1) : trimmed;
  let i = 0;
  while (i < path.length) {
    if (path[i] === ".") {
      i++;
      const start = i;
      while (i < path.length && path[i] !== "." && path[i] !== "[") i++;
      const key = path.slice(start, i).trim();
      if (!key) continue;
      if (key === "length") {
        if (Array.isArray(cur) || typeof cur === "string") cur = cur.length;
        else if (cur && typeof cur === "object") cur = Object.keys(cur).length;
        else return "（未匹配）";
        break;
      }
      if (cur && typeof cur === "object" && key in (cur as Record<string, unknown>)) {
        cur = (cur as Record<string, unknown>)[key];
      } else {
        return "（未匹配）";
      }
    } else if (path[i] === "[") {
      const close = path.indexOf("]", i + 1);
      if (close === -1) return "JSONPath 语法无效";
      const inner = path.slice(i + 1, close).trim();
      i = close + 1;
      if (
        (inner.startsWith("'") && inner.endsWith("'")) ||
        (inner.startsWith('"') && inner.endsWith('"'))
      ) {
        const key = inner.slice(1, -1);
        if (cur && typeof cur === "object" && key in (cur as Record<string, unknown>)) {
          cur = (cur as Record<string, unknown>)[key];
        } else {
          return "（未匹配）";
        }
      } else {
        const idx = Number.parseInt(inner, 10);
        if (Array.isArray(cur) && Number.isInteger(idx) && idx >= 0 && idx < cur.length) {
          cur = cur[idx];
        } else {
          return "（未匹配）";
        }
      }
    } else {
      const start = i;
      while (i < path.length && path[i] !== "." && path[i] !== "[") i++;
      const key = path.slice(start, i).trim();
      if (cur && typeof cur === "object" && key in (cur as Record<string, unknown>)) {
        cur = (cur as Record<string, unknown>)[key];
      } else {
        return "（未匹配）";
      }
    }
  }
  return typeof cur === "string" ? JSON.stringify(cur) : JSON.stringify(cur, null, 2);
}

export interface JsonToken {
  type: "plain" | "key" | "string" | "number" | "boolean" | "null";
  text: string;
}

/** 将格式化 JSON 拆分为安全 Token 数组（避免使用 dangerouslySetInnerHTML）。 */
export function tokenizeJsonPretty(jsonText: string): JsonToken[] {
  const re =
    /("(?:\\u[a-fA-F0-9]{4}|\\[^u]|[^\\"])*"(\s*:)?|\b(?:true|false)\b|\bnull\b|-?\d+(?:\.\d*)?(?:[eE][+-]?\d+)?)/g;
  const tokens: JsonToken[] = [];
  let lastIdx = 0;
  for (const match of jsonText.matchAll(re)) {
    const idx = match.index ?? 0;
    if (idx > lastIdx) {
      tokens.push({ type: "plain", text: jsonText.slice(lastIdx, idx) });
    }
    const raw = match[0];
    if (raw.startsWith('"')) {
      tokens.push({ type: raw.endsWith(":") ? "key" : "string", text: raw });
    } else if (raw === "true" || raw === "false") {
      tokens.push({ type: "boolean", text: raw });
    } else if (raw === "null") {
      tokens.push({ type: "null", text: raw });
    } else {
      tokens.push({ type: "number", text: raw });
    }
    lastIdx = idx + raw.length;
  }
  if (lastIdx < jsonText.length) {
    tokens.push({ type: "plain", text: jsonText.slice(lastIdx) });
  }
  return tokens;
}
