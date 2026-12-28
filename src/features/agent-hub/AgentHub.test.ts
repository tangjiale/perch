import { describe, expect, it, vi } from "vitest";
import { restoreLiveText } from "../AgentHub";

vi.mock("../../lib/api", () => ({ api: {}, native: false }));

describe("AgentHub 切入运行中的会话", () => {
  const chunks = [{ seq: 1, text: "哈" }, { seq: 2, text: "哈" }];
  it("相同片段也要按序显示", () => {
    expect(restoreLiveText("哈", 1, chunks)).toEqual({ text: "哈哈", seq: 2 });
  });
  it("忽略快照已经包含的在途片段", () => {
    expect(restoreLiveText("哈哈", 2, chunks)).toEqual({ text: "哈哈", seq: 2 });
  });
  it("快照为空时按收到的顺序拼接并去重", () => {
    expect(restoreLiveText("", 0, [...chunks, ...chunks])).toEqual({ text: "哈哈", seq: 2 });
  });
});
