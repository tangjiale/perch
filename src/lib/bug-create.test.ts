import { describe, expect, it } from "vitest";
import {
  filterExecutionsForProduct,
  resolveExecutionAfterProductChange,
} from "./bug-create";
import type { ZentaoBugCreateOptions } from "./types";

const executions: ZentaoBugCreateOptions["executions"] = [
  { id: "1", name: "未传产品字段" },
  { id: "2", name: "未关联产品", productIds: [] },
  { id: "3", name: "关联产品 A", productIds: ["11"] },
  { id: "4", name: "关联产品 A 和 B", productIds: ["11", "12"] },
  { id: "5", name: "仅关联产品 B", productIds: ["12"] },
];

describe("bug-create", () => {
  it("filterExecutionsForProduct 在未选产品时返回空数组", () => {
    expect(filterExecutionsForProduct(executions, "")).toEqual([]);
    expect(filterExecutionsForProduct(undefined, "11")).toEqual([]);
  });

  it("filterExecutionsForProduct 保留未关联产品和匹配当前产品的迭代", () => {
    expect(filterExecutionsForProduct(executions, "11").map((item) => item.id)).toEqual([
      "1",
      "2",
      "3",
      "4",
    ]);
    expect(filterExecutionsForProduct(executions, "12").map((item) => item.id)).toEqual([
      "1",
      "2",
      "4",
      "5",
    ]);
  });

  it("resolveExecutionAfterProductChange 在切换产品时保留兼容迭代并清空不兼容项", () => {
    expect(resolveExecutionAfterProductChange(executions, "12", "")).toBe("");
    expect(resolveExecutionAfterProductChange(executions, "12", "1")).toBe("1");
    expect(resolveExecutionAfterProductChange(executions, "12", "2")).toBe("2");
    expect(resolveExecutionAfterProductChange(executions, "12", "4")).toBe("4");
    expect(resolveExecutionAfterProductChange(executions, "12", "3")).toBe("");
    expect(resolveExecutionAfterProductChange(executions, "", "2")).toBe("");
  });
});
