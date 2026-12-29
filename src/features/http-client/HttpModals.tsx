import { useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { Copy, FileUp } from "lucide-react";
import GlassSelect from "../../components/GlassSelect";
import Modal from "../../components/Modal";
import { native } from "../../lib/api";
import {
  CODE_SNIPPET_LANGS,
  generateCodeSnippet,
  parseCurlCommand,
  parseImportDocument,
  type CodeSnippetLang,
  type HttpAuth,
  type HttpAuthKind,
  type HttpCollection,
  type HttpImportPayload,
  type HttpKvItem,
  type HttpRequestSnapshot,
} from "../../lib/http-client";
import { KeyValueEditor } from "./KeyValueEditor";

export function SaveRequestModal({
  initialName,
  initialCollectionId,
  collections,
  onSave,
  onClose,
}: {
  initialName: string;
  initialCollectionId: string | null;
  collections: HttpCollection[];
  onSave: (name: string, collectionId: string | null) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(initialName || "未命名请求");
  const [collectionId, setCollectionId] = useState(initialCollectionId ?? "__root__");

  const options = useMemo(
    () => [
      { value: "__root__", label: "（不归属集合）" },
      ...collections.map((c) => ({ value: c.id, label: c.name })),
    ],
    [collections],
  );

  return (
    <Modal title="保存请求" onClose={onClose}>
      <div className="hc-modal-form">
        <label className="tool-field">
          请求名称
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="例如：获取用户信息"
            autoFocus
          />
        </label>
        <div className="tool-field">
          <span>所属集合</span>
          <GlassSelect
            aria-label="选择所属集合"
            options={options}
            value={collectionId}
            onValueChange={setCollectionId}
          />
        </div>
        <div className="hc-modal-actions">
          <button type="button" onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className="primary"
            disabled={!name.trim()}
            onClick={() =>
              onSave(name.trim(), collectionId === "__root__" ? null : collectionId)
            }
          >
            保存
          </button>
        </div>
      </div>
    </Modal>
  );
}

export function CollectionSettingsModal({
  collection,
  onSave,
  onClose,
}: {
  collection: HttpCollection;
  onSave: (name: string, description: string, auth: HttpAuth, headers: HttpKvItem[]) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState(collection.name);
  const [description, setDescription] = useState(collection.description);
  const [auth, setAuth] = useState<HttpAuth>(collection.auth);
  const [headers, setHeaders] = useState<HttpKvItem[]>(collection.headers);

  return (
    <Modal title="集合设置（认证与公共头）" wide onClose={onClose}>
      <div className="hc-modal-form">
        <div className="hc-modal-grid2">
          <label className="tool-field">
            集合名称
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
            />
          </label>
          <label className="tool-field">
            说明
            <input
              type="text"
              value={description}
              onChange={(e) => setDescription(e.target.value)}
              placeholder="可选备注"
            />
          </label>
        </div>

        <div className="tool-field">
          <span>集合级认证（子请求默认继承，加密存储）</span>
          <AuthFields auth={auth} onChange={setAuth} allowInherit={false} />
        </div>

        <div className="tool-field">
          <span>公共请求头（自动注入该集合及子文件夹请求）</span>
          <KeyValueEditor
            items={headers}
            onChange={setHeaders}
            keyPlaceholder="Header 名称"
            headerAutocomplete
          />
        </div>

        <div className="hc-modal-actions">
          <button type="button" onClick={onClose}>
            取消
          </button>
          <button
            type="button"
            className="primary"
            disabled={!name.trim()}
            onClick={() => onSave(name.trim(), description, auth, headers)}
          >
            保存设置
          </button>
        </div>
      </div>
    </Modal>
  );
}

export function AuthFields({
  auth,
  onChange,
  allowInherit = true,
}: {
  auth: HttpAuth;
  onChange: (next: HttpAuth) => void;
  allowInherit?: boolean;
}) {
  const options = [
    ...(allowInherit ? [{ value: "inherit", label: "继承所属集合" }] : []),
    { value: "none", label: "无认证" },
    { value: "bearer", label: "Bearer Token" },
    { value: "basic", label: "Basic Auth" },
    { value: "api_key", label: "API Key" },
    { value: "oauth2", label: "OAuth 2.0 Token" },
  ];

  return (
    <div className="hc-auth-box">
      <div className="hc-auth-type">
        <GlassSelect
          aria-label="认证方式"
          options={options}
          value={auth.kind}
          onValueChange={(val) => onChange({ ...auth, kind: val as HttpAuthKind })}
        />
      </div>

      {auth.kind === "bearer" && (
        <div className="hc-auth-fields">
          <label className="tool-field">
            Token
            <input
              type="password"
              value={auth.token}
              placeholder="输入 Bearer Token 或 <<token>>"
              onChange={(e) => onChange({ ...auth, token: e.target.value })}
            />
          </label>
          <label className="tool-field">
            前缀（可选）
            <input
              type="text"
              value={auth.prefix}
              placeholder="默认 Bearer"
              onChange={(e) => onChange({ ...auth, prefix: e.target.value })}
            />
          </label>
        </div>
      )}

      {auth.kind === "oauth2" && (
        <div className="hc-auth-fields">
          <label className="tool-field">
            Access Token
            <input
              type="password"
              value={auth.token}
              placeholder="输入 OAuth2 Access Token 或 <<accessToken>>"
              onChange={(e) => onChange({ ...auth, token: e.target.value })}
            />
          </label>
          <label className="tool-field">
            Header 前缀
            <input
              type="text"
              value={auth.prefix}
              placeholder="默认 Bearer"
              onChange={(e) => onChange({ ...auth, prefix: e.target.value })}
            />
          </label>
        </div>
      )}

      {auth.kind === "basic" && (
        <div className="hc-auth-fields">
          <label className="tool-field">
            用户名
            <input
              type="text"
              value={auth.username}
              onChange={(e) => onChange({ ...auth, username: e.target.value })}
            />
          </label>
          <label className="tool-field">
            密码
            <input
              type="password"
              value={auth.password}
              onChange={(e) => onChange({ ...auth, password: e.target.value })}
            />
          </label>
        </div>
      )}

      {auth.kind === "api_key" && (
        <div className="hc-auth-fields is-three">
          <label className="tool-field">
            键名
            <input
              type="text"
              value={auth.apiKeyName}
              placeholder="例如 X-API-Key"
              onChange={(e) => onChange({ ...auth, apiKeyName: e.target.value })}
            />
          </label>
          <label className="tool-field">
            键值
            <input
              type="password"
              value={auth.apiKeyValue}
              placeholder="输入密钥或 <<apiKey>>"
              onChange={(e) => onChange({ ...auth, apiKeyValue: e.target.value })}
            />
          </label>
          <div className="tool-field">
            <span>位置</span>
            <GlassSelect
              aria-label="API Key 携带位置"
              options={[
                { value: "header", label: "Header" },
                { value: "query", label: "Query 参数" },
              ]}
              value={auth.apiKeyIn}
              onValueChange={(val) =>
                onChange({ ...auth, apiKeyIn: val === "query" ? "query" : "header" })
              }
            />
          </div>
        </div>
      )}

      {auth.kind === "inherit" && (
        <p className="hc-auth-hint">将沿所属集合与上级文件夹继承首个非继承认证配置。</p>
      )}
    </div>
  );
}

export function CodeGeneratorModal({
  request,
  envMap,
  onClose,
  notify,
}: {
  request: HttpRequestSnapshot;
  envMap: Record<string, string>;
  onClose: () => void;
  notify: (text: string) => void;
}) {
  const [lang, setLang] = useState<CodeSnippetLang>("curl");
  const [expandVars, setExpandVars] = useState(false);

  const code = useMemo(
    () => generateCodeSnippet(request, lang, envMap, expandVars),
    [envMap, expandVars, lang, request],
  );

  const handleCopy = async () => {
    try {
      await navigator.clipboard.writeText(code);
      notify("代码片段已复制");
    } catch {
      notify("复制失败");
    }
  };

  return (
    <Modal title="生成请求代码" wide onClose={onClose}>
      <div className="hc-code-toolbar">
        <div className="hc-code-lang">
          <GlassSelect
            aria-label="选择目标语言"
            options={CODE_SNIPPET_LANGS.map((l) => ({ value: l.value, label: l.label }))}
            value={lang}
            onValueChange={(val) => setLang(val as CodeSnippetLang)}
          />
        </div>
        <label className="hc-inline-check">
          <input
            type="checkbox"
            checked={expandVars}
            onChange={(e) => setExpandVars(e.target.checked)}
          />
          <span>展开非敏感环境变量</span>
        </label>
        <button type="button" className="primary" onClick={() => void handleCopy()}>
          <Copy size={13} aria-hidden="true" />
          复制代码
        </button>
      </div>
      <pre className="hc-code-pre">{code}</pre>
    </Modal>
  );
}

export function ImportModal({
  onImportCurl,
  onImportCollections,
  onClose,
}: {
  onImportCurl: (req: HttpRequestSnapshot) => void;
  onImportCollections: (payload: HttpImportPayload, format: string) => void;
  onClose: () => void;
}) {
  const [mode, setMode] = useState<"curl" | "json">("curl");
  const [text, setText] = useState("");
  const [error, setError] = useState<string | null>(null);

  const handlePickJsonFile = async () => {
    if (!native) return;
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "JSON", extensions: ["json"] }],
      title: "选择集合文件",
    });
    if (typeof picked !== "string") return;
    try {
      const resp = await fetch(`asset://localhost/${encodeURIComponent(picked)}`);
      if (!resp.ok) throw new Error("无法读取文件，请直接粘贴 JSON 内容");
      setText(await resp.text());
      setMode("json");
      setError(null);
    } catch {
      setError("请直接将 JSON 文件内容粘贴到下方文本框中");
    }
  };

  const handleSubmit = () => {
    setError(null);
    const trimmed = text.trim();
    if (!trimmed) {
      setError("请先粘贴要导入的内容");
      return;
    }
    try {
      if (mode === "curl") {
        onImportCurl(parseCurlCommand(trimmed));
      } else {
        const res = parseImportDocument(trimmed);
        onImportCollections(res.payload, res.format);
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  };

  return (
    <Modal title="导入请求 / 集合" wide onClose={onClose}>
      <div className="hc-modal-form">
        <div className="hc-import-tabs">
          <button
            type="button"
            className={mode === "curl" ? "is-active" : undefined}
            onClick={() => {
              setMode("curl");
              setError(null);
            }}
          >
            cURL 命令
          </button>
          <button
            type="button"
            className={mode === "json" ? "is-active" : undefined}
            onClick={() => {
              setMode("json");
              setError(null);
            }}
          >
            Hoppscotch / Postman / OpenAPI JSON
          </button>
          {mode === "json" && (
            <button type="button" onClick={() => void handlePickJsonFile()}>
              <FileUp size={13} aria-hidden="true" />
              读取文件
            </button>
          )}
        </div>
        <textarea
          className="hc-import-textarea"
          value={text}
          onChange={(e) => setText(e.target.value)}
          spellCheck={false}
          placeholder={
            mode === "curl"
              ? "curl -X POST 'https://api.example.com/v1/items' -H 'Authorization: Bearer xxx' -d '{\"name\":\"demo\"}'"
              : "粘贴 Hoppscotch Collection、Postman v2.1 或 OpenAPI 3.0 JSON 内容…"
          }
        />
        {error && (
          <div className="hc-inline-error" role="alert">
            {error}
          </div>
        )}
        <div className="hc-modal-actions">
          <button type="button" onClick={onClose}>
            取消
          </button>
          <button type="button" className="primary" onClick={handleSubmit}>
            确认导入
          </button>
        </div>
      </div>
    </Modal>
  );
}
