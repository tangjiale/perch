import { describe, expect, it } from "vitest";
import {
  DEFAULT_DELOGO_CONFIG,
  DELOGO_PRESET_RECTS,
  buildPreviewTimestamps,
  detectVideoPlatform,
  extractVideoUrls,
  formatMediaDuration,
  formatMediaSize,
  moveDelogoRect,
  normalizeDelogoConfig,
  rectFromDragPoints,
  resizeDelogoRect,
} from "./video-downloader";

describe("video-downloader helpers", () => {
  it("从整段分享文案中提取并去重链接，自动清理尾部中英文标点", () => {
    const text = [
      "7.12 复制打开抖音，看看【测试作品】 https://v.douyin.com/iAbCdEfG/！",
      "【B站分享】https://b23.tv/BV1xx411c7mD）。",
      "重复一遍 https://v.douyin.com/iAbCdEfG/",
      "直链：https://example.com/demo/clip.mp4，",
      "忽略 javascript:alert(1) 与 ftp://example.com/a.mp4",
    ].join("\n");

    expect(extractVideoUrls(text)).toEqual([
      "https://v.douyin.com/iAbCdEfG/",
      "https://b23.tv/BV1xx411c7mD",
      "https://example.com/demo/clip.mp4",
    ]);
  });

  it("识别常见视频平台", () => {
    expect(detectVideoPlatform("https://v.douyin.com/abc/")).toBe("抖音");
    expect(detectVideoPlatform("https://www.bilibili.com/video/BV1xx")).toBe("B站");
    expect(detectVideoPlatform("https://xhslink.com/xyz")).toBe("小红书");
    expect(detectVideoPlatform("https://www.youtube.com/watch?v=abc")).toBe("YouTube");
    expect(detectVideoPlatform("https://x.com/user/status/123")).toBe("X");
    expect(detectVideoPlatform("https://www.example.org/video.mp4")).toBe("example.org");
  });

  it("格式化时长与文件大小", () => {
    expect(formatMediaDuration(0)).toBe("");
    expect(formatMediaDuration(65)).toBe("01:05");
    expect(formatMediaDuration(3723)).toBe("1:02:03");
    expect(formatMediaSize(512)).toBe("512 B");
    expect(formatMediaSize(2048)).toBe("2 KB");
    expect(formatMediaSize(15 * 1024 * 1024)).toBe("15.0 MB");
  });

  it("归一化并钳位去角标水印区域配置", () => {
    expect(normalizeDelogoConfig()).toEqual(DEFAULT_DELOGO_CONFIG);
    expect(
      normalizeDelogoConfig({
        enabled: true,
        preset: "top_left",
        xPct: -5,
        yPct: 120,
        wPct: 200,
        hPct: 0,
      }),
    ).toEqual({
      enabled: true,
      preset: "top_left",
      mode: "smart",
      xPct: 0,
      yPct: 99,
      wPct: 100,
      hPct: 1,
    });
    expect(
      normalizeDelogoConfig({ enabled: true, preset: "top_right", mode: "soft" }),
    ).toEqual({
      enabled: true,
      preset: "top_right",
      mode: "soft",
      ...DELOGO_PRESET_RECTS.top_right,
    });
    expect(
      normalizeDelogoConfig({
        enabled: true,
        mode: "unknown" as unknown as "smart",
      }).mode,
    ).toBe("smart");
  });

  it("支持拖拽新建、平移、四角缩放框选区域与生成抓帧时间点", () => {
    // 反向拖拽也能正确生成正宽高矩形
    expect(rectFromDragPoints(96, 90, 80, 82)).toEqual({
      xPct: 80,
      yPct: 82,
      wPct: 16,
      hPct: 8,
    });
    // 过小拖拽保留最小尺寸 2%
    expect(rectFromDragPoints(99, 99, 99.5, 99.5)).toEqual({
      xPct: 98,
      yPct: 98,
      wPct: 2,
      hPct: 2,
    });
    // 平移边界钳位
    expect(moveDelogoRect({ xPct: 80, yPct: 80, wPct: 15, hPct: 10 }, 20, -90)).toEqual({
      xPct: 85,
      yPct: 0,
      wPct: 15,
      hPct: 10,
    });
    // 四角缩放并保证最小 2% 宽高
    expect(resizeDelogoRect({ xPct: 80, yPct: 80, wPct: 10, hPct: 10 }, "nw", -5, 5)).toEqual({
      xPct: 75,
      yPct: 85,
      wPct: 15,
      hPct: 5,
    });
    expect(resizeDelogoRect({ xPct: 80, yPct: 80, wPct: 10, hPct: 10 }, "se", -20, 30)).toEqual({
      xPct: 80,
      yPct: 80,
      wPct: 2,
      hPct: 20,
    });
    // 时间点生成
    expect(buildPreviewTimestamps(10).map((t) => t.sec)).toEqual([0, 3.3, 5, 8.5]);
    expect(buildPreviewTimestamps(null).map((t) => t.sec)).toEqual([0, 2, 5, 10]);
  });
});
