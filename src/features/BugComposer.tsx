import { useEffect, useId, useRef, useState, type FormEvent } from "react";
import { Trash2 } from "lucide-react";
import BugCopyButton from "./BugCopyButton";
import GlassSelect from "../components/GlassSelect";
import Modal from "../components/Modal";
import TaskRichTextEditor from "../components/TaskRichTextEditor";
import { api } from "../lib/api";
import {
  filterExecutionsForProduct,
  resolveExecutionAfterProductChange,
} from "../lib/bug-create";
import { retryWhileSyncing } from "../lib/sync-retry";
import type { BugDraft, Project, ZentaoBug, ZentaoBugCreateOptions } from "../lib/types";

const categories = [
  ["codeerror", "代码错误"],
  ["config", "配置相关"],
  ["install", "安装部署"],
  ["security", "安全问题"],
  ["performance", "性能问题"],
  ["standard", "标准规范"],
  ["automation", "测试脚本"],
  ["designdefect", "设计缺陷"],
  ["others", "其他"],
].map(([value, label]) => ({ value, label }));
const levels = [1, 2, 3, 4].map(n => ({ value: String(n), label: String(n) }));
const noProject = { value: "", label: "不选禅道项目（本地 BUG）" };
const requiredMark = <span className="required-mark" aria-hidden="true">*</span>;
const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

interface Props {
  workspaceId: string;
  projects: Project[];
  bug?: ZentaoBug;
  onClose: () => void;
  onSaved: (message: string, status?: ZentaoBug["status"]) => void;
}

export default function BugComposer({ workspaceId, projects, bug, onClose, onSaved }: Props) {
  const [draft, setDraft] = useState<BugDraft>(() => ({
    id: bug ? bug.id.replace(/^local-bug-/, "") : crypto.randomUUID(),
    title: bug?.title ?? "",
    steps: bug?.steps ?? "",
    bugType: bug?.bugType ?? "codeerror",
    severity: bug?.severity ?? 3,
    priority: bug?.priority ?? 3,
    deadline: bug?.deadline ?? "",
  }));
  const update = <K extends keyof BugDraft>(key: K, value: BugDraft[K]) =>
    setDraft(previous => ({ ...previous, [key]: value }));
  const [status, setStatus] = useState<ZentaoBug["status"]>(bug?.status ?? "active");
  const [project, setProject] = useState("");
  const [product, setProduct] = useState("");
  const [execution, setExecution] = useState("");
  const [assignee, setAssignee] = useState("");
  const [build, setBuild] = useState("trunk");
  const [mailto, setMailto] = useState<string[]>([]);
  const [options, setOptions] = useState<ZentaoBugCreateOptions | null>(null);
  const [optionError, setOptionError] = useState("");
  const [attempt, setAttempt] = useState(0);
  const [busy, setBusy] = useState(false);
  const [mediaBusy, setMediaBusy] = useState(false);
  const [deleteConfirmOpen, setDeleteConfirmOpen] = useState(false);
  const [error, setError] = useState("");
  const submitting = useRef(false);
  const readingImage = useRef(false);
  const stepsTitleId = useId();
  const locked = busy || mediaBusy;
  const selectedProject = projects.find(item => item.id === project);

  useEffect(() => {
    if (!project || !selectedProject) return;
    let cancelled = false;
    void retryWhileSyncing(() => api.zentaoBugCreateOptions(workspaceId, project), {
      aborted: () => cancelled,
    }).then(result => {
      if (cancelled) return;
      setOptions(result);
      if (result.products.length === 1) setProduct(result.products[0].id);
    }).catch(reason => {
      if (!cancelled) setOptionError(errorText(reason));
    });
    return () => { cancelled = true; };
  }, [workspaceId, project, selectedProject?.id, attempt]);

  function selectProject(value: string) {
    if (value === project || submitting.current || readingImage.current) return;
    setProject(value);
    setOptions(null);
    setOptionError("");
    setError("");
    setProduct("");
    setExecution("");
    setAssignee("");
    setMailto([]);
    setBuild("trunk");
  }

  function close() {
    if (!submitting.current && !readingImage.current) onClose();
  }

  async function deleteLocalBug() {
    if (!bug || bug.revision === undefined || submitting.current || readingImage.current) return;
    submitting.current = true;
    setBusy(true);
    setError("");
    try {
      await api.localBugDelete(workspaceId, bug.id, bug.revision);
    } catch (reason) {
      setDeleteConfirmOpen(false);
      setError(errorText(reason));
      setBusy(false);
      submitting.current = false;
      return;
    }
    setDeleteConfirmOpen(false);
    onSaved("本地 BUG 已删除");
  }

  const executions = filterExecutionsForProduct(options?.executions, product);
  const users = options?.assignees.map(({ account, realname }) => ({
    value: account, label: realname && realname !== account ? `${realname}（${account}）` : account,
  })) ?? [];
  const builds = build.split(/[,，]/).map(value => value.trim()).filter(Boolean);
  const remoteReady = !!(selectedProject && options && product && assignee && builds.length
    && (!execution || executions.some(item => item.id === execution)));
  const canSave = !!draft.title.trim() && (!project || remoteReady);

  async function submit(event: FormEvent) {
    event.preventDefault();
    if (submitting.current || readingImage.current || !canSave) return;
    submitting.current = true;
    setBusy(true);
    setError("");
    const base = { ...draft, title: draft.title.trim(), deadline: draft.deadline || undefined };
    let message: string;
    let savedStatus: ZentaoBug["status"] | undefined;
    try {
      if (project) {
        const result = await retryWhileSyncing(() =>
          api.zentaoBugCreate(workspaceId, {
            ...base, projectId: project, productId: product, executionId: execution || undefined,
            assignedTo: assignee, openedBuild: builds, mailto,
          }),
        );
        message = result.assignedToSelf
          ? `禅道 BUG #${result.remoteId} 已创建`
          : `禅道 BUG #${result.remoteId} 已创建并指派给 ${assignee}，请在禅道查看`;
        if (result.assignedToSelf) savedStatus = "active";
      } else {
        const result = await api.localBugSave(workspaceId, {
          ...base, revision: bug?.revision, status,
        });
        message = bug ? "本地 BUG 已更新" : "本地 BUG 已创建";
        savedStatus = result.status;
      }
    } catch (reason) {
      setError(errorText(reason));
      setBusy(false);
      submitting.current = false;
      return;
    }
    onSaved(message, savedStatus);
  }

  return (
    <Modal title={bug ? "本地 BUG" : "新建 BUG"} wide busy={locked} onClose={close}>
      <form className="form-grid bugs-form" onSubmit={submit}>
        {error && <div className="bugs-full error-panel" role="alert">{error}</div>}
        <label className="bugs-full">
          <span>BUG 标题{requiredMark}</span>
          <input autoFocus required maxLength={255} value={draft.title} disabled={locked}
            placeholder="一句话说明遇到的问题" onChange={event => update("title", event.target.value)} />
        </label>
        {!bug && (
          <label className="bugs-full">
            禅道项目
            <GlassSelect aria-label="禅道项目" searchable value={project} onValueChange={selectProject}
              disabled={locked} options={[
                noProject,
                ...(project && !selectedProject ? [{ value: project, label: "项目已不可用", disabled: true }] : []),
                ...projects.map(item => ({ value: item.id, label: `${item.name} #${item.remoteId}` })),
              ]} />
            <small>{project
              ? "提交后会在禅道创建 BUG；指派给他人的 BUG 可在禅道查看。"
              : projects.length ? "留空仅保存到本机。" : "当前没有可选禅道项目。同步项目后可在这里选择。"}</small>
          </label>
        )}
        {project && !selectedProject && <p className="bugs-full error" role="alert">所选项目已不可用，请重新选择。</p>}
        {selectedProject && !options && (
          <div className="bugs-full" role={optionError ? "alert" : "status"}>
            {optionError ? <>
              <p className="error">{optionError}</p>
              <button type="button" disabled={locked} onClick={() => { setOptionError(""); setAttempt(n => n + 1); }}>
                重新加载项目选项
              </button>
            </> : <p className="muted">正在读取产品、执行和指派人…</p>}
          </div>
        )}
        {project && options && (
          <>
            <label>
              <span>所属产品{requiredMark}</span>
              <GlassSelect aria-label="所属产品" value={product} searchable required disabled={locked}
                placeholder="请选择产品"
                onValueChange={value => {
                  setProduct(value);
                  setExecution(previous => resolveExecutionAfterProductChange(options.executions, value, previous));
                }}
                options={options.products.map(item => ({ value: item.id, label: item.name }))} />
              {!options.products.length && <small>此项目没有可用的关联产品。</small>}
            </label>
            <label>
              所属执行 / 迭代
              <GlassSelect aria-label="所属执行" value={execution} searchable disabled={locked || !product}
                onValueChange={setExecution}
                options={[{ value: "", label: "不关联执行" }, ...executions.map(item => ({ value: item.id, label: item.name }))]} />
              {!product && <small>{options.products.length ? "请先选择所属产品，再选择对应迭代 / 执行。" : "此项目没有可用的关联产品。"}</small>}
              {product && !executions.length && <small>当前产品下暂无可选的未关闭迭代 / 执行。</small>}
            </label>
            <label>
              <span>指派给{requiredMark}</span>
              <GlassSelect aria-label="指派给" value={assignee} searchable required disabled={locked}
                placeholder="按姓名或账号选择" options={users} onValueChange={setAssignee} />
            </label>
            <label>
              <span>影响版本{requiredMark}</span>
              <input required value={build} disabled={locked} onChange={event => setBuild(event.target.value)} />
              <small>主干用 trunk；指定版本时填写禅道版本编号，用逗号分隔。</small>
            </label>
            <div className="bugs-full bug-mailto">
              <label>
                抄送给（可选）
                <GlassSelect aria-label="添加抄送人" value="" searchable disabled={locked}
                  placeholder="按姓名或账号添加"
                  options={users.filter(user => !mailto.includes(user.value))}
                  onValueChange={value => { if (value) setMailto(previous => [...previous, value]); }} />
              </label>
              {mailto.length > 0 && <div className="bug-mailto-list">
                {mailto.map(account => <button type="button" key={account} disabled={locked}
                  aria-label={`移除抄送 ${account}`} onClick={() => setMailto(previous => previous.filter(item => item !== account))}>
                  {users.find(item => item.value === account)?.label ?? account}{" "}
                  <span className="danger" aria-hidden="true">×</span>
                </button>)}
              </div>}
            </div>
          </>
        )}
        <label>
          <span>BUG 类型{requiredMark}</span>
          <GlassSelect aria-label="BUG 类型" value={draft.bugType} required disabled={locked}
            options={categories} onValueChange={value => update("bugType", value)} />
        </label>
        <label>
          <span>严重程度{requiredMark}</span>
          <GlassSelect aria-label="严重程度" value={String(draft.severity)} required disabled={locked}
            options={levels} onValueChange={value => update("severity", Number(value))} />
        </label>
        <label>
          <span>优先级{requiredMark}</span>
          <GlassSelect aria-label="优先级" value={String(draft.priority)} required disabled={locked}
            options={levels.map(item => ({ ...item, label: `P${item.value}` }))}
            onValueChange={value => update("priority", Number(value))} />
        </label>
        <label>
          截止日期（可选）
          <input type="date" value={draft.deadline} disabled={locked} onChange={event => update("deadline", event.target.value)} />
        </label>
        {bug && <label>
          状态
          <GlassSelect aria-label="本地 BUG 状态" value={status} disabled={locked}
            options={[{ value: "active", label: "待解决" }, { value: "resolved", label: "已解决" }, { value: "closed", label: "已关闭" }]}
            onValueChange={value => setStatus(value as ZentaoBug["status"])} />
        </label>}
        <section className="bugs-full bugs-step-editor" aria-labelledby={stepsTitleId}>
          <h3 id={stepsTitleId}>复现步骤</h3>
          <TaskRichTextEditor
            bugDraft
            initialStepsFormat={bug?.stepsFormat}
            value={draft.steps}
            disabled={busy}
            onChange={(steps) => setDraft(previous => ({ ...previous, steps, stepsFormat: "html" }))}
            onBusyChange={(reading) => {
              readingImage.current = reading;
              setMediaBusy(reading);
            }}
          />
        </section>
        <footer className="bugs-detail-footer">
          {bug && <BugCopyButton bug={{ ...bug, title: draft.title, steps: draft.steps }} />}
          {bug && bug.revision !== undefined && (
            <button type="button" className="danger" disabled={locked} onClick={() => setDeleteConfirmOpen(true)}>
              <Trash2 size={15} />
              删除
            </button>
          )}
          <button type="button" onClick={close} disabled={locked}>取消</button>
          <button type="submit" className="primary" disabled={locked || !canSave}>
            {busy ? "正在保存…" : project ? "提交到禅道" : "保存本地 BUG"}
          </button>
        </footer>
      </form>
      {deleteConfirmOpen && bug && bug.revision !== undefined && (
        <Modal title="删除本地 BUG" busy={locked} onClose={() => setDeleteConfirmOpen(false)}>
          <p>将删除本地 BUG「{bug.title}」。此操作无法撤销。</p>
          <div className="modal-actions">
            <button type="button" disabled={locked} onClick={() => setDeleteConfirmOpen(false)}>取消</button>
            <button type="button" className="danger" disabled={locked} onClick={() => void deleteLocalBug()}>
              {busy ? "正在删除…" : "确认删除"}
            </button>
          </div>
        </Modal>
      )}
    </Modal>
  );
}
