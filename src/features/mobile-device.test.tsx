import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  DeviceDetails, ReplacementNotice, RevokeDialog, hasPairing, mobilePollDelay, type Device,
} from "./mobile-device";

const device: Device = {
  id: "ab12cd34-0000", name: "测试手机", agent: false,
  since: new Date(2026, 3, 1, 8, 11, 29).getTime(),
  lastSeenAt: new Date(2026, 3, 2, 18, 22, 36).getTime(),
  recentlyOnline: true,
};

describe("手机活动记录", () => {
  it("按本地时间展示毫秒时间戳，区分最后连接和配对时间", () => {
    const html = renderToStaticMarkup(<DeviceDetails device={device} running />);
    expect(html).toContain("最近在线");
    expect(html).toMatch(/最后连接时间[^<]*18:22:36/);
    expect(html).toMatch(/配对时间[^<]*08:11:29/);
    expect(html).toContain("AB12CD34");
    expect(html).not.toContain(device.id);
  });

  it("活动过期仍保留最后连接记录，服务关闭时也不显示在线", () => {
    const idle = renderToStaticMarkup(<DeviceDetails device={{ ...device, recentlyOnline: false }} running />);
    const stopped = renderToStaticMarkup(<DeviceDetails device={device} running={false} />);
    for (const html of [idle, stopped]) {
      expect(html).toContain("最近无活动");
      expect(html).toContain("18:22:36");
      expect(html).not.toMatch(/最近在线|断开|离线/);
    }
  });

  it("没有认证记录时不使用配对时间代替最后连接时间", () => {
    const unseen = { ...device, lastSeenAt: null, recentlyOnline: false };
    const html = renderToStaticMarkup(<DeviceDetails device={unseen} running />);
    expect(html).toMatch(/最后连接时间\s*暂无记录/);
    expect(html).toContain("最近无活动");
  });

  it("配对优先快速轮询，日常仅在服务运行且有设备时刷新", () => {
    expect(mobilePollDelay(true, true, 0)).toBe(1500);
    expect(mobilePollDelay(true, true, 3)).toBe(1500);
    expect(mobilePollDelay(false, true, 3)).toBe(15000);
    expect(mobilePollDelay(false, false, 3)).toBeNull();
    expect(mobilePollDelay(false, true, 0)).toBeNull();
  });
});

describe("配对授权确认", () => {
  it("相同编号不能代替完整 ID 和配对时间，活动刷新不影响授权", () => {
    expect(hasPairing([], device)).toBe(false);
    expect(hasPairing([{ ...device, id: "ab12cd34-1111" }], device)).toBe(false);
    expect(hasPairing([{ ...device, since: device.since + 1 }], device)).toBe(false);
    expect(hasPairing([{ ...device, lastSeenAt: null, agent: true }], device)).toBe(true);
  });

  it("移除弹框显示原编号，授权过期后不再提供移除操作", () => {
    const props = { device, busy: false, error: "", onClose() {}, onConfirm() {} };
    const current = renderToStaticMarkup(<RevokeDialog {...props} stale={false} />);
    expect(current).toContain("AB12CD34");
    expect(current).toContain("确认移除");
    const stale = renderToStaticMarkup(<RevokeDialog {...props} stale />);
    expect(stale).toContain("原授权已失效");
    expect(stale).not.toContain("确认移除");
  });

  it("仅重新配对时说明沿用编号、旧授权失效和 Agent 重新开启", () => {
    expect(renderToStaticMarkup(<ReplacementNotice code={null} />)).toBe("");
    const html = renderToStaticMarkup(<ReplacementNotice code="ef56ab78" />);
    expect(html).toContain("保留原配对编号");
    expect(html).toContain("EF56AB78");
    expect(html).toContain("旧授权将失效");
    expect(html).toMatch(/Agent.*重新开启/);
  });
});
