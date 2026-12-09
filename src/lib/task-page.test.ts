import { describe, expect, it } from "vitest";
import { queryLocalTaskPage, taskPageTotal } from "./task-page";
import type { Task } from "./types";

function task(
  id: string,
  sortOrder: number,
  overrides: Partial<Task> = {},
): Task {
  return {
    id,
    title: `任务${id}`,
    notes: "",
    source: "local",
    status: "todo",
    priority: "normal",
    sortOrder,
    ...overrides,
  };
}

describe("queryLocalTaskPage", () => {
  it("按排序游标分页并在末页返回空游标", () => {
    const tasks = ["a", "b", "c"].map((id, index) =>
      task(id, (index + 1) * 10),
    );
    const first = queryLocalTaskPage(tasks, { status: "todo", limit: 2 });
    expect(first.tasks.map((item) => item.id)).toEqual(["a", "b"]);
    expect(first.nextCursor).toEqual({ sortOrder: 20, id: "b" });
    const second = queryLocalTaskPage(tasks, {
      status: "todo",
      limit: 2,
      cursor: first.nextCursor,
    });
    expect(second.tasks.map((item) => item.id)).toEqual(["c"]);
    expect(second.nextCursor).toBeNull();
  });

  it("统计各状态并单独计入已关闭任务", () => {
    const tasks = [
      task("todo", 10),
      task("doing", 20, { status: "doing" }),
      task("done", 30, { status: "done" }),
      task("closed", 40, { status: "done", closedWithoutCompletion: true }),
    ];
    const page = queryLocalTaskPage(tasks, { status: "all" });
    expect(page.tasks.map((item) => item.id)).toEqual([
      "todo",
      "doing",
      "done",
      "closed",
    ]);
    expect(page.counts).toEqual({
      todo: 1,
      doing: 1,
      suspended: 0,
      done: 1,
      closed: 1,
    });
    expect(taskPageTotal(page.counts, "all")).toBe(4);
    expect(taskPageTotal(page.counts, "active")).toBe(3);
    expect(taskPageTotal(page.counts, "todo")).toBe(1);
  });

  it("按项目与关键字筛选", () => {
    const tasks = [
      task("a", 10, { projectId: "p1", title: "甲项目" }),
      task("b", 20, { projectId: "p2", title: "乙项目" }),
      task("c", 30, { projectId: "p1", notes: "包含关键字" }),
    ];
    const byProject = queryLocalTaskPage(tasks, {
      status: "todo",
      projectId: "p2",
    });
    expect(byProject.tasks.map((item) => item.id)).toEqual(["b"]);
    const bySearch = queryLocalTaskPage(tasks, {
      status: "todo",
      search: "关键字",
    });
    expect(bySearch.tasks.map((item) => item.id)).toEqual(["c"]);
    expect(bySearch.counts.todo).toBe(1);
  });

  it("单状态列表不包含已关闭任务", () => {
    const tasks = [
      task("done", 10, { status: "done" }),
      task("closed", 20, { status: "done", closedWithoutCompletion: true }),
    ];
    expect(
      queryLocalTaskPage(tasks, { status: "done" }).tasks.map(
        (item) => item.id,
      ),
    ).toEqual(["done"]);
    expect(
      queryLocalTaskPage(tasks, { status: "closed" }).tasks.map(
        (item) => item.id,
      ),
    ).toEqual(["closed"]);
  });
});
