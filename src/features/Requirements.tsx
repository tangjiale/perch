import { useCallback, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, ArrowUpRight, Inbox, Plus, Trash2 } from "lucide-react";
import { useNavigate } from "react-router-dom";
import GlassSelect from "../components/GlassSelect";
import Modal from "../components/Modal";
import { RequirementContent } from "../components/RequirementContent";
import { api, native } from "../lib/api";
import type { PageProps, Requirement, RequirementAttachment, RequirementDraft, RequirementSummary } from "../lib/types";
import "./requirements.css";

type Props = PageProps & {
  workspaceId: string;
  search: string;
  onConvert: (requirement: Requirement) => void;
};
function loadFailure(error: Error) {
  if (/no such (column|table)/i.test(error.message))
    return "需求池数据库结构不完整，请升级并重启栖点。";
  if (/database is (locked|busy)/i.test(error.message))
    return "数据库正在使用中，请稍后重试。";
  if (/command .*not found/i.test(error.message))
    return "当前桌面版本缺少需求池接口，请重启更新后的栖点。";
  if (error.message.startsWith("工作空间已切换")) return error.message;
  return "需求加载失败，请重试。";
}

const priorities = { high: "高", normal: "普通", low: "低" };
const priorityOptions = Object.entries(priorities).map(([value, label]) => ({ value, label }));
const statuses = { all: "全部", pending: "待转换", converted: "已转换" };
const createdTime = new Intl.DateTimeFormat("zh-CN", {
  year: "numeric", month: "2-digit", day: "2-digit", hour: "2-digit", minute: "2-digit",
});

// 关联任务删除后仍保留转换历史。
function converted(item: Pick<Requirement, "convertedAt" | "taskId">) {
  return item.convertedAt != null || !!item.taskId;
}

export default function Requirements({ data, workspaceId, search, notify, onConvert }: Props) {
  const client = useQueryClient();
  const navigate = useNavigate();
  const queryKey = ["requirements", workspaceId];
  const query = useQuery<RequirementSummary[]>({
    queryKey,
    enabled: native && !!workspaceId,
    queryFn: () => api.listRequirements(workspaceId),
  });
  const [status, setStatus] = useState("pending");
  const [project, setProject] = useState("");
  const [priority, setPriority] = useState("");
  const [detail, setDetail] = useState<Requirement | null>(null);
  const [mediaBusy, setMediaBusy] = useState(false);
  const [draft, setDraft] = useState<RequirementDraft | null>(null);
  const [removing, setRemoving] = useState<RequirementSummary | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const changeDescription = useCallback((description: string) => {
    setDraft(current => current && { ...current, description });
  }, []);
  const changeAttachments = useCallback((attachments: RequirementAttachment[]) => {
    setDraft(current => current && { ...current, attachments });
  }, []);

  const projects = data.projects.map(({ id, name, source }) => ({
    value: id, label: source === "zentao" ? `${name} · 禅道项目` : name,
  }));
  const names = new Map(projects.map(({ value, label }) => [value, label]));
  const linkedTasks = new Set(data.tasks.map(task => task.id));
  const keyword = search.trim().toLowerCase();
  const matches = (query.data ?? []).filter(item => {
    if (priority && item.priority !== priority) return false;
    if (project && (item.projectId || "none") !== project) return false;
    return !keyword || [item.title, item.summary, names.get(item.projectId ?? "")]
      .some(text => text?.toLowerCase().includes(keyword));
  });
  const done = matches.filter(converted).length;
  const counts = { all: matches.length, pending: matches.length - done, converted: done };
  const visible = matches.filter(item => status === "all" || converted(item) === (status === "converted"));

  async function load(item: RequirementSummary, convert: boolean) {
    if (busy) return;
    setBusy(true);
    try {
      const current = await api.getRequirement(workspaceId, item.id);
      if (convert) onConvert(current);
      else setDetail(current);
    } catch (cause) {
      notify(cause instanceof Error ? cause.message : "读取需求失败，请刷新重试。");
      void client.invalidateQueries({ queryKey });
    } finally {
      setBusy(false);
    }
  }

  function close() {
    if (mediaBusy) return;
    setDetail(null);
    setDraft(null);
    setRemoving(null);
    setError("");
  }

  function edit(item?: Requirement) {
    setDetail(null);
    setDraft({
      id: item?.id ?? crypto.randomUUID(),
      revision: item?.revision ?? 0,
      title: item?.title ?? "",
      description: item?.description ?? "",
      attachments: item?.attachments ?? [],
      priority: item?.priority ?? "normal",
      projectId: item?.projectId ?? null,
      estimatedStart: item?.estimatedStart ?? null,
    });
  }

  async function submit() {
    if (!native || busy || mediaBusy) return;
    setBusy(true);
    setError("");
    try {
      if (removing) {
        await api.deleteRequirement(workspaceId, removing.id, removing.revision);
      } else if (draft?.title.trim()) {
        await api.saveRequirement(workspaceId, { ...draft, title: draft.title.trim() });
      } else return;
      close();
      notify(removing ? "需求已删除" : "需求已保存");
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
      void client.invalidateQueries({ queryKey });
    }
  }

  return (
    <section className="requirement-pool" aria-label="需求池">
      <div className="toolbar">
        <div className="segmented" role="group" aria-label="转换状态">
          {(Object.keys(statuses) as Array<keyof typeof statuses>).map(key => (
            <button key={key} aria-pressed={status === key}
              className={status === key ? "active" : ""} onClick={() => setStatus(key)}>
              {statuses[key]} <span>{counts[key]}</span>
            </button>
          ))}
        </div>
        <GlassSelect searchable aria-label="筛选项目" value={project} onValueChange={setProject}
          options={[{ value: "", label: "全部项目" }, { value: "none", label: "未关联项目" }, ...projects]} />
        <GlassSelect aria-label="筛选优先级" value={priority} onValueChange={setPriority}
          options={[{ value: "", label: "全部优先级" }, ...priorityOptions]} />
        <button className="primary" disabled={busy} onClick={() => edit()}><Plus size={15} />新建需求</button>
      </div>
      {!native && <p className="muted">浏览器仅供预览，请在桌面客户端保存、删除需求或转为任务。</p>}
      {query.isError && (
        <div role="alert" className="error-panel">
          {loadFailure(query.error)} <button onClick={() => void query.refetch()}>重试</button>
        </div>
      )}
      {query.isLoading ? <p role="status">正在加载需求…</p> : visible.length === 0 ? (
        !query.isError && <div className="empty" role="status">
          <Inbox />
          {keyword || project || priority
            ? "没有匹配的需求，请调整搜索或筛选条件"
            : status === "pending" && counts.all > 0
            ? "暂无待转换的需求，可切换到「已转换」查看历史记录"
            : status === "converted"
            ? "暂无已转换的需求"
            : "暂无需求，点击「新建需求」记录想法"}
        </div>
      ) : (
        <ul className="requirement-list">
          {visible.map(item => (
            <li key={item.id}>
              <button className="requirement-detail" disabled={busy} onClick={() => void load(item, false)} title="查看需求详情">
                <span className="requirement-heading">
                  <span className="requirement-priority" data-priority={item.priority}>
                    {priorities[item.priority]}优先级
                  </span>
                  <strong>{item.title}</strong>
                </span>
                {item.summary && <span className="requirement-summary muted">{item.summary.slice(0, 160)}</span>}
                <span className="requirement-meta muted">
                  <span>{item.projectId ? names.get(item.projectId) ?? "项目已不可用" : "未关联项目"}</span>
                  {!!item.attachmentCount && <span>{item.attachmentCount} 个附件</span>}
                  {item.estimatedStart && <span>预计 {item.estimatedStart.replace("T", " ")} 开始</span>}
                  <span>创建于 {createdTime.format(item.createdAt)}</span>
                </span>
              </button>
              <div className="requirement-actions">
                {converted(item) ? (
                  <>
                    <span className="muted">已转换</span>
                    {item.taskId && linkedTasks.has(item.taskId) && <button onClick={() => navigate(`/tasks?taskId=${encodeURIComponent(item.taskId!)}`)}>
                      查看任务 <ArrowUpRight size={14} />
                    </button>}
                  </>
                ) : (
                  <button disabled={!native || busy} onClick={() => void load(item, true)}>转为任务 <ArrowRight size={14} /></button>
                )}
                <button disabled={!native || busy} aria-label={`删除需求：${item.title}`} title="删除需求"
                  onClick={() => setRemoving(item)}><Trash2 size={15} /></button>
              </div>
            </li>
          ))}
        </ul>
      )}
      {detail && (
        <Modal wide title="需求详情" onClose={close}>
          <div className="form-grid requirement-view">
            <strong>{detail.title}</strong>
            <div className="requirement-meta muted">
              <span>{priorities[detail.priority]}优先级</span>
              <span>{detail.projectId ? names.get(detail.projectId) ?? "项目已不可用" : "未关联项目"}</span>
              {detail.estimatedStart && <span>预计 {detail.estimatedStart.replace("T", " ")} 开始</span>}
              <span>创建于 {createdTime.format(detail.createdAt)}</span>
            </div>
            <RequirementContent value={detail.description} attachments={detail.attachments ?? []} />
            <footer>
              <button onClick={close}>关闭</button>
              <button onClick={() => edit(detail)}>编辑需求</button>
              {!converted(detail) && <button className="primary" type="button" disabled={!native}
                onClick={() => { close(); onConvert(detail); }}>转为任务</button>}
            </footer>
          </div>
        </Modal>
      )}
      {draft && (
        <Modal wide title={draft.revision ? "编辑需求" : "新建需求"} onClose={close} busy={busy || mediaBusy}>
          <form className="form-grid" onSubmit={event => { event.preventDefault(); void submit(); }}>
            <label>需求标题
              <input required disabled={busy} placeholder="一句话描述需求" value={draft.title}
                onChange={event => setDraft({ ...draft, title: event.target.value })} />
            </label>
            <div className="two-fields">
              <label>关联项目
                <GlassSelect searchable disabled={busy} aria-label="关联项目" value={draft.projectId ?? ""}
                  options={[
                    { value: "", label: "不关联项目" }, ...projects,
                    ...(draft.projectId && !names.has(draft.projectId)
                      ? [{ value: draft.projectId, label: "项目已不可用", disabled: true }] : []),
                  ]}
                  onValueChange={value => setDraft({ ...draft, projectId: value || null })} />
              </label>
              <label>优先级
                <GlassSelect disabled={busy} aria-label="优先级" options={priorityOptions} value={draft.priority}
                  onValueChange={value => setDraft({ ...draft, priority: value as Requirement["priority"] })} />
              </label>
            </div>
            <label>预估开始时间（可选）
              <input type="datetime-local" disabled={busy} value={draft.estimatedStart ?? ""}
                onChange={event => setDraft({ ...draft, estimatedStart: event.target.value || null })} />
            </label>
            <div>
              <div className="muted">需求描述与附件</div>
              <RequirementContent
                key={draft.id}
                value={draft.description}
                onChange={changeDescription}
                attachments={draft.attachments ?? []}
                onAttachmentsChange={changeAttachments}
                disabled={busy}
                onBusyChange={setMediaBusy}
              />
            </div>
            {!native && <span className="muted">浏览器预览无法保存需求。</span>}
            {error && <div className="error" role="alert">{error}</div>}
            <footer>
              <button type="button" disabled={busy || mediaBusy} onClick={close}>取消</button>
              <button className="primary" disabled={!native || busy || mediaBusy || !draft.title.trim()}>
                {mediaBusy ? "正在处理文件…" : busy ? "正在保存…" : "保存需求"}
              </button>
            </footer>
          </form>
        </Modal>
      )}
      {removing && (
        <Modal title="删除需求" onClose={close} busy={busy}>
          <div className="form-grid">
            <p className="requirement-confirm">确定删除「{removing.title}」吗？删除后无法恢复。{converted(removing) && "已创建的任务及其附件会保留。"}</p>
            {error && <div className="error" role="alert">{error}</div>}
            <footer>
              <button disabled={busy} onClick={close}>取消</button>
              <button className="danger" disabled={busy || !native} onClick={submit}>
                {busy ? "正在删除…" : "确认删除"}
              </button>
            </footer>
          </div>
        </Modal>
      )}
    </section>
  );
}
