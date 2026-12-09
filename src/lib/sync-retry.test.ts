import { describe, expect, it, vi } from "vitest";
import { isSyncBusyError, retryWhileSyncing } from "./sync-retry";

const busy = () => new Error("该禅道连接正在同步，请等待当前同步完成");

describe("retryWhileSyncing", () => {
  it("同步占用时等待后继续提交", async () => {
    const operation = vi
      .fn<() => Promise<string>>()
      .mockRejectedValueOnce(busy())
      .mockRejectedValueOnce(busy())
      .mockResolvedValue("ok");
    await expect(retryWhileSyncing(operation, { delayMs: 0 })).resolves.toBe(
      "ok",
    );
    expect(operation).toHaveBeenCalledTimes(3);
  });

  it("其他错误立即抛出且不重试", async () => {
    const operation = vi
      .fn<() => Promise<string>>()
      .mockRejectedValue(new Error("禅道权限不足"));
    await expect(
      retryWhileSyncing(operation, { delayMs: 0 }),
    ).rejects.toThrow("禅道权限不足");
    expect(operation).toHaveBeenCalledTimes(1);
  });

  it("关闭弹窗后停止等待并抛出同步错误", async () => {
    let aborted = false;
    const operation = vi.fn<() => Promise<string>>().mockImplementation(() => {
      aborted = true;
      return Promise.reject(busy());
    });
    await expect(
      retryWhileSyncing(operation, { delayMs: 0, aborted: () => aborted }),
    ).rejects.toThrow("正在同步");
    expect(operation).toHaveBeenCalledTimes(1);
  });
});

describe("isSyncBusyError", () => {
  it("识别同步锁提示", () => {
    expect(isSyncBusyError(busy())).toBe(true);
    expect(
      isSyncBusyError(new Error("禅道正在同步，请等待当前同步完成后再切换工作空间")),
    ).toBe(true);
    expect(isSyncBusyError("该禅道连接正在同步，请等待当前同步完成")).toBe(true);
    expect(isSyncBusyError(new Error("禅道权限不足"))).toBe(false);
  });
});
