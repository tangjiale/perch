import { afterEach, expect, it, vi } from "vitest";
import { listen } from "@tauri-apps/api/event";
import { subscribeNative } from "./native-listener";

vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn() }));

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
  vi.mocked(listen).mockReset();
});

it("某个事件订阅失败时其他事件正常注册，重试有上限", async () => {
  vi.useFakeTimers();
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const off = vi.fn();
  vi.mocked(listen).mockImplementation(async name => {
    if (name === "mail-updated") throw new Error("模拟失败");
    return off;
  });
  const stopMail = subscribeNative("mail-updated", vi.fn());
  const stopTray = subscribeNative("tray-navigate", vi.fn());
  expect(listen).toHaveBeenCalledTimes(2);
  await vi.runAllTimersAsync();
  expect(listen).toHaveBeenCalledTimes(4);
  expect(warn).toHaveBeenCalledWith("原生事件订阅失败", "mail-updated");
  stopMail();
  stopTray();
  expect(off).toHaveBeenCalledOnce();
});

it("卸载取消重试并清理迟到的订阅", async () => {
  vi.useFakeTimers();
  const off = vi.fn();
  vi.mocked(listen).mockRejectedValueOnce(new Error()).mockResolvedValueOnce(off);
  const stop = subscribeNative("mail-updated", vi.fn());
  await Promise.resolve();
  stop();
  subscribeNative("apps-updated", vi.fn())();
  await vi.runAllTimersAsync();
  expect(off).toHaveBeenCalledOnce();
  expect(listen).toHaveBeenCalledTimes(2);
});
