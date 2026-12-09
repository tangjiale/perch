import type { Task, TaskStatus } from "./types";

export type TaskPageStatus = TaskStatus | "active" | "closed" | "all";

export interface TaskPageCursor {
  sortOrder: number;
  id: string;
}

export interface TaskCounts {
  todo: number;
  doing: number;
  suspended: number;
  done: number;
  closed: number;
}

export interface TaskPageQuery {
  status: TaskPageStatus;
  projectId?: string | null;
  search?: string;
  cursor?: TaskPageCursor | null;
  limit?: number;
}

export interface TaskPageResult {
  tasks: Task[];
  counts: TaskCounts;
  nextCursor: TaskPageCursor | null;
}

export const taskPageSize = 10;

export const taskPageKey = (workspaceId: string) =>
  ["task-page", workspaceId] as const;

export function emptyTaskCounts(): TaskCounts {
  return { todo: 0, doing: 0, suspended: 0, done: 0, closed: 0 };
}

export function taskPageTotal(counts: TaskCounts, status: TaskPageStatus): number {
  if (status === "all")
    return (
      counts.todo + counts.doing + counts.suspended + counts.done + counts.closed
    );
  if (status === "active")
    return counts.todo + counts.doing + counts.suspended + counts.done;
  if (status === "closed") return counts.closed;
  return counts[status];
}

function compareTasks(a: Task, b: Task): number {
  return a.sortOrder - b.sortOrder || (a.id < b.id ? -1 : a.id > b.id ? 1 : 0);
}

function matchesStatus(task: Task, status: TaskPageStatus): boolean {
  if (status === "all") return true;
  if (status === "active") return !task.closedWithoutCompletion;
  if (status === "closed") return Boolean(task.closedWithoutCompletion);
  return !task.closedWithoutCompletion && task.status === status;
}

function afterCursor(task: Task, cursor: TaskPageCursor): boolean {
  return (
    task.sortOrder > cursor.sortOrder ||
    (task.sortOrder === cursor.sortOrder && task.id > cursor.id)
  );
}

/**
 * 浏览器预览没有原生分页时，用内存快照模拟同样的游标分页语义。
 */
export function queryLocalTaskPage(
  tasks: Task[],
  query: TaskPageQuery,
): TaskPageResult {
  const term = (query.search || "").trim().toLocaleLowerCase();
  const matched = tasks.filter(
    (task) =>
      (!query.projectId || task.projectId === query.projectId) &&
      (!term ||
        `${task.title} ${task.notes}`.toLocaleLowerCase().includes(term)),
  );
  const counts = emptyTaskCounts();
  for (const task of matched) {
    if (task.closedWithoutCompletion) counts.closed += 1;
    else counts[task.status] += 1;
  }
  const limit = Math.max(1, Math.min(query.limit ?? taskPageSize, 100));
  const column = matched.filter((task) => matchesStatus(task, query.status)).sort(compareTasks);
  const start = query.cursor
    ? column.findIndex((task) => afterCursor(task, query.cursor!))
    : 0;
  const remaining = start < 0 ? [] : column.slice(start);
  const page = remaining.slice(0, limit);
  const hasMore = remaining.length > limit;
  const last = page[page.length - 1];
  return {
    tasks: page,
    counts,
    nextCursor: hasMore && last ? { sortOrder: last.sortOrder, id: last.id } : null,
  };
}
