import { useInfiniteQuery } from "@tanstack/react-query";
import { useCallback, useEffect, useMemo, useRef } from "react";
import type { RefObject } from "react";
import { api, native } from "../lib/api";
import {
  queryLocalTaskPage,
  taskPageKey,
  taskPageSize,
} from "../lib/task-page";
import type {
  TaskCounts,
  TaskPageCursor,
  TaskPageQuery,
} from "../lib/task-page";
import type { Task } from "../lib/types";

export interface TaskPageState {
  tasks: Task[];
  counts: TaskCounts | undefined;
  hasMore: boolean;
  loading: boolean;
  loadingMore: boolean;
  error: string | null;
  loadMore: () => void;
  retry: () => void;
}

interface UseTaskPageOptions {
  workspaceId: string;
  query: TaskPageQuery;
  fallbackTasks: Task[];
  enabled: boolean;
}

/**
 * 按游标分页读取任务；原生环境走 SQLite，浏览器预览在快照上模拟同样语义。
 */
export function useTaskPage({
  workspaceId,
  query,
  fallbackTasks,
  enabled,
}: UseTaskPageOptions): TaskPageState {
  const limit = query.limit ?? taskPageSize;
  const result = useInfiniteQuery({
    queryKey: [
      ...taskPageKey(workspaceId),
      query.status,
      query.projectId ?? "",
      query.search ?? "",
    ],
    queryFn: ({ pageParam }) => {
      const next: TaskPageQuery = {
        ...query,
        limit,
        cursor: pageParam as TaskPageCursor | null,
      };
      return native
        ? api.taskPage(next)
        : Promise.resolve(queryLocalTaskPage(fallbackTasks, next));
    },
    initialPageParam: null as TaskPageCursor | null,
    getNextPageParam: (last) => last.nextCursor,
    enabled,
  });
  const tasks = useMemo(() => {
    const seen = new Set<string>();
    const list: Task[] = [];
    for (const page of result.data?.pages ?? []) {
      for (const task of page.tasks) {
        if (seen.has(task.id)) continue;
        seen.add(task.id);
        list.push(task);
      }
    }
    return list;
  }, [result.data]);
  const loadMore = useCallback(() => {
    if (result.hasNextPage && !result.isFetchingNextPage)
      void result.fetchNextPage();
  }, [result.hasNextPage, result.isFetchingNextPage, result.fetchNextPage]);
  const retry = useCallback(() => {
    void result.refetch();
  }, [result.refetch]);
  return {
    tasks,
    counts: result.data?.pages[0]?.counts,
    hasMore: Boolean(result.hasNextPage),
    loading: enabled && result.isPending,
    loadingMore: result.isFetchingNextPage,
    error: result.error
      ? result.error instanceof Error
        ? result.error.message
        : String(result.error)
      : null,
    loadMore,
    retry,
  };
}

/**
 * 滚动到哨兵元素时触发加载下一页；用于各看板列与列表底部。
 */
export function useLoadMoreSentinel(
  loadMore: () => void,
  enabled: boolean,
): RefObject<HTMLDivElement | null> {
  const node = useRef<HTMLDivElement | null>(null);
  const callback = useRef(loadMore);
  useEffect(() => {
    callback.current = loadMore;
  }, [loadMore]);
  useEffect(() => {
    if (!enabled || !node.current) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) callback.current();
      },
      { rootMargin: "240px 0px" },
    );
    observer.observe(node.current);
    return () => observer.disconnect();
  }, [enabled]);
  return node;
}
