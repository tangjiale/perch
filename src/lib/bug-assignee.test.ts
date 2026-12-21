import { describe, expect, it } from "vitest";
import {
  matchAssigneeByNameOrAccount,
  resolveDefaultBugAssignee,
  toBugHistoryMeta,
} from "./bug-assignee";
import type { ZentaoAssignee, ZentaoBugHistory } from "./types";

const people: ZentaoAssignee[] = [
  { account: "boss", realname: "负责人" },
  { account: "zhangsan", realname: "张三" },
  { account: "dup1", realname: "重名" },
  { account: "dup2", realname: "重名" },
  { account: "reporter", realname: "测试同学" },
];

const baseBug = {
  assignedTo: "me",
  assignedToName: "我自己",
  lastAssignedTo: "prev",
  openedBy: "reporter",
  openedByName: "测试同学",
};

function makeHistory(overrides: Partial<ZentaoBugHistory> = {}): ZentaoBugHistory {
  return {
    assignedBy: null,
    assignedByAccount: null,
    assignedAt: null,
    createdBy: "测试同学",
    createdByAccount: "reporter",
    entries: [],
    ...overrides,
  };
}

describe("bug-assignee", () => {
  it("assign 命中 assignedByAccount 时直接返回指派人账号", () => {
    const history = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "负责人",
        assignedByAccount: "boss",
        entries: [
          {
            id: "2",
            actor: "负责人",
            action: "assigned",
            date: "2026-10-08 12:00:00",
            extra: "我自己",
            comment: "",
            changes: [],
          },
        ],
      }),
    );

    expect(
      resolveDefaultBugAssignee({ action: "assign", bug: baseBug, history, people: [] }),
    ).toEqual({
      account: "boss",
      name: "负责人",
      resolved: true,
    });
  });

  it("assign 仅返回姓名字符串时唯一匹配对应 account，重名或不存在则安全回退", () => {
    const uniqueHistory = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "张三",
        assignedByAccount: null,
        entries: [
          {
            id: "2",
            actor: "张三",
            action: "assigned",
            date: "2026-10-08 12:00:00",
            extra: "我自己",
            comment: "",
            changes: [],
          },
        ],
      }),
    );
    expect(
      resolveDefaultBugAssignee({ action: "assign", bug: baseBug, history: uniqueHistory, people }),
    ).toEqual({
      account: "zhangsan",
      name: "张三",
      resolved: true,
    });

    const dupHistory = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "重名",
        assignedByAccount: null,
      }),
    );
    expect(
      resolveDefaultBugAssignee({ action: "assign", bug: baseBug, history: dupHistory, people }),
    ).toEqual({
      account: "me",
      name: "我自己",
      resolved: false,
    });

    const missingHistory = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "不存在的人",
        assignedByAccount: null,
      }),
    );
    expect(
      resolveDefaultBugAssignee({ action: "assign", bug: baseBug, history: missingHistory, people }),
    ).toEqual({
      account: "me",
      name: "我自己",
      resolved: false,
    });
  });

  it("assign 遇到 assignedBy 本身是账号字符串时优先按 account 精确命中", () => {
    expect(matchAssigneeByNameOrAccount("zhangsan", people)).toEqual({
      account: "zhangsan",
      realname: "张三",
    });

    const history = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "zhangsan",
        assignedByAccount: null,
      }),
    );
    expect(
      resolveDefaultBugAssignee({ action: "assign", bug: baseBug, history, people }),
    ).toEqual({
      account: "zhangsan",
      name: "张三",
      resolved: true,
    });
  });

  it("assign 遇到有明确指派人但无法唯一匹配时不误回退到创建人", () => {
    const history = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "重名",
        assignedByAccount: null,
        entries: [
          {
            id: "1",
            actor: "测试同学",
            action: "opened",
            date: "2026-10-08 10:00:00",
            extra: "",
            comment: "",
            changes: [],
          },
        ],
      }),
    );
    const result = resolveDefaultBugAssignee({
      action: "assign",
      bug: baseBug,
      history,
      people,
    });
    expect(result.account).toBe("me");
    expect(result.resolved).toBe(false);
  });

  it("assign 遇到无独立指派记录时回退到创建人", () => {
    const history = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: null,
        assignedByAccount: null,
        entries: [
          {
            id: "1",
            actor: "测试同学",
            action: "opened",
            date: "2026-10-08 10:00:00",
            extra: "",
            comment: "",
            changes: [],
          },
        ],
      }),
    );
    expect(
      resolveDefaultBugAssignee({ action: "assign", bug: baseBug, history, people: [] }),
    ).toEqual({
      account: "reporter",
      name: "测试同学",
      resolved: true,
    });
  });

  it("resolve 仍默认创建人，activate 仍沿用 assignedTo 或 lastAssignedTo", () => {
    const history = toBugHistoryMeta(
      "b1",
      makeHistory({
        assignedBy: "负责人",
        assignedByAccount: "boss",
        entries: [
          {
            id: "2",
            actor: "负责人",
            action: "assigned",
            date: "2026-10-08 12:00:00",
            extra: "我自己",
            comment: "",
            changes: [],
          },
        ],
      }),
    );
    expect(
      resolveDefaultBugAssignee({ action: "resolve", bug: baseBug, history, people }),
    ).toEqual({
      account: "reporter",
      name: "测试同学",
      resolved: true,
    });
    expect(
      resolveDefaultBugAssignee({
        action: "activate",
        bug: { ...baseBug, assignedTo: "", lastAssignedTo: "prev" },
        history,
        people,
      }),
    ).toEqual({
      account: "prev",
      name: "我自己",
      resolved: true,
    });
  });
});
