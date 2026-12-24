import { assignmentApi, assignmentKey, useAssignmentGeneration } from "../lib/assignment-notifications";
import { native } from "../lib/api";
import { QueryClientContext } from "@tanstack/react-query";
import { Fragment, useContext, useEffect, useId, useRef, useState } from "react";
import DOMPurify from "dompurify";
import { prepareRemoteRequirement } from "../lib/requirement-task";
import { RequirementAttachments } from "../components/RequirementContent";
import TaskRichTextEditor from "../components/TaskRichTextEditor";
import TaskAssignmentDetails from "../components/TaskAssignmentDetails";
import TaskCompletionReview from "./TaskCompletionReview";
import { buildTaskCompletionReview } from "../lib/task-completion";
import { taskNotesText } from "../lib/task-rich-text";
import "./projects.css";
import { buildBugProjectIndex, projectBugKey } from "../lib/bug-projects";
import { useNavigate, useSearchParams } from "react-router-dom";
import {
  Plus,
  Columns3,
  List,
  CalendarDays,
  CircleAlert,
  CircleDashed,
  CircleDot,
  CircleCheck,
  CirclePause,
  CircleX,
  ArrowUpRight,
  ExternalLink,
  FolderKanban,
  Pencil,
  Trash2,
  GripVertical,
  Undo2,
  RefreshCw,
  Search,
} from "lucide-react";
import {
  DndContext,
  DragOverlay,
  useDraggable,
  useDroppable,
  closestCorners,
  pointerWithin,
  type CollisionDetection,
  KeyboardSensor,
  PointerSensor,
  useSensor,
  useSensors,
  type DragEndEvent,
} from "@dnd-kit/core";
import CalendarView from "./Calendar";
import { DateTime } from "luxon";
import Modal from "../components/Modal";
import GlassSelect from "../components/GlassSelect";
import { zentaoDetailUrl } from "../lib/zentao-links";
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, command } from "../lib/api";
import { createSchedule, taskScheduleDates, taskScheduleLabel } from "../lib/schedule";
import { isTaskExpired } from "../lib/task-expiry";
import { useExpiryRefresh } from "../lib/use-expiry-refresh";
import { buildBugStatistics } from "../lib/bug-statistics";
import { taskPageKey, taskPageSize } from "../lib/task-page";
import type { TaskPageStatus } from "../lib/task-page";
import { isSyncBusyError, retryWhileSyncing } from "../lib/sync-retry";
import { useLoadMoreSentinel, useTaskPage } from "./useTaskPages";
import type { TaskPageState } from "./useTaskPages";
import {
  statuses,
  taskStatuses,
  type Task,
  type Project,
  type PageProps,
  type Status,
  type TaskStatus,
  type Application,
} from "../lib/types";

function safeAppHost(url: string): string {
  try {
    return new URL(url).hostname || url;
  } catch {
    return url;
  }
}

function OverviewApp({
  app,
  category,
  notify,
}: {
  app: Application;
  category: string;
  notify: PageProps["notify"];
}) {
  const [failedLogo, setFailedLogo] = useState<string>();
  return (
    <button
      className="app-card overview-app"
      title={[app.name, app.description, app.url].filter(Boolean).join("\n")}
      onClick={async () => {
        try {
          const { openUrl } = await import("@tauri-apps/plugin-opener");
          await openUrl(app.url);
        } catch (error) {
          notify(String(error));
        }
      }}
    >
      <span className="app-logo" aria-hidden="true">
        {app.logo && failedLogo !== app.logo ? (
          <img src={app.logo} alt="" onError={() => setFailedLogo(app.logo)} />
        ) : (
          app.name.slice(0, 1)
        )}
      </span>
      <span className="overview-app-content">
        <span className="overview-app-heading">
          <strong>{app.name}</strong>
          <span className="tag overview-app-category" title={category}>
            {category}
          </span>
        </span>
        {app.description?.trim() && (
          <span className="overview-app-description">{app.description}</span>
        )}
        <small>{safeAppHost(app.url)}</small>
      </span>
      <ArrowUpRight
        size={14}
        className="overview-app-arrow"
        aria-hidden="true"
      />
    </button>
  );
}

const statusIcons = {
  todo: CircleDashed,
  doing: CircleDot,
  done: CircleCheck,
  suspended: CirclePause,
};
type TaskView = "board" | "calendar" | "list" | "review";
const taskViews = new Set<TaskView>(["board", "calendar", "list", "review"]);

// 空列可能和最长任务列一样高；按四角距离会误选相邻卡片。
// 鼠标拖动优先使用实际落点，键盘拖动保留几何导航。
const boardCollision: CollisionDetection = (args) => {
  const slots = args.droppableContainers.filter(
    (item) => item.data.current?.placement,
  );
  if (!args.pointerCoordinates)
    return closestCorners({ ...args, droppableContainers: slots });
  const hits = pointerWithin(args);
  const exact = hits.filter((hit) => String(hit.id).startsWith("slot:"));
  if (exact.length) return exact;
  const column = hits.find((hit) => String(hit.id) in taskStatuses);
  if (!column) return [];
  return closestCorners({
    ...args,
    collisionRect: {
      ...args.collisionRect,
      top: args.pointerCoordinates.y,
      bottom: args.pointerCoordinates.y,
      left: args.pointerCoordinates.x,
      right: args.pointerCoordinates.x,
      width: 0,
      height: 0,
    },
    droppableContainers: slots.filter(
      (slot) => slot.data.current?.placement.status === column.id,
    ),
  });
};
function BoardSlot({
  status,
  beforeId,
  active,
}: {
  status: TaskStatus;
  beforeId: string | null;
  active: boolean;
}) {
  const { setNodeRef, isOver } = useDroppable({
    id: `slot:${status}:${beforeId ?? "end"}`,
    data: { placement: { status, beforeId } },
    disabled: !active,
  });
  return (
    <div
      ref={setNodeRef}
      className={`board-slot${active ? " dragging" : ""}${isOver ? " insertion" : ""}`}
    >
      {isOver && <span>放到这里</span>}
    </div>
  );
}
const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
const dateLabel = (date?: string) =>
  date ? DateTime.fromISO(date).toFormat("M月d日") : "未排期";
const blankTask = (): Task => ({
  id: crypto.randomUUID(),
  title: "",
  notes: "",
  source: "local",
  status: "todo",
  priority: "normal",
  sortOrder: Date.now(),
});

function RequiredMark() {
  return <span className="required-mark" aria-hidden="true">*</span>;
}

async function refreshTaskSnapshot(refresh: PageProps["refresh"]) {
  const result = await refresh();
  // React Query 的 refetch 默认在返回值中报告错误。
  if (result && typeof result === "object" && "error" in result && result.error)
    throw result.error;
}

export function TaskEditor({
  task,
  requirementOrigin,
  data,
  onClose,
  refresh,
  notify,
}: {
  task: Task;
  requirementOrigin?: { id: string; revision: number; workspaceId: string };
  onClose: () => void;
} & PageProps) {
  useExpiryRefresh();
  const initialExecution =
    !task.revision &&
    data.projects.some(
      (project) => project.id === task.projectId && project.source === "zentao",
    );
  const [value, setValue] = useState<Task>(
      initialExecution ? { ...task, status: "todo" } : task,
    ),
    [error, setError] = useState(""),
    [busy, setBusy] = useState(false);
  const saving = useRef(false);
  const [mediaBusy, setMediaBusy] = useState(false);
  const [writeBlocked, setWriteBlocked] = useState(false);
  const [confirmation, setConfirmation] = useState<"close" | "delete" | null>(null);
  const [projectHelp, setProjectHelp] = useState(false);
  const projectHelpId = useId();
  const selectedProject = data.projects.find(
    (project) => project.id === value.projectId,
  );
  const creatingExecution =
    !task.revision && selectedProject?.source === "zentao";
  const zentaoSchedule = value.source === "zentao" || creatingExecution;
  const [allDay, setAllDay] = useState(
    task.source === "zentao" ||
      initialExecution ||
      task.schedule?.kind === "all_day",
  );
  const local = (v?: string) =>
    v
      ? DateTime.fromISO(v)
          .setZone(task.schedule?.timezone || zone)
          .toFormat("yyyy-MM-dd'T'HH:mm")
      : "";
  const [start, setStart] = useState(
    task.schedule?.kind === "all_day"
      ? task.schedule.start
      : task.source === "zentao" || initialExecution
        ? local(task.schedule?.start).slice(0, 10) ||
          (initialExecution
            ? DateTime.now()
                .setZone(task.schedule?.timezone || zone)
                .toISODate() || ""
            : "")
        : local(task.schedule?.start),
  );
  const [end, setEnd] = useState(
    task.schedule?.kind === "all_day"
      ? task.schedule.end
        ? DateTime.fromISO(task.schedule.end).minus({ days: 1 }).toISODate() ||
          ""
        : ""
      : task.source === "zentao" || initialExecution
        ? local(task.schedule?.end).slice(0, 10)
        : local(task.schedule?.end),
  );
  const [timezone, setTimezone] = useState(task.schedule?.timezone || zone);
  const requiredExecutionDates = Boolean(zentaoSchedule && (creatingExecution || task.schedule || start || end));
  const requiredStart = requiredExecutionDates || Boolean(end);
  const remoteExecution = task.source === "zentao" && task.remoteType === "execution";
  const canManageTask = Boolean(task.revision && (task.source === "local" || remoteExecution));
  const actionName = confirmation === "delete" ? "删除" : "关闭";
  const showClosed = Boolean(value.closedWithoutCompletion && value.status === "done");

  async function openRemoteTask() {
    try {
      await openUrl(zentaoDetailUrl(task, data.connections));
    } catch (cause) {
      notify(cause instanceof Error ? cause.message : String(cause));
    }
  }
  async function submit(e: React.FormEvent) {
    e.preventDefault();
    if (saving.current || writeBlocked || mediaBusy || confirmation) return;
    saving.current = true;
    setError("");
    setBusy(true);
    try {
      if (creatingExecution && !requirementOrigin && /data:image\//i.test(value.notes || ""))
        throw Error("请先移除本地图片并保存禅道执行，再通过插入图片上传到禅道");
      if (creatingExecution && (!start || !end))
        throw Error("创建禅道执行需要填写计划开始和结束日期");
      const schedule = createSchedule(start, end, timezone, allDay);
      if (value.reminder?.enabled) {
        if (!schedule?.end) throw Error("开启到期提醒需要填写结束日期时间");
        if (!(await api.taskReminderPermission()))
          throw Error("请在系统设置允许栖点通知后再保存到期提醒");
      }
      const draft = creatingExecution && requirementOrigin ? prepareRemoteRequirement(value) : value;
      await retryWhileSyncing(() => api.save("task", { ...draft, schedule, requirementOrigin }));
      setWriteBlocked(true);
      try {
        await refreshTaskSnapshot(refresh);
      } catch {
        setError("保存已成功，但任务列表刷新失败。请刷新任务列表查看结果。");
        return;
      }
      onClose();
      notify(
        creatingExecution
          ? "已在禅道创建执行并关联任务"
          : value.source === "zentao"
            ? "任务已保存并同步到禅道"
            : "任务已保存",
      );
    } catch (e) {
      setError((e as Error).message);
    } finally {
      setBusy(false);
      saving.current = false;
    }
  }

  async function runTaskAction() {
    if (!confirmation || saving.current || mediaBusy || writeBlocked) return;
    saving.current = true;
    setBusy(true);
    setError("");
    try {
      if (confirmation === "close") {
        await retryWhileSyncing(() =>
          api.save("task", {
            ...task,
            status: "done",
            closedWithoutCompletion: true,
          }),
        );
      } else {
        await retryWhileSyncing(() => api.remove("task", task.id, task.revision));
      }
      setWriteBlocked(true);
      try {
        await refreshTaskSnapshot(refresh);
      } catch {
        setError(`任务已${actionName}，但任务列表刷新失败。请刷新任务列表查看结果。`);
        return;
      }
      onClose();
      notify(remoteExecution ? `禅道执行已${actionName}` : `任务已${actionName}`);
    } catch (cause) {
      setWriteBlocked(true);
      const reason = cause instanceof Error ? cause.message : String(cause);
      const verify = remoteExecution
        ? "请先在禅道核对执行状态，再同步禅道。"
        : "请刷新任务列表核对结果。";
      setError(`未能确认任务已${actionName}。${reason} ${verify}`);
    } finally {
      setConfirmation(null);
      setBusy(false);
      saving.current = false;
    }
  }

  async function refreshAfterWrite() {
    if (saving.current) return;
    saving.current = true;
    setBusy(true);
    try {
      await refreshTaskSnapshot(refresh);
      onClose();
    } catch {
      notify("任务列表刷新失败，请稍后刷新任务列表。", "statusbar");
    } finally {
      setBusy(false);
      saving.current = false;
    }
  }

  return (
    <Modal
      title={task.revision ? "任务详情" : "新建任务"}
      onClose={onClose}
      busy={busy || mediaBusy}
    >
      <form onSubmit={submit} className="form-grid">
        {(task.source === "zentao" || showClosed || isTaskExpired(value)) && (
          <div className="task-detail-bar">
            {showClosed && <span className="tag muted">已关闭</span>}
            {isTaskExpired(value) && <span className="tag expired">已过期</span>}
            {task.source === "zentao" && (
              <button type="button" disabled={busy || mediaBusy} onClick={() => void openRemoteTask()}>
                <ExternalLink size={15} />
                在禅道打开
              </button>
            )}
          </div>
        )}
        <label>
          <span>任务名称<RequiredMark /></span>
          <input
            required
            maxLength={160}
            disabled={busy || writeBlocked}
            value={value.title}
            onChange={(e) => setValue({ ...value, title: e.target.value })}
          />
        </label>
        <div className="task-project-field">
          <div className="task-project-label">
            <span>所属项目{zentaoSchedule && <RequiredMark />}</span>
            {creatingExecution && (
              <button
                type="button"
                className="icon-button"
                aria-label="禅道执行创建说明"
                title="禅道执行创建说明"
                aria-expanded={projectHelp}
                aria-controls={projectHelpId}
                onClick={() => setProjectHelp(!projectHelp)}
              >
                <CircleAlert size={15} />
              </button>
            )}
          </div>
          <GlassSelect
            aria-label="所属项目"
            aria-required={zentaoSchedule}
            value={value.projectId || ""}
            disabled={busy || writeBlocked}
            onValueChange={(projectId) => {
              setProjectHelp(false);
              const remote =
                !task.revision &&
                data.projects.some(
                  (project) =>
                    project.id === projectId && project.source === "zentao",
                );
              setValue({
                ...value,
                projectId: projectId || undefined,
                status: remote ? "todo" : value.status,
              });
              if (remote) {
                setAllDay(true);
                setStart(
                  start
                    ? start.slice(0, 10)
                    : DateTime.now().setZone(timezone).toISODate() || "",
                );
                setEnd(end ? end.slice(0, 10) : "");
              }
            }}
            options={[
              ...(value.source === "zentao" ? [] : [{ value: "", label: "未关联项目" }]),
              ...data.projects.filter((p) => value.source !== "zentao" ||
                (p.source === "zentao" && p.connectionId === value.connectionId)).map((p) => ({
                value: p.id,
                label: p.name + (p.source === "zentao" ? " · 禅道项目" : ""),
              })),
            ]}
          />
        </div>
        {creatingExecution && projectHelp && (
          <p id={projectHelpId} className="task-project-help">
            保存后将在“{selectedProject.name}
            ”创建禅道执行。默认迭代、短期，由当前禅道账号负责；任务名称和备注对应执行名称和描述。计划结束日期包含当天，新执行为待做，创建后可变更状态。
          </p>
        )}
        <div className="two-fields">
          <label>
            <span>任务状态<RequiredMark /></span>
            <GlassSelect
              aria-label="任务状态"
              required
              value={value.status}
              disabled={creatingExecution || busy || writeBlocked}
              onValueChange={(status) =>
                setValue({ ...value, status: status as TaskStatus })
              }
              options={Object.entries(taskStatuses).map(([status, label]) => ({
                value: status,
                label: status === "done" && task.closedWithoutCompletion ? "已关闭" : label,
              }))}
            />
          </label>
          <label>
            <span>优先级<RequiredMark /></span>
            <GlassSelect
              aria-label="优先级"
              required
              disabled={busy || writeBlocked}
              value={value.priority}
              onValueChange={(priority) =>
                setValue({
                  ...value,
                  priority: priority as Task["priority"],
                })
              }
              options={[
                { value: "low", label: "低" },
                { value: "normal", label: "普通" },
                { value: "high", label: "高" },
              ]}
            />
          </label>
        </div>
        <label className="check-label">
          <input
            type="checkbox"
            checked={allDay}
            disabled={zentaoSchedule || busy || writeBlocked}
            onChange={(e) => {
              setAllDay(e.target.checked);
              setStart("");
              setEnd("");
            }}
          />
          全天安排
        </label>
        <div className="two-fields">
          <label>
            <span>开始{allDay ? "日期" : "时间"}{requiredStart && <RequiredMark />}</span>
            <input
              type={allDay ? "date" : "datetime-local"}
              required={requiredStart}
              disabled={busy || writeBlocked}
              value={start}
              onChange={(e) => setStart(e.target.value)}
            />
          </label>
          <label>
            <span>结束{allDay ? "日期" : "时间"}{requiredExecutionDates && <RequiredMark />}</span>
            <input
              type={allDay ? "date" : "datetime-local"}
              required={requiredExecutionDates}
              disabled={busy || writeBlocked}
              min={allDay && start ? start : undefined}
              value={end}
              onChange={(e) => setEnd(e.target.value)}
            />
          </label>
        </div>
        <div className="two-fields">
          <label>
            <span>时区<RequiredMark /></span>
            <input
              required
              value={timezone}
              disabled={busy || writeBlocked}
              onChange={(e) => setTimezone(e.target.value)}
            />
          </label>
        </div>
        <label className="check-label">
          <input
            type="checkbox"
            aria-label="到期提醒"
            checked={value.reminder?.enabled ?? false}
            disabled={busy || writeBlocked || (!end && !value.reminder?.enabled)}
            onChange={(e) => setValue({
              ...value,
              reminder: {
                enabled: e.target.checked,
                advanceMinutes: value.reminder?.advanceMinutes ?? 0,
              },
            })}
          />
          到期提醒
        </label>
        {value.reminder?.enabled && (
          <label>
            <span>提醒时间</span>
            <GlassSelect
              aria-label="提醒时间"
              value={String(value.reminder.advanceMinutes)}
              disabled={busy || writeBlocked}
              onValueChange={(advanceMinutes) => setValue({
                ...value,
                reminder: { enabled: true, advanceMinutes: Number(advanceMinutes) },
              })}
              options={[
                { value: "0", label: "到期时" },
                { value: "15", label: "提前 15 分钟" },
                { value: "60", label: "提前 1 小时" },
                { value: "1440", label: "提前 1 天" },
              ]}
            />
          </label>
        )}
        <p className="muted">
          {!end && "设置结束时间后可开启提醒。"}
          {allDay && "全天任务在结束日期次日零点到期。"}
          通过系统通知提醒；应用在托盘运行时仍会提醒，完全退出后停止。
        </p>
        {value.source === "zentao" && (
          <div className="notice task-remote-notice">
            <p>禅道 {value.remoteType} #{value.remoteId} · {value.remoteStatus}</p>
            {value.remoteType === "execution" && Boolean(value.revision) &&
              <TaskAssignmentDetails task={value} disabled={busy || writeBlocked} />}
            <p>保存名称、所属项目、状态、排期及备注时会同步更新禅道执行。禅道排期精确到日期，修改排期需同时填写开始和结束日期。</p>
          </div>
        )}
        <div className="task-notes-field">
          <span>备注</span>
          <TaskRichTextEditor key={value.id} task={value} value={value.notes || ""}
            disabled={busy || writeBlocked} remoteDraft={creatingExecution}
            onChange={(notes) => setValue(previous => ({ ...previous, notes }))}
            onBusyChange={setMediaBusy} />
        </div>
        {creatingExecution && requirementOrigin && (
          <p className="muted">正文会随执行提交到禅道，图片和附件只保存在栖点本地任务中。</p>
        )}
        {!!value.attachments?.length && (
          <div className="task-notes-field">
            <span>需求附件（本地）</span>
            <RequirementAttachments attachments={value.attachments} disabled={busy} />
          </div>
        )}
        {error && (
          <p role="alert" className="error">
            {error}
          </p>
        )}
        <footer className="task-detail-footer">
          {canManageTask && (
            <div className="task-detail-actions">
              {task.status !== "done" && (
                <button
                  type="button"
                  disabled={busy || mediaBusy || writeBlocked}
                  onClick={() => setConfirmation("close")}
                >
                  <CircleX size={15} />
                  关闭任务
                </button>
              )}
              <button
                type="button"
                className="danger"
                disabled={busy || mediaBusy || writeBlocked}
                onClick={() => setConfirmation("delete")}
              >
                <Trash2 size={15} />
                删除任务
              </button>
            </div>
          )}
          <button type="button" onClick={onClose} disabled={busy || mediaBusy}>
            {writeBlocked ? "关闭" : "取消"}
          </button>
          {writeBlocked ? (
            <button type="button" disabled={busy} onClick={() => void refreshAfterWrite()}>
              {busy ? "刷新中…" : "刷新任务列表"}
            </button>
          ) : (
            <button className="primary" disabled={busy || mediaBusy}>
              {busy
                ? "保存中…"
                : creatingExecution
                  ? "创建禅道执行"
                  : "保存"}
            </button>
          )}
        </footer>
      </form>
      {confirmation && (
        <Modal
          title={`${actionName}任务`}
          className="task-action-confirmation"
          busy={busy}
          onClose={() => setConfirmation(null)}
        >
          <p>
            {confirmation === "delete"
              ? remoteExecution
                ? `将删除禅道执行 #${task.remoteId}“${task.title}”及栖点中的对应任务。执行下的工作项及团队成员的访问可能受影响，栖点无法撤销此操作。`
                : `将删除本地任务“${task.title}”。此操作无法撤销。`
              : remoteExecution
                ? `将关闭禅道执行 #${task.remoteId}“${task.title}”。栖点会将任务移入“已关闭”，完成统计将排除此任务。`
                : `将任务“${task.title}”移入“已关闭”，完成统计将排除此任务。`}
          </p>
          <p className="muted">当前未保存的编辑会丢弃。</p>
          <div className="modal-actions">
            <button type="button" disabled={busy} onClick={() => setConfirmation(null)}>取消</button>
            <button
              type="button"
              className={confirmation === "delete" ? "danger" : "primary"}
              disabled={busy}
              onClick={() => void runTaskAction()}
            >
              {busy ? `正在${actionName}…` : `确认${actionName}`}
            </button>
          </div>
        </Modal>
      )}
    </Modal>
  );
}
function Card({
  task,
  onOpen,
  project,
  onRemote,
  disabled = false,
}: {
  task: Task;
  onOpen: () => void;
  project?: string;
  onRemote?: () => void;
  disabled?: boolean;
}) {
  const dates = taskScheduleDates(task.schedule);
  const { attributes, listeners, setNodeRef, isDragging } = useDraggable({
    id: task.id,
    disabled,
  });
  return (
    <article
      ref={setNodeRef}
      className={`task-card${task.status === "done" ? " task-is-done" : ""}`}
      style={{ opacity: isDragging ? 0.3 : undefined }}
      onClick={(event) => {
        if (!disabled && !(event.target as Element).closest("button")) onOpen();
      }}
    >
      <div className="card-meta">
        <span className={task.source === "zentao" ? "source-remote" : ""}>
          {task.source === "zentao"
            ? `禅道${task.remoteType === "task" ? "任务" : "执行"} #${task.remoteId}`
            : "个人任务"}
        </span>
        <div className="task-card-actions">
          {onRemote && (
            <button
              className="icon-button"
              title="在禅道中打开详情"
              aria-label={`在禅道中打开：${task.title}`}
              onClick={onRemote}
            >
              <ArrowUpRight size={14} />
            </button>
          )}
          <button
            disabled={disabled}
            className="icon-button grip"
            {...listeners}
            {...attributes}
            title="拖动任务"
          >
            <GripVertical size={15} />
          </button>
        </div>
      </div>
      <button className="task-title" disabled={disabled} onClick={onOpen}>
        {task.title}
      </button>
      <p>{taskNotesText(task.notes || "")}</p>
      {task.source === "zentao" && task.remoteExecutionOwner && (
        <small className="muted">执行负责人：{task.remoteExecutionOwner}</small>
      )}
      <div className="tags">
        {isTaskExpired(task) && <span className="tag expired">已过期</span>}
        {task.priority === "high" && (
          <span className="tag warning">高优先级</span>
        )}
        {project && <span className="tag">{project}</span>}
      </div>
      <div className="card-bottom task-card-dates">
        <CalendarDays size={13} aria-hidden="true" />
        <div>
          <span>
            <span>开始</span>
            <span>{dates.start}</span>
          </span>
          <span>
            <span>结束</span>
            <span>{dates.end}</span>
          </span>
        </div>
        {task.schedule?.kind === "all_day" && <small>全天</small>}
      </div>
    </article>
  );
}
function Column({
  status,
  children,
  count,
}: {
  status: TaskStatus;
  children: React.ReactNode;
  count: number;
}) {
  const { setNodeRef, isOver } = useDroppable({ id: status });
  const Icon = statusIcons[status];
  return (
    <section
      ref={setNodeRef}
      className={"board-column " + (isOver ? "drop-over" : "")}
    >
      <h3 className={status}>
        <Icon size={16} />
        {taskStatuses[status]}
        <span>{count}</span>
      </h3>
      {children}
    </section>
  );
}
function LoadMoreSentinel({ state }: { state: TaskPageState }) {
  const ref = useLoadMoreSentinel(
    state.loadMore,
    state.hasMore && !state.loadingMore,
  );
  if (state.loading)
    return <div className="board-load-more">加载中…</div>;
  if (state.error)
    return (
      <button className="board-load-more" title={state.error} onClick={state.retry}>
        加载失败，点击重试
      </button>
    );
  if (!state.hasMore) return null;
  return (
    <div ref={ref} className="board-load-more" aria-live="polite">
      {state.loadingMore ? "加载中…" : "滚动加载更多"}
    </div>
  );
}
export default function Work({
  data,
  refresh,
  notify,
  page = "tasks",
  search = "",
  onNew,
  workspaceId = "",
}: { workspaceId?: string; page?: string; search?: string; onNew?: () => void } & PageProps) {
  useExpiryRefresh();
  const navigate = useNavigate();
  const bugStats = buildBugStatistics(data.bugs);
  const [params, setParams] = useSearchParams();
  const sensors = useSensors(
    useSensor(PointerSensor, { activationConstraint: { distance: 5 } }),
    useSensor(KeyboardSensor),
  );
  const [undo, setUndo] = useState<{
    before: Task;
    beforeId: string | null;
    revision: number;
  } | null>(null);
  const [dragging, setDragging] = useState<Task | null>(null);
  const moveLock = useRef(false);
  const [moving, setMoving] = useState(false);
  const [moveError, setMoveError] = useState("");
  const syncLock = useRef(false);
  const [syncing, setSyncing] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [syncError, setSyncError] = useState("");
  const connection = data.connections[0];
  const taskViewKey = `perch:task-view:${workspaceId}`;
  const [view, setView] = useState<TaskView>(() => {
    const requested = params.get("view");
    if (page === "tasks" && taskViews.has(requested as TaskView))
      return requested as TaskView;
    if (page === "tasks" && workspaceId) {
      try {
        const saved = localStorage.getItem(taskViewKey);
        if (saved && taskViews.has(saved as TaskView)) return saved as TaskView;
      } catch {
        // 存储不可用时仍可正常使用当前页面。
      }
    }
    return "board";
  }),
    [project, setProject] = useState(params.get("project") || "all"),
    [status, setStatus] = useState("all"),
    [editing, setEditing] = useState<Task | null>(null);
  function openTask(task: Task) {
    if (!moveLock.current && !syncLock.current) setEditing(task);
  }
  function selectTaskView(next: TaskView) {
    setView(next);
    try {
      if (workspaceId) localStorage.setItem(taskViewKey, next);
    } catch {
      // 存储不可用时，当前会话仍可切换视图。
    }
    if (params.has("view")) {
      const nextParams = new URLSearchParams(params);
      nextParams.delete("view");
      setParams(nextParams, { replace: true });
    }
  }
  useEffect(() => {
    if (page !== "tasks" || !workspaceId) return;
    try {
      localStorage.setItem(taskViewKey, view);
    } catch {
      // 存储不可用时不影响任务页面。
    }
  }, [page, taskViewKey, view, workspaceId]);
  const notificationClient = useContext(QueryClientContext);
  const notificationGeneration = useAssignmentGeneration(workspaceId);
  const readNotificationTarget = useRef("");
  const requestedTaskId = params.get("taskId");
  const notificationTarget = `${workspaceId}:${requestedTaskId}:${params.get("notificationId") || ""}`;
  const openedNotificationId = useRef<string | null>(null);
  useEffect(() => {
    if (!requestedTaskId) { openedNotificationId.current = null; return; }
    if (openedNotificationId.current === notificationTarget || moving || syncing || editing) return;
    const task = data.tasks.find(value => value.id === requestedTaskId);
    if (task) { openedNotificationId.current = notificationTarget; setEditing(task); }
  }, [requestedTaskId, notificationTarget, data.tasks, moving, syncing, editing]);
  useEffect(() => {
    if (!editing?.id) { readNotificationTarget.current = ""; return; }
    if (!native || !workspaceId || !notificationGeneration || editing.source !== "zentao") return;
    const target = `${workspaceId}:${editing.id}`;
    if (readNotificationTarget.current === target) return;
    readNotificationTarget.current = target;
    void assignmentApi.readEntity(workspaceId, "task", editing.id, notificationGeneration)
      .then(() => notificationClient?.invalidateQueries({queryKey: assignmentKey(workspaceId)}))
      .catch(error => notify(`无法清除任务未读提醒：${error instanceof Error ? error.message : String(error)}`));
  }, [workspaceId, editing?.id, notificationClient, notificationGeneration]);

  async function refreshTaskData() {
    const result = await refresh();
    if (result && typeof result === "object" && "error" in result && result.error)
      throw result.error;
    await notificationClient?.invalidateQueries({
      queryKey: taskPageKey(workspaceId),
    });
  }

  const activeTasks = data.tasks.filter((task) => !task.closedWithoutCompletion);
  const closedFilter = page === "tasks" && (view === "board" || view === "list") && status === "closed";
  const list = data.tasks
    .filter(
      (t) =>
        (project === "all" || t.projectId === project) &&
        (closedFilter ? t.closedWithoutCompletion :
          view === "review" || status === "all" ||
          (!t.closedWithoutCompletion && t.status === status)) &&
        `${t.title} ${t.notes}`.toLowerCase().includes(search.toLowerCase()),
    )
    .sort(
      (a, b) =>
        a.sortOrder - b.sortOrder || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0),
    );
  const taskProjectId = project === "all" ? null : project;
  const boardVisible = page === "tasks" && view === "board" && !closedFilter;
  const columnEnabled = (column: TaskStatus) =>
    boardVisible && (status === "all" || status === column);
  const columnQuery = (column: TaskStatus) => ({
    status: column,
    projectId: taskProjectId,
    search,
    limit: taskPageSize,
  });
  const todoPage = useTaskPage({
    workspaceId,
    query: columnQuery("todo"),
    fallbackTasks: data.tasks,
    enabled: columnEnabled("todo"),
  });
  const doingPage = useTaskPage({
    workspaceId,
    query: columnQuery("doing"),
    fallbackTasks: data.tasks,
    enabled: columnEnabled("doing"),
  });
  const suspendedPage = useTaskPage({
    workspaceId,
    query: columnQuery("suspended"),
    fallbackTasks: data.tasks,
    enabled: columnEnabled("suspended"),
  });
  const donePage = useTaskPage({
    workspaceId,
    query: columnQuery("done"),
    fallbackTasks: data.tasks,
    enabled: columnEnabled("done"),
  });
  const closedPage = useTaskPage({
    workspaceId,
    query: { status: "closed", projectId: taskProjectId, search, limit: taskPageSize },
    fallbackTasks: data.tasks,
    enabled: boardVisible && status === "all",
  });
  const listStatus: TaskPageStatus = closedFilter
    ? "closed"
    : status === "all"
      ? "all"
      : (status as TaskStatus);
  const listPage = useTaskPage({
    workspaceId,
    query: {
      status: listStatus,
      projectId: taskProjectId,
      search,
      limit: taskPageSize,
    },
    fallbackTasks: data.tasks,
    enabled: page === "tasks" && (view === "list" || closedFilter),
  });
  const columnTasks: Record<TaskStatus, Task[]> = {
    todo: todoPage.tasks,
    doing: doingPage.tasks,
    suspended: suspendedPage.tasks,
    done: donePage.tasks,
  };
  const columnPages: Record<TaskStatus, TaskPageState> = {
    todo: todoPage,
    doing: doingPage,
    suspended: suspendedPage,
    done: donePage,
  };
  const loadedTasksById = new Map<string, Task>();
  for (const tasks of Object.values(columnTasks))
    for (const task of tasks) loadedTasksById.set(task.id, task);
  const boardCounts =
    todoPage.counts ??
    doingPage.counts ??
    suspendedPage.counts ??
    donePage.counts ??
    closedPage.counts ??
    listPage.counts;
  const closedTotal =
    boardVisible && status === "all" ? closedPage.counts?.closed ?? 0 : 0;
  const calendarTasks = data.tasks.filter((t) =>
    (!t.closedWithoutCompletion || t.schedule) &&
    `${t.title} ${t.notes}`.toLowerCase().includes(search.toLowerCase()),
  );
  const completionReview = view === "review" ? buildTaskCompletionReview(list) : null;
  const today = DateTime.local().toISODate();
  const todayTasks = list.filter(
    (t) =>
      !t.closedWithoutCompletion && t.schedule &&
      (t.schedule.kind === "all_day"
        ? t.schedule.start <= today! &&
          (t.schedule.end ||
            DateTime.fromISO(t.schedule.start).plus({ days: 1 }).toISODate() ||
            "") > today!
        : DateTime.fromISO(t.schedule.start) <
            DateTime.local().plus({ days: 1 }).startOf("day") &&
          DateTime.fromISO(t.schedule.end || t.schedule.start) >=
            DateTime.local().startOf("day")),
  );
  async function syncZentao() {
    if (syncLock.current || moveLock.current || moving || editing || !connection?.enabled)
      return;
    syncLock.current = true;
    setSyncing(true);
    setSyncError("");
    try {
      const result = await retryWhileSyncing(
        () =>
          command<string>("zentao_sync", {
            connectionId: connection.id,
          }),
        { aborted: () => !mounted.current },
      );
      if (!mounted.current) return;
      setUndo(null);
      try {
        await refreshTaskData();
      } catch {
        if (mounted.current) {
          setSyncError("禅道同步已完成，但任务列表刷新失败，请刷新页面核对结果。");
        }
        return;
      }
      if (mounted.current) notify(result || "禅道同步完成", "statusbar");
    } catch (error) {
      if (!mounted.current && isSyncBusyError(error)) return;
      if (mounted.current) {
        setSyncError(error instanceof Error ? error.message : String(error));
      }
    } finally {
      syncLock.current = false;
      if (mounted.current) setSyncing(false);
    }
  }
  async function move(event: DragEndEvent) {
    setDragging(null);
    const t = loadedTasksById.get(String(event.active.id));
    const placement = event.over?.data.current?.placement as
      { status: TaskStatus; beforeId: string | null } | undefined;
    if (syncLock.current || moveLock.current || editing || !t || t.closedWithoutCompletion || !placement || placement.beforeId === t.id)
      return;
    const original = columnTasks[t.status];
    const index = original.findIndex((task) => task.id === t.id);
    const beforeId = index < 0 ? null : original[index + 1]?.id ?? null;
    if (placement.status === t.status && placement.beforeId === beforeId)
      return;
    moveLock.current = true;
    setMoving(true);
    setMoveError("");
    try {
      const saved = await retryWhileSyncing(() =>
        api.save("task", {
          ...t,
          status: placement.status,
          boardBeforeId: placement.beforeId,
        }),
      );
      setUndo({
        before: { ...saved, status: t.status },
        beforeId,
        revision: saved.revision!,
      });
      try {
        await refreshTaskData();
      } catch {
        setMoveError("任务已保存，但页面刷新失败。请刷新核对，不要重复拖动。");
        return;
      }
      notify(
        t.source === "zentao" && t.status !== placement.status
          ? "状态已同步到禅道，任务位置已保存"
          : "任务位置已保存",
      );
    } catch (e) {
      setMoveError((e as Error).message);
      notify((e as Error).message);
    } finally {
      moveLock.current = false;
      setMoving(false);
    }
  }
  async function openRemote(entity: Task | Project) {
    try {
      await openUrl(zentaoDetailUrl(entity, data.connections));
    } catch (error) {
      notify(error instanceof Error ? error.message : String(error));
    }
  }
  const taskRows = (items: Task[]) => (
    <div className="table-wrap">
      <table>
        <thead>
          <tr>
            <th>任务</th>
            <th>项目</th>
            <th>状态</th>
            <th>个人安排</th>
          </tr>
        </thead>
        <tbody>
          {items.map((t) => (
            <tr
              key={t.id}
              className={t.status === "done" && !t.closedWithoutCompletion ? "task-is-done" : undefined}
              onClick={() => openTask(t)}
            >
              <td>
                <button className="text-link" disabled={moving || syncing}>
                  {t.title}
                </button>
                <small>
                  {t.source === "zentao"
                    ? "禅道" + (t.remoteType === "task" ? "任务" : "执行")
                    : "个人任务"}
                </small>
              </td>
              <td>
                {data.projects.find((p) => p.id === t.projectId)?.name ||
                  "未关联"}
              </td>
              <td>
                <span className={`tag ${t.closedWithoutCompletion ? "muted" : t.status}`}>
                  {t.closedWithoutCompletion ? "已关闭" : taskStatuses[t.status]}
                </span>
                {isTaskExpired(t) && (
                  <span className="tag expired">已过期</span>
                )}
              </td>
              <td>{taskScheduleLabel(t.schedule)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {!items.length && (
        <div className="empty">
          <CircleDashed />
          <p>{closedFilter ? "暂无已关闭任务" : "暂无任务"}</p>
          {!closedFilter && (
            <button disabled={moving || syncing} onClick={() => openTask(blankTask())}>
              <Plus size={15} />
              新建任务
            </button>
          )}
        </div>
      )}
    </div>
  );
  return (
    <>
      {page === "tasks" && syncError && (
        <div className="notice" role="alert">
          <p className="error">{syncError}</p>
          <button className="text-link" onClick={() => setSyncError("")}>
            关闭提示
          </button>
        </div>
      )}
      {page === "overview" ? (
        <>
          <div className="metrics overview-metrics">
            {(Object.keys(taskStatuses) as TaskStatus[]).map((s) => {
              const Icon = statusIcons[s];
              return (
                <button key={s} onClick={() => navigate("/tasks")}>
                  <span className={s}>
                    <Icon size={17} />
                    {taskStatuses[s]}
                  </span>
                  <strong>
                    {activeTasks.filter((t) => t.status === s).length}
                  </strong>
                </button>
              );
            })}
          </div>
          <div className="overview-layout">
            <section className="overview-today">
              <div className="section-heading">
                <h2>今日安排</h2>
                <button onClick={() => navigate("/tasks?view=calendar")}>
                  <CalendarDays size={15} />
                  日历
                </button>
              </div>
              {taskRows(todayTasks)}
            </section>
            <div className="overview-side">
          <section className="overview-bugs">
            <div className="section-heading">
              <h2>BUG 修复</h2>
              <button onClick={() => navigate("/bugs")}>
                管理 BUG
                <ArrowUpRight size={14} />
              </button>
            </div>
            <p className="muted">
              本地与禅道 BUG · 共 {bugStats.total} 条 · 严重待解决{" "}
              {bugStats.urgent} 条
            </p>
            <div className="metrics">
              {(
                [
                  ["active", "待解决", bugStats.active, "todo"],
                  ["resolved", "已解决", bugStats.resolved, "done"],
                  ["closed", "已关闭", bugStats.closed, "closed"],
                ] as const
              ).map(([status, label, count, tone]) => (
                <button
                  key={status}
                  onClick={() => navigate(`/bugs?status=${status}`)}
                >
                  <span className={tone}>{label}</span>
                  <strong>{count}</strong>
                </button>
              ))}
              <button onClick={() => navigate("/statistics?view=bugs")}>
                <span>统计分析</span>
                <strong>{bugStats.total}</strong>
              </button>
            </div>
            {!bugStats.total && (
              <p className="muted">
                进入 BUG 修复，新建 BUG 或同步禅道指派给你的 BUG。
              </p>
            )}
          </section>
          <section className="overview-apps">
            <div className="section-heading">
              <h2>常用应用</h2>
              <button onClick={() => navigate("/apps")}>
                全部应用
                <ArrowUpRight size={14} />
              </button>
            </div>
            <div className="overview-app-grid">
              {data.apps
                .filter((a) => a.favorite)
                .slice(0, 4)
                .map((a) => (
                  <OverviewApp
                    key={a.id}
                    app={a}
                    category={
                      data.categories.find((c) => c.id === a.categoryId)
                        ?.name || "未分类"
                    }
                    notify={notify}
                  />
                ))}
            </div>
            {!data.apps.some((a) => a.favorite) && (
              <p className="muted">暂无收藏应用</p>
            )}
          </section>
          </div>
          </div>
        </>
      ) : (
        <>
          <div className="toolbar">
            <div className="segmented" aria-label="任务视图">
              <button
                className={view === "board" ? "active" : ""}
                aria-pressed={view === "board"}
                onClick={() => selectTaskView("board")}
              >
                <Columns3 size={15} />
                看板
              </button>
              <button
                className={view === "calendar" ? "active" : ""}
                aria-pressed={view === "calendar"}
                onClick={() => selectTaskView("calendar")}
              >
                <CalendarDays size={15} />
                日历
              </button>
              <button
                className={view === "list" ? "active" : ""}
                aria-pressed={view === "list"}
                onClick={() => selectTaskView("list")}
              >
                <List size={15} />
                列表
              </button>
              <button
                className={view === "review" ? "active" : ""}
                aria-pressed={view === "review"}
                onClick={() => selectTaskView("review")}
              >
                <CircleCheck size={15} />
                完成回顾
              </button>
            </div>
            {view !== "calendar" && <GlassSelect
              aria-label="项目筛选"
              value={project}
              onValueChange={setProject}
              options={[
                { value: "all", label: "全部项目" },
                ...data.projects.map((p) => ({ value: p.id, label: p.name })),
              ]}
            />}
            {view !== "review" && view !== "calendar" && <GlassSelect
              aria-label="状态筛选"
              value={status}
              onValueChange={setStatus}
              options={[
                { value: "all", label: "全部状态" },
                ...Object.entries(taskStatuses).map(([value, label]) => ({
                  value,
                  label,
                })),
                { value: "closed", label: "已关闭" },
              ]}
            />}
            <span className="muted" aria-live="polite">
              {completionReview
                ? `两周完成 ${completionReview.thisWeek.tasks.length + completionReview.lastWeek.tasks.length} 个任务`
                : `${view === "calendar" ? calendarTasks.length : list.length} 个任务`}
            </span>
            {view !== "review" && view !== "calendar" && <button
              title="撤销上次拖动"
              className="icon-button"
              disabled={!undo || moving || syncing || !!editing}
              onClick={async () => {
                if (!undo || moveLock.current || syncLock.current || editing) return;
                moveLock.current = true;
                setMoving(true);
                try {
                  await retryWhileSyncing(() =>
                    api.save("task", {
                      ...undo.before,
                      revision: undo.revision,
                      boardBeforeId: undo.beforeId,
                    }),
                  );
                  setUndo(null);
                  await refreshTaskData();
                  notify("已撤销拖动");
                } catch (e) {
                  notify((e as Error).message);
                } finally {
                  moveLock.current = false;
                  setMoving(false);
                }
              }}
            >
              <Undo2 size={16} />
            </button>}
            <div className="task-toolbar-actions">
              <button
                disabled={syncing || moving || !!editing || !connection?.enabled}
                title={!connection?.enabled ? "请先在设置中配置并启用禅道连接" : "同步禅道项目与我负责的执行"}
                onClick={() => void syncZentao()}
              >
                <RefreshCw size={16} className={syncing ? "icon-spin" : undefined} />
                {syncing ? "正在同步…" : "同步禅道"}
              </button>
              <button className="primary" disabled={moving || syncing} onClick={() => openTask(blankTask())}>
                <Plus size={16} />
                新建任务
              </button>
            </div>
          </div>
          {moveError && (
            <div className="notice" role="alert">
              <p className="error">{moveError}</p>
              {moveError.includes("HTTP 401") && (
                <button onClick={() => navigate("/settings?tab=zentao")}>
                  重新登录禅道
                </button>
              )}
              <button className="text-link" onClick={() => setMoveError("")}>
                关闭提示
              </button>
            </div>
          )}
          {view === "calendar" ? (
            <CalendarView
              tasks={calendarTasks}
              onEdit={openTask}
              onCreate={(schedule) => openTask({ ...blankTask(), schedule })}
              onChange={async (task, schedule) => {
                if (moveLock.current || syncLock.current || editing)
                  throw Error("请等待当前任务操作完成。");
                moveLock.current = true;
                setMoving(true);
                try {
                  await retryWhileSyncing(() => api.save("task", { ...task, schedule }));
                  await refresh();
                } finally {
                  moveLock.current = false;
                  setMoving(false);
                }
              }}
            />
          ) : completionReview ? (
            <TaskCompletionReview
              review={completionReview}
              projects={data.projects}
              onOpen={openTask}
              onRemote={(task) => void openRemote(task)}
            />
          ) : view === "list" || closedFilter ? (
            <>
              {taskRows(listPage.tasks)}
              <LoadMoreSentinel state={listPage} />
            </>
          ) : (
            <DndContext
              onDragEnd={move}
              onDragStart={({ active }) =>
                setDragging(loadedTasksById.get(String(active.id)) ?? null)
              }
              onDragCancel={() => setDragging(null)}
              sensors={sensors}
              collisionDetection={boardCollision}
            >
              <div className="board">
                {(["todo", "doing", "done", "suspended"] as const).map((s) => (
                  <Column
                    key={s}
                    status={s}
                    count={
                      status === "all" || status === s
                        ? boardCounts?.[s] ?? columnTasks[s].length
                        : 0
                    }
                  >
                    {columnEnabled(s) &&
                      columnTasks[s].map((t) => (
                        <Fragment key={t.id}>
                          <BoardSlot
                            status={s}
                            beforeId={t.id}
                            active={!!dragging && !moving && !syncing}
                          />
                          <Card
                            task={t}
                            disabled={moving || syncing}
                            project={
                              data.projects.find((p) => p.id === t.projectId)
                                ?.name
                            }
                            onOpen={() => openTask(t)}
                            onRemote={
                              t.source === "zentao"
                                ? () => void openRemote(t)
                                : undefined
                            }
                          />
                        </Fragment>
                      ))}
                    <BoardSlot
                      status={s}
                      beforeId={null}
                      active={!!dragging && !moving && !syncing}
                    />
                    {columnEnabled(s) && (
                      <LoadMoreSentinel state={columnPages[s]} />
                    )}
                    <button
                      className="add-task"
                      disabled={moving || syncing}
                      onClick={() => openTask({ ...blankTask(), status: s })}
                    >
                      <Plus size={14} />
                      添加任务
                    </button>
                  </Column>
                ))}
              </div>
              {closedTotal > 0 && (
                <details className="task-board-closed">
                  <summary>已关闭（{closedTotal}）</summary>
                  {taskRows(closedPage.tasks)}
                  <LoadMoreSentinel state={closedPage} />
                </details>
              )}
              <DragOverlay dropAnimation={null}>
                {dragging && (
                  <article className="task-card drag-preview">
                    <small>移动到任意状态或卡片之间</small>
                    <strong>{dragging.title}</strong>
                  </article>
                )}
              </DragOverlay>
            </DndContext>
          )}
        </>
      )}
      {editing && (
        <TaskEditor
          task={editing}
          data={data}
          refresh={refreshTaskData}
          notify={notify}
          onClose={() => setEditing(null)}
        />
      )}
    </>
  );
}
export function Projects({
  data,
  refresh,
  notify,
  search = "",
}: PageProps & { search?: string }) {
  const navigate = useNavigate();
  const [edit, setEdit] = useState<Project | null>(null),
    [error, setError] = useState(""),
    [projectFilter, setProjectFilter] = useState(""),
    [task, setTask] = useState<Task | null>(null);
  const syncLock = useRef(false);
  const [syncing, setSyncing] = useState(false);
  const mounted = useRef(true);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
    };
  }, []);
  const [syncError, setSyncError] = useState("");
  const connection = data.connections.find((c) => c.enabled) || data.connections[0];
  const taskCounts = new Map<string, Record<TaskStatus, number>>();
  const bugGroups = buildBugProjectIndex(data.projects, data.bugs);
  for (const item of data.tasks) {
    if (!item.projectId || item.closedWithoutCompletion) continue;
    const counts = taskCounts.get(item.projectId) || {
      todo: 0,
      doing: 0,
      done: 0,
      suspended: 0,
    };
    counts[item.status]++;
    taskCounts.set(item.projectId, counts);
  }
  const projects = data.projects
    .map((project) => {
      const clean = DOMPurify.sanitize(
        (project.description || "").replace(
          /<\/(?:p|div|li|h[1-6]|tr)>|<br\s*\/?>/gi,
          " ",
        ),
        { ALLOWED_TAGS: [], ALLOWED_ATTR: [] },
      );
      const description =
        new DOMParser()
          .parseFromString(clean, "text/html")
          .body.textContent?.replace(/\s+/g, " ")
          .trim() || "";
      return {
        project,
        description,
        counts: taskCounts.get(project.id) || {
          todo: 0,
          doing: 0,
          done: 0,
          suspended: 0,
        },
      };
    })
    .filter(({ project, description }) => {
      const searchable = (project.name + description + (project.owner || ""))
        .toLocaleLowerCase();
      return [search, projectFilter].every((term) =>
        searchable.includes(term.trim().toLocaleLowerCase()),
      );
    });
  async function syncZentaoProjects() {
    if (syncLock.current || !connection?.enabled) return;
    syncLock.current = true;
    setSyncing(true);
    setSyncError("");
    try {
      const result = await retryWhileSyncing(
        () =>
          command<string>("zentao_sync", {
            connectionId: connection.id,
          }),
        { aborted: () => !mounted.current },
      );
      if (!mounted.current) return;
      try {
        await refreshTaskSnapshot(refresh);
      } catch {
        if (mounted.current) {
          setSyncError("禅道同步已完成，但项目列表刷新失败，请刷新页面核对结果。");
        }
        return;
      }
      if (mounted.current) notify(result || "禅道项目同步完成", "statusbar");
    } catch (e) {
      if (!mounted.current && isSyncBusyError(e)) return;
      if (mounted.current) {
        setSyncError(e instanceof Error ? e.message : String(e));
      }
    } finally {
      syncLock.current = false;
      if (mounted.current) setSyncing(false);
    }
  }
  async function save(e: React.FormEvent) {
    e.preventDefault();
    try {
      await api.save("project", edit!);
      await refresh();
      setEdit(null);
    } catch (e) {
      setError((e as Error).message);
    }
  }
  return (
    <>
      <div className="toolbar projects-toolbar" role="group" aria-label="筛选项目">
        <label className="projects-filter-field">
          <span>项目</span>
          <span className="projects-filter-input">
            <Search size={15} aria-hidden="true" />
            <input
              type="search"
              aria-label="搜索项目名称、描述或负责人"
              placeholder="搜索项目名称、描述或负责人"
              value={projectFilter}
              onChange={(event) => setProjectFilter(event.target.value)}
            />
          </span>
        </label>
        <div className="projects-toolbar-actions">
          <button
            type="button"
            disabled={syncing || !connection?.enabled}
            title={!connection?.enabled ? "请先在设置中配置并启用禅道连接" : "同步禅道项目与执行并清理已删除项目"}
            onClick={() => void syncZentaoProjects()}
          >
            <RefreshCw size={16} className={syncing ? "icon-spin" : undefined} />
            {syncing ? "正在同步…" : "同步禅道项目"}
          </button>
          <button
            type="button"
            className="primary"
            disabled={syncing}
            onClick={() => {
              setError("");
              setEdit({
                id: crypto.randomUUID(),
                name: "",
                description: "",
                source: "local",
                status: "todo",
                owner: "",
              });
            }}
          >
            <Plus size={16} />
            新增项目
          </button>
        </div>
      </div>
      {syncError && (
        <div className="notice" role="alert">
          <p className="error">{syncError}</p>
          {syncError.includes("HTTP 401") && (
            <button onClick={() => navigate("/settings?tab=zentao")}>
              重新登录禅道
            </button>
          )}
          <button className="text-link" onClick={() => setSyncError("")}>
            关闭提示
          </button>
        </div>
      )}
      <div className="projects-table-wrap">
        {!!projects.length && (
          <table className="projects-table">
            <colgroup>
              <col className="project-main-col" />
              <col className="project-date-col" />
              <col className="project-progress-col" />
              <col className="project-bug-col" />
              <col className="project-actions-col" />
            </colgroup>
            <thead>
              <tr>
                <th scope="col">项目 / 负责人</th>
                <th scope="col">计划日期</th>
                <th scope="col">任务进度</th>
                <th scope="col">BUG 进度</th>
                <th scope="col">
                  <span className="muted">操作</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {projects.map(({ project: p, description, counts }) => {
                const total =
                  counts.todo + counts.doing + counts.done + counts.suspended;
                const bugKey = projectBugKey(p);
                const bugs = bugKey ? bugGroups.get(bugKey) : undefined;
                return (
                  <tr key={p.id}>
                    <td>
                      <div className="project-identity">
                        <FolderKanban
                          size={21}
                          className={
                            p.source === "zentao" ? "source-remote" : "muted"
                          }
                        />
                        <div className="project-copy">
                          <div className="project-name-line">
                            <button
                              className="project-name"
                              onClick={() => navigate("/tasks?project=" + p.id)}
                            >
                              {p.name}
                            </button>
                            {p.source === "zentao" && (
                              <button
                                className="icon-button"
                                title="在禅道中打开项目"
                                aria-label={`在禅道中打开项目：${p.name}`}
                                onClick={async () => {
                                  try {
                                    await openUrl(
                                      zentaoDetailUrl(p, data.connections),
                                    );
                                  } catch (error) {
                                    notify(
                                      error instanceof Error
                                        ? error.message
                                        : String(error),
                                    );
                                  }
                                }}
                              >
                                <ArrowUpRight size={15} />
                              </button>
                            )}
                            <span className={"tag " + p.status}>
                              {statuses[p.status]}
                            </span>
                          </div>
                          {description && (
                            <p
                              className="project-description"
                              title={description}
                            >
                              {description}
                            </p>
                          )}
                          <small>
                            {p.source === "zentao"
                              ? `禅道项目 #${p.remoteId || "—"}`
                              : "本地项目"}
                            <span aria-hidden="true"> · </span>
                            {p.owner || "未设置负责人"}
                          </small>
                        </div>
                      </div>
                    </td>
                    <td>
                      <div className="project-dates">
                        {p.source === "zentao" ? (
                          <>
                            <span>
                              <span>计划开始</span>
                              <time>{p.plannedStartDate || "未设置"}</time>
                            </span>
                            <span>
                              <span>计划结束</span>
                              <time>{p.plannedEndDate || "未设置"}</time>
                            </span>
                          </>
                        ) : (
                          <span>
                            <span>截止日期</span>
                            <time>{p.dueDate || "未设置"}</time>
                          </span>
                        )}
                      </div>
                    </td>
                    <td>
                      <button
                        className="project-progress"
                        onClick={() => navigate("/tasks?project=" + p.id)}
                        aria-label={`${p.name}：查看 ${total} 项任务`}
                      >
                        <span className="project-progress-heading">
                          <strong>{total} 项任务</strong>
                          <span>完成 {counts.done}</span>
                        </span>
                        <span
                          className="project-progress-track"
                          aria-hidden="true"
                        >
                          {(Object.keys(taskStatuses) as TaskStatus[]).map(
                            (status) =>
                              counts[status] > 0 && (
                                <span
                                  key={status}
                                  className={`project-progress-${status}`}
                                  style={{
                                    width: `${(counts[status] / total) * 100}%`,
                                  }}
                                />
                              ),
                          )}
                        </span>
                        <span className="project-task-breakdown">
                          {total
                            ? `待做 ${counts.todo} · 正在做 ${counts.doing}${counts.suspended ? ` · 挂起 ${counts.suspended}` : ""}`
                            : "暂无关联任务"}
                        </span>
                      </button>
                    </td>
                    <td>
                      <button
                        className="project-progress"
                        disabled={!bugKey}
                        aria-label={`${p.name}：查看 ${bugs?.total || 0} 个 BUG`}
                        onClick={() => {
                          if (bugKey)
                            navigate(
                              `/bugs?${new URLSearchParams({ project: bugKey })}`,
                            );
                        }}
                      >
                        <span className="project-progress-heading">
                          <strong>{bugs?.total || 0} 个 BUG</strong>
                          <span>解决 {bugs?.resolved || 0}</span>
                        </span>
                        <span
                          className="project-progress-track"
                          aria-hidden="true"
                        >
                          {(["active", "resolved", "closed"] as const).map(
                            (status) =>
                              !!bugs?.[status] && (
                                <span
                                  key={status}
                                  className={`project-bug-${status}`}
                                  style={{
                                    width: `${(bugs[status] / bugs.total) * 100}%`,
                                  }}
                                />
                              ),
                          )}
                        </span>
                        <span className="project-task-breakdown">
                          {bugs?.total
                            ? `待解决 ${bugs.active} · 已关闭 ${bugs.closed}`
                            : bugKey
                              ? "暂无关联 BUG"
                              : "未关联禅道"}
                        </span>
                      </button>
                    </td>
                    <td>
                      <div className="project-row-actions">
                        <button
                          title="添加任务"
                          aria-label={`为${p.name}添加任务`}
                          className="icon-button"
                          onClick={() =>
                            setTask({ ...blankTask(), projectId: p.id })
                          }
                        >
                          <Plus size={17} />
                        </button>
                        <button
                          title="编辑项目"
                          aria-label={`编辑项目${p.name}`}
                          className="icon-button"
                          onClick={() => {
                            setError("");
                            setEdit(p);
                          }}
                        >
                          <Pencil size={16} />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        )}
      </div>
      {!projects.length && (
        <div className="empty">
          <FolderKanban />
          <p>{data.projects.length ? "没有匹配的项目" : "还没有项目"}</p>
        </div>
      )}
      {edit && (
        <Modal title="项目详情" onClose={() => setEdit(null)}>
          <form onSubmit={save} className="form-grid">
            <label>
              项目名称
              <input
                required
                value={edit.name}
                disabled={edit.source === "zentao"}
                onChange={(e) => setEdit({ ...edit, name: e.target.value })}
              />
            </label>
            <label>
              描述
              <textarea
                rows={4}
                value={edit.description}
                onChange={(e) =>
                  setEdit({ ...edit, description: e.target.value })
                }
              />
            </label>
            <label>
              负责人
              <input
                value={edit.owner}
                onChange={(e) => setEdit({ ...edit, owner: e.target.value })}
              />
            </label>
            <div className="two-fields">
              <label>
                状态
                <GlassSelect
                  aria-label="项目状态"
                  value={edit.status}
                  onValueChange={(status) =>
                    setEdit({ ...edit, status: status as Status })
                  }
                  options={Object.entries(statuses).map(([value, label]) => ({
                    value,
                    label,
                  }))}
                />
              </label>
              {edit.source !== "zentao" && (
                <label>
                  截止日期
                  <input
                    type="date"
                    value={edit.dueDate || ""}
                    onChange={(e) =>
                      setEdit({ ...edit, dueDate: e.target.value })
                    }
                  />
                </label>
              )}
            </div>
            {edit.source === "zentao" && (
              <div className="two-fields">
                <label>
                  计划开始日期
                  <input readOnly value={edit.plannedStartDate || "未设置"} />
                </label>
                <label>
                  计划结束日期
                  <input readOnly value={edit.plannedEndDate || "未设置"} />
                </label>
              </div>
            )}
            {error && (
              <p className="error" role="alert">
                {error}
              </p>
            )}
            <footer>
              {edit.revision && edit.source === "local" && (
                <button
                  type="button"
                  className="danger"
                  onClick={async () => {
                    if (!confirm("删除这个项目？关联任务存在时将禁止删除。"))
                      return;
                    try {
                      await api.remove("project", edit.id, edit.revision);
                      await refresh();
                      setEdit(null);
                    } catch (e) {
                      setError((e as Error).message);
                    }
                  }}
                >
                  <Trash2 className="danger" size={15} />
                  删除
                </button>
              )}
              <button type="submit" className="primary">
                保存
              </button>
            </footer>
          </form>
        </Modal>
      )}
      {task && (
        <TaskEditor
          task={task}
          data={data}
          refresh={refresh}
          notify={notify}
          onClose={() => setTask(null)}
        />
      )}
    </>
  );
}
