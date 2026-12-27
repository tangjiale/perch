import { expect, it } from "vitest";
import { mobileRefreshKeys } from "./mobile-updates";

const info = { workspaceId: "one", generationId: "current" };

it("隔离工作空间和还原前的移动端回执", () => {
  expect(mobileRefreshKeys(info, null)).toEqual([]);
  expect(mobileRefreshKeys(info, { ...info, kind: "task", workspaceId: "two" })).toEqual([]);
  expect(mobileRefreshKeys(info, { ...info, kind: "meeting", generationId: "old" })).toEqual([]);
});

it("手机操作会刷新关联页面，会议单独刷新", () => {
  const keys = (kind: string) => mobileRefreshKeys(info, { ...info, kind });
  expect(keys("task")).toEqual(expect.arrayContaining([["workspace"], ["requirements", "one"], ["task-page", "one"]]));
  expect(keys("bug")).toContainEqual(["workspace"]);
  expect(keys("requirement")).toContainEqual(["requirements", "one"]);
  expect(keys("meeting")).toEqual([["meetings"]]);
});
