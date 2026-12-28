import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { Agents, Skills, KnowledgePage } from "./Resources";
import McpSettings from "./McpSettings";
import MobileSettings from "./MobileSettings";
import GeneralSettings from "./GeneralSettings";
import MailSettings from "./MailSettings";
import DingCalendarSettings from "./DingCalendarSettings";
import AgentHubSettings from "./agent-hub/AgentHubSettings";
import MeetingSpeechSettings from "./meetings/MeetingSpeechSettings";
import { openUrl } from "@tauri-apps/plugin-opener";
import BackupSettings from "./BackupSettings";
import {
  Plus,
  Settings2,
  Server,
  Database,
  Download,
  RefreshCw,
  Trash2,
  Pencil,
} from "lucide-react";
import { api, command } from "../lib/api";
import { isSyncBusyError, retryWhileSyncing } from "../lib/sync-retry";
import type {
  PageProps,
  Provider,
  Model,
  Connection,
  StorageInfo,
} from "../lib/types";
import Modal from "../components/Modal";
import GlassSelect from "../components/GlassSelect";
import ZentaoConnectionDialog from "../components/ZentaoConnectionDialog";
import ProviderModelsDialog from "../components/ProviderModelsDialog";
import ModelCapability from "../components/ModelCapability";
import "./model-actions.css";

export default function Settings({
  data,
  refresh,
  notify,
  info,
  onInfo,
  search = "",
  mobileShortcut,
}: PageProps & {
  info: StorageInfo;
  onInfo: (next?: StorageInfo) => Promise<unknown>;
  search?: string;
  mobileShortcut?: { shown: boolean; toggle: () => void };
}) {
  const [params, setParams] = useSearchParams();
  const [catalogProvider, setCatalogProvider] = useState<Provider | null>(null);
  const [providerBusy, setProviderBusy] = useState(false);
  const providerInFlight = useRef(false);
  const modelInFlight = useRef(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [modelBusy, setModelBusy] = useState(false);
  const [removeModel, setRemoveModel] = useState<Model | null>(null);
  const [removeError, setRemoveError] = useState("");
  async function toggleModel(value: Model) {
    if (modelInFlight.current) return;
    modelInFlight.current = true;
    setModelBusy(true);
    try {
      await api.save("model", { ...value, enabled: !value.enabled });
      await refresh();
    } catch (error) {
      notify((error as Error).message);
    } finally {
      modelInFlight.current = false;
      setModelBusy(false);
    }
  }
  async function confirmModelRemoval() {
    if (!removeModel || modelInFlight.current) return;
    modelInFlight.current = true;
    setModelBusy(true);
    setRemoveError("");
    try {
      await api.remove("model", removeModel.id, removeModel.revision);
      setRemoveModel(null);
      await refresh();
      notify("模型已删除");
    } catch (error) {
      setRemoveError((error as Error).message);
      notify((error as Error).message);
    } finally {
      modelInFlight.current = false;
      setModelBusy(false);
    }
  }
  const [provider, setProvider] = useState<Provider | null>(null),
    [model, setModel] = useState<Model | null>(null),
    [secret, setSecret] = useState(""),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  const [zentaoSaving, setZentaoSaving] = useState(false);
  const [zentaoFormVersion, setZentaoFormVersion] = useState(0);
  const [newZentao] = useState<Connection>(() => ({
    id: crypto.randomUUID(),
    name: "公司禅道",
    baseUrl: "",
    apiVersion: "v1",
    enabled: true,
    managementEnabled: false,
  }));
  const zentao = data.connections[0] || newZentao;
  const tabs = [
    ["zentao", "禅道连接"],
    ["models", "大模型管理"],
    ["meeting-speech", "会议语音"],
    ["mobile", "移动端连接"],
    ["mail", "邮箱设置"],
    ["ding-calendar", "钉钉日历"],
    ["agents", "Agent"],
    ["agent-hub", "AI 提供商账户"],
    ["knowledge", "知识库"],
    ["skills", "技能"],
    ["mcp", "MCP"],
    ["storage", "数据与备份"],
    ["general", "通用设置"],
    ["about", "关于"],
  ];
  const tab = tabs.some(([key]) => key === params.get("tab"))
    ? params.get("tab")!
    : "zentao";
  const setTab = (key: string) => setParams({ tab: key });
  useEffect(() => {
    document
      .getElementById(`settings-tab-${tab}`)
      ?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [tab]);
  const [checks, setChecks] = useState<Record<string, { state: "pending" | "done" | "expired"; message: string }>>({});
  function checkKey(p: Provider, m?: Model) {
    return JSON.stringify([info.workspaceId, p.id, p.revision, m?.id, m?.revision]);
  }
  function checkResult(p: Provider, m?: Model) {
    const result = checks[checkKey(p, m)];
    return result && (
      <div role="status" className="connection-result">
        <span className={`tag ${result.state}`}>{result.message}</span>
      </div>
    );
  }
  async function testConnection(p: Provider, m?: Model) {
    const key = checkKey(p, m);
    const label = m?.name ?? p.name;
    setChecks(prev => ({ ...prev, [key]: { state: "pending", message: "正在测试连接…" } }));
    const started = performance.now();
    try {
      const detail = await command<string>("provider_test", { providerId: p.id, modelId: m?.id });
      if (!mounted.current) return;
      const message = `连接成功 · ${Math.round(performance.now() - started)} ms · ${detail}`;
      setChecks(prev => ({ ...prev, [key]: { state: "done", message } }));
      notify(`${label}：${message}`);
    } catch (error) {
      if (!mounted.current) return;
      const reason = error instanceof Error ? error.message : String(error);
      const message = m?.capability === "speech" ? reason : `测试失败 · ${reason}`;
      setChecks(prev => ({ ...prev, [key]: { state: "expired", message } }));
      notify(`${label}：${message}`);
    }
  }
  function configureProvider(value?: Provider) {
    setSecret("");
    setError("");
    setProvider(value ?? {
      id: crypto.randomUUID(),
      name: "",
      baseUrl: "https://api.openai.com/v1",
      protocol: "openai-completions",
      enabled: true,
    });
  }
  async function storeProvider(e: React.FormEvent) {
    e.preventDefault();
    if (providerInFlight.current) return;
    const fetchModels =
      (e.nativeEvent as SubmitEvent).submitter?.getAttribute("value") ===
      "models";
    providerInFlight.current = true;
    setProviderBusy(true);
    setError("");
    try {
      const p = await command<Provider>("save_provider", {
        value: provider!,
        secret: secret || null,
      });
      // 配置与新密钥已在同一数据库事务提交；立即接收 revision，避免重试重复创建。
      setProvider(p);
      setSecret("");
      try {
        await refresh();
      } catch {
        notify("供应商已保存，页面刷新失败，请稍后刷新。");
      }
      if (fetchModels) setCatalogProvider(p);
      else setProvider(null);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      providerInFlight.current = false;
      setProviderBusy(false);
    }
  }
  return (
    <>
      <div className="tabs settings-tabs" role="tablist" aria-label="设置分类">
        {tabs.map(([key, name]) => (
          <button
            role="tab"
            id={`settings-tab-${key}`}
            aria-controls={`settings-panel-${key}`}
            tabIndex={tab === key ? 0 : -1}
            aria-selected={tab === key}
            key={key}
            className={tab === key ? "active" : ""}
            onClick={() => setTab(key)}
            onKeyDown={(event) => {
              if (
                !["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)
              )
                return;
              event.preventDefault();
              const current = tabs.findIndex(([id]) => id === key);
              const next =
                event.key === "Home"
                  ? 0
                  : event.key === "End"
                    ? tabs.length - 1
                    : (current +
                        (event.key === "ArrowRight" ? 1 : -1) +
                        tabs.length) %
                      tabs.length;
              setTab(tabs[next][0]);
              document.getElementById(`settings-tab-${tabs[next][0]}`)?.focus();
            }}
          >
            {name}
          </button>
        ))}
      </div>
      <div
        className="settings-panel"
        role="tabpanel"
        id={`settings-panel-${tab}`}
        aria-labelledby={`settings-tab-${tab}`}
      >
        {tab === "agents" && (
          <Agents
            data={data}
            refresh={refresh}
            notify={notify}
            search={search}
          />
        )}
        {tab === "agent-hub" && <AgentHubSettings notify={notify} />}
        {tab === "knowledge" && (
          <KnowledgePage
            data={data}
            refresh={refresh}
            notify={notify}
            search={search}
          />
        )}
        {tab === "skills" && (
          <Skills
            data={data}
            refresh={refresh}
            notify={notify}
            search={search}
          />
        )}
        {tab === "mcp" && (
          <McpSettings
            notify={notify}
            workspaceKey={`${info.workspaceId}:${info.dataRoot}`}
          />
        )}
        {tab === "models" && (
          <>
            <div className="section-heading">
              <h2>供应商与模型</h2>
              <button
                className="primary"
                onClick={() => configureProvider()}
              >
                <Plus size={15} />
                添加供应商
              </button>
            </div>
            {data.providers.map((p) => (
              <section className="provider-section" key={p.id}>
                <div className="section-heading">
                  <div>
                    <h2>
                      <Server size={18} />
                      {p.name}
                      <span
                        className={"tag " + (p.enabled ? "done" : "closed")}
                      >
                        {p.enabled ? "启用" : "停用"}
                      </span>
                    </h2>
                    <p>
                      {p.baseUrl} · {p.protocol}
                    </p>
                    {checkResult(p)}
                  </div>
                  <div className="actions">
                    <button
                      disabled={busy || checks[checkKey(p)]?.state === "pending"}
                      onClick={() => void testConnection(p)}
                    >
                      <RefreshCw size={14} />
                      {checks[checkKey(p)]?.state === "pending" ? "测试中…" : "测试连接"}
                    </button>
                    <button
                      onClick={() => configureProvider(p)}
                    >
                      <Settings2 size={14} />
                      配置
                    </button>
                    <button
                      onClick={() => {
                        setError("");
                        setModel({
                          id: crypto.randomUUID(),
                          providerId: p.id,
                          name: "",
                          remoteModelId: "",
                          capability: "chat",
                          enabled: true,
                        });
                      }}
                    >
                      <Plus size={14} />
                      模型
                    </button>
                  </div>
                </div>
                <div className="table-wrap">
                  <table>
                    <thead>
                      <tr>
                        <th>模型名称</th>
                        <th>模型 ID</th>
                        <th>能力</th>
                        <th>状态</th>
                        <th>操作</th>
                      </tr>
                    </thead>
                    <tbody>
                      {data.models
                        .filter((m) => m.providerId === p.id)
                        .map((m) => (
                          <tr key={m.id}>
                            <td>{m.name}{checkResult(p, m)}</td>
                            <td>{m.remoteModelId}</td>
                            <td>
                              {
                                {
                                  chat: "文本",
                                  vision: "视觉",
                                  embedding: "向量",
                                  speech: "语音",
                                }[m.capability]
                              }
                            </td>
                            <td>
                              <button
                                type="button"
                                className="model-status-switch"
                                role="switch"
                                aria-checked={m.enabled}
                                aria-label={`${m.name} 启用状态`}
                                disabled={busy || modelBusy}
                                onClick={() => void toggleModel(m)}
                              >
                                <span
                                  className="model-switch-track"
                                  aria-hidden="true"
                                >
                                  <span />
                                </span>
                                <span>{m.enabled ? "启用" : "禁用"}</span>
                              </button>
                            </td>
                            <td className="actions">
                              <button
                                disabled={busy || checks[checkKey(p, m)]?.state === "pending"}
                                onClick={() => void testConnection(p, m)}
                              >
                                {checks[checkKey(p, m)]?.state === "pending" ? "测试中…" : "测试"}
                              </button>
                              <button
                                className="icon-button"
                                title="编辑模型"
                                disabled={modelBusy}
                                onClick={() => {
                                  setError("");
                                  setModel(m);
                                }}
                              >
                                <Pencil size={15} />
                              </button>
                              <button
                                type="button"
                                className="icon-button danger"
                                title={`删除模型 ${m.name}`}
                                aria-label={`删除模型 ${m.name}`}
                                disabled={busy || modelBusy}
                                onClick={() => {
                                  setRemoveError("");
                                  setRemoveModel(m);
                                }}
                              >
                                <Trash2 className="danger" size={15} />
                              </button>
                            </td>
                          </tr>
                        ))}
                    </tbody>
                  </table>
                </div>
              </section>
            ))}
            {!data.providers.length && (
              <div className="empty">
                <Server />
                <p>尚未配置模型供应商</p>
              </div>
            )}
          </>
        )}
        {tab === "zentao" && (
          <>
            <div className="section-heading">
              <h2>禅道开源版 22.0</h2>
              <div className="actions">
                <button
                  disabled={busy || zentaoSaving || !zentao.revision}
                  onClick={async () => {
                    if (busy) return;
                    setBusy(true);
                    try {
                      const result = await retryWhileSyncing(
                        () =>
                          command("zentao_sync", { connectionId: zentao.id }),
                        { aborted: () => !mounted.current },
                      );
                      if (!mounted.current) return;
                      await refresh();
                      await onInfo();
                      if (!mounted.current) return;
                      if (typeof result === "string") notify(result, "statusbar");
                      else notify("操作完成", "statusbar");
                    } catch (e) {
                      if (!mounted.current && isSyncBusyError(e)) return;
                      if (mounted.current) notify((e as Error).message);
                    } finally {
                      if (mounted.current) setBusy(false);
                    }
                  }}
                >
                  <RefreshCw size={14} className={busy ? "icon-spin" : undefined} />
                  {busy ? "同步中…" : "同步项目与执行"}
                </button>
                <button
                  disabled={!zentao.revision || zentaoSaving}
                  onClick={() =>
                    openUrl(zentao.baseUrl).catch((e) => notify(String(e)))
                  }
                >
                  在禅道管理
                </button>
              </div>
            </div>
            <p className="muted">
                {!zentao.revision
                  ? "首次使用请登录并保存 · "
                  : zentao.rememberCredentials
                ? "已启用令牌失效自动登录 · "
                : "使用已保存令牌 · "}
              同步范围：我参与的项目、我负责的执行（含已关闭） ·{" "}
              {(zentao.syncIntervalMinutes ?? 5) === 0
                ? "自动同步已关闭"
                : `每 ${zentao.syncIntervalMinutes ?? 5} 分钟自动同步`}{" "}·{" "}
              {zentao.lastSync
                ? "最近同步 " + new Date(zentao.lastSync).toLocaleString()
                : "尚未同步"}{" "}
              ·{" "}
              {data.projects.filter((p) => p.connectionId === zentao.id).length}{" "}
              个项目
              {" · BUG 最近同步 "}
              {zentao.lastBugSync
                ? new Date(zentao.lastBugSync).toLocaleString()
                : "尚未同步"}
            </p>
            <ZentaoConnectionDialog
              inline
              key={`${info.workspaceId}:${zentao.id}:${zentaoFormVersion}`}
              connection={zentao}
              workspaceId={info.workspaceId}
              onClose={() => {}}
              onBusyChange={setZentaoSaving}
              onSaved={async () => {
                await refresh();
                setZentaoFormVersion((version) => version + 1);
                notify("禅道配置已保存");
              }}
            />
          </>
        )}
        {tab === "storage" && (
          <BackupSettings
            key={`${info.workspaceId}:${info.dataRoot}`}
            info={info}
            onRestored={onInfo}
            notify={notify}
          />
        )}
        {tab === "mail" && <MailSettings />}
        {tab === "mobile" && <MobileSettings shortcut={mobileShortcut} />}
        {tab === "meeting-speech" && (
          <MeetingSpeechSettings
            key={`${info.workspaceId}:${info.dataRoot}`}
            data={data}
            workspaceId={info.workspaceId}
            onConfigureProvider={configureProvider}
          />
        )}
        {tab === "ding-calendar" && (
          <DingCalendarSettings key={`${info.workspaceId}:${info.dataRoot}`} />
        )}
        {tab === "general" && <GeneralSettings />}
        {tab === "about" && (
          <section>
            <h2>栖点 · Perch</h2>
            <p>版本 {import.meta.env.DEV ? "dev" : info.version}</p>
            <p>Tauri · React · SQLite</p>
            <p className="muted">个人任务、项目、日历与 AI 工作空间</p>
          </section>
        )}
      </div>
      {catalogProvider && (
        <ProviderModelsDialog
          key={catalogProvider.id}
          provider={catalogProvider}
          models={data.models}
          onClose={() => setCatalogProvider(null)}
          onSaved={async ({ added, skipped }) => {
            await refresh();
            notify(
              `已添加 ${added} 个模型${skipped ? `，跳过 ${skipped} 个已有模型` : ""}`,
            );
            setProvider(null);
          }}
        />
      )}
      {provider && !catalogProvider && (
        <Modal
          title="供应商配置"
          busy={providerBusy}
          onClose={() => setProvider(null)}
        >
          <form onSubmit={storeProvider}>
            <fieldset
              className="form-grid provider-form-fields"
              disabled={providerBusy}
            >
              <label>
                名称
                <input
                  required
                  value={provider.name}
                  onChange={(e) =>
                    setProvider({ ...provider, name: e.target.value })
                  }
                />
              </label>
              <label>
                API 根地址
                <input
                  required
                  type="url"
                  value={provider.baseUrl}
                  onChange={(e) =>
                    setProvider({ ...provider, baseUrl: e.target.value })
                  }
                />
              </label>
              <label>
                协议
                <GlassSelect
                  aria-label="供应商协议"
                  disabled={providerBusy}
                  value={provider.protocol}
                  onValueChange={(protocol) =>
                    setProvider({
                      ...provider,
                      protocol: protocol as Provider["protocol"],
                    })
                  }
                  options={[
                    {
                      value: "openai-completions",
                      label: "OpenAI Chat Completions",
                    },
                    { value: "openai-responses", label: "OpenAI Responses" },
                    {
                      value: "anthropic-messages",
                      label: "Anthropic Messages",
                    },
                  ]}
                />
              </label>
              <label>
                API Key
                <input
                  type="password"
                  autoComplete="new-password"
                  value={secret}
                  placeholder="留空保留现有密钥"
                  onChange={(e) => setSecret(e.target.value)}
                />
              </label>
              <label className="check-label">
                <input
                  type="checkbox"
                  checked={provider.enabled}
                  onChange={(e) =>
                    setProvider({ ...provider, enabled: e.target.checked })
                  }
                />
                启用供应商
              </label>
              <p className="muted">
                拉取前会保存当前配置；API Key
                留空可保留原密钥，本地免密服务可直接留空。密钥加密保存在本地数据库中，重启后无需重复输入；备份仅包含密文，不包含本机主密钥。
                旧版本已存于系统钥匙串的模型密钥不会自动读取，升级后需重新输入一次。
              </p>
              {error && (
                <p className="error" role="alert">
                  {error}
                </p>
              )}
              <footer>
                {provider.revision && (
                  <button
                    type="button"
                    className="danger"
                    onClick={async () => {
                      if (confirm("删除供应商？有关联时会禁止删除。"))
                        try {
                          await api.remove(
                            "provider",
                            provider.id,
                            provider.revision,
                          );
                          await refresh();
                          setProvider(null);
                        } catch (e) {
                          setError((e as Error).message);
                        }
                    }}
                  >
                    <Trash2 className="danger" size={15} />
                    删除
                  </button>
                )}
                <button type="submit" value="models">
                  <Download size={15} />
                  {providerBusy ? "正在保存…" : "保存并拉取模型"}
                </button>
                <button type="submit" className="primary">
                  保存
                </button>
              </footer>
            </fieldset>
          </form>
        </Modal>
      )}
      {model && (
        <Modal title="模型配置" onClose={() => setModel(null)}>
          <form
            className="form-grid"
            onSubmit={async (e) => {
              e.preventDefault();
              try {
                await api.save("model", model);
                await refresh();
                setModel(null);
              } catch (e) {
                setError((e as Error).message);
              }
            }}
          >
            <label>
              显示名称
              <input
                required
                value={model.name}
                onChange={(e) => setModel({ ...model, name: e.target.value })}
              />
            </label>
            <label>
              远端模型 ID
              <input
                required
                value={model.remoteModelId}
                onChange={(e) =>
                  setModel({ ...model, remoteModelId: e.target.value })
                }
              />
            </label>
            <div>
              <p>模型类型</p>
              <ModelCapability
                value={model.capability}
                onValueChange={(capability) =>
                  setModel({
                    ...model,
                    capability: capability as Model["capability"],
                  })
                }
              />
            </div>
            {model.capability === "speech" && (
              <label>
                语音转录能力
                <GlassSelect
                  value={model.speechMode || "transcription"}
                  onValueChange={(speechMode) => setModel({ ...model, speechMode: speechMode as Model["speechMode"] })}
                  options={[
                    { value: "transcription", label: "普通转录" },
                    { value: "diarization", label: "转录并识别说话人" },
                  ]}
                  aria-label="语音转录能力"
                />
                <small className="muted">使用 OpenAI 兼容语音接口。说话人识别需服务支持 diarized_json，例如 gpt-4o-transcribe-diarize；普通 Whisper 模型请选择普通转录。</small>
              </label>
            )}
            <label className="check-label">
              <input
                type="checkbox"
                checked={model.enabled}
                onChange={(e) =>
                  setModel({ ...model, enabled: e.target.checked })
                }
              />
              启用模型
            </label>
            {error && <p className="error">{error}</p>}
            <footer>
              {model.revision && (
                <button
                  type="button"
                  className="danger"
                  onClick={async () => {
                    if (confirm("删除此模型？"))
                      try {
                        await api.remove("model", model.id, model.revision);
                        await refresh();
                        setModel(null);
                      } catch (e) {
                        setError((e as Error).message);
                      }
                  }}
                >
                  <Trash2 className="danger" size={15} />
                  删除
                </button>
              )}
              <button className="primary">保存</button>
            </footer>
          </form>
        </Modal>
      )}
      {removeModel && (
        <Modal
          title="删除模型"
          busy={modelBusy}
          onClose={() => setRemoveModel(null)}
        >
          <p>确定删除“{removeModel.name}”？此操作仅移除本地模型配置。</p>
          <p className="muted">
            如果模型正在被 Agent
            或知识库引用，请先更换它们使用的模型；也可以仅禁用此模型。
          </p>
          {removeError && (
            <p className="error" role="alert">
              {removeError}
            </p>
          )}
          <footer>
            <button
              type="button"
              disabled={modelBusy}
              onClick={() => setRemoveModel(null)}
            >
              取消
            </button>
            <button
              type="button"
              className="danger"
              disabled={modelBusy}
              onClick={() => void confirmModelRemoval()}
            >
              {modelBusy ? "删除中…" : "确认删除"}
            </button>
          </footer>
        </Modal>
      )}
    </>
  );
}
