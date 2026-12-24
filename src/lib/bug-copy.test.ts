import { describe, expect, it } from "vitest";
import {
  bugDetailUrl,
  formatBugAgentFooter,
  formatBugHistorySection,
  imageLink,
} from "./bug-copy";
import type { ZentaoBug, ZentaoBugHistoryEntry } from "./types";

const baseBug: Pick<
  ZentaoBug,
  "source" | "remoteId" | "connectionId" | "productName" | "projectName" | "status" | "readOnly"
> = {
  remoteId: "593",
  connectionId: "conn-1",
  productName: "安责险服务-人防",
  projectName: "安责险服务人防系统",
  status: "active",
  readOnly: false,
};

describe("formatBugAgentFooter", () => {
  it("active 禅道 BUG 包含 resolve 与 assign MCP 调用提示及多连接标识，不含令牌与 revision", () => {
    const text = formatBugAgentFooter(baseBug);
    expect(text).toContain("connectionId：conn-1");
    expect(text).toContain("产品：安责险服务-人防");
    expect(text).toContain("项目：安责险服务人防系统");
    expect(text).toContain("zentao_resolve_bug");
    expect(text).toContain("zentao_assign_bug");
    expect(text).toContain('"bug_id":"593"');
    expect(text).toContain('"connection_id":"conn-1"');
    expect(text).toContain('"resolved_build":"trunk"');
    expect(text).not.toContain("Bearer");
    expect(text).not.toContain("revision");
  });

  it("resolved 禅道 BUG 仅提示转派", () => {
    const text = formatBugAgentFooter({ ...baseBug, status: "resolved" });
    expect(text).toContain("zentao_assign_bug");
    expect(text).not.toContain("zentao_resolve_bug");
  });

  it("closed 与 readOnly BUG 不引导调用写入工具", () => {
    const closed = formatBugAgentFooter({ ...baseBug, status: "closed" });
    expect(closed).toContain("已关闭");
    expect(closed).not.toContain("zentao_resolve_bug");
    expect(closed).not.toContain("zentao_assign_bug");

    const readOnly = formatBugAgentFooter({ ...baseBug, readOnly: true });
    expect(readOnly).toContain("只读");
    expect(readOnly).not.toContain("zentao_resolve_bug");
    expect(readOnly).not.toContain("zentao_assign_bug");
  });

  it("本地 BUG 不附带禅道 MCP 写入指令", () => {
    const text = formatBugAgentFooter({
      ...baseBug,
      source: "local",
      connectionId: "",
    });
    expect(text).toContain("本地 BUG");
    expect(text).not.toContain("zentao_resolve_bug");
    expect(text).not.toContain("zentao_assign_bug");
  });
});

describe("formatBugHistorySection", () => {
  const detail = bugDetailUrl("https://invalid.example/zentao/", "100");

  it("无有效备注时返回空串", () => {
    const entries: ZentaoBugHistoryEntry[] = [
      { id: "1", actor: "张三", action: "opened", date: "2026-09-08 09:00:00", extra: "", comment: "", changes: [] },
      { id: "2", actor: "李四", action: "assigned", date: "2026-09-08 10:00:00", extra: "张三", comment: "<p>  </p>", changes: [] },
    ];
    expect(formatBugHistorySection(entries, detail, (html) => html.replace(/<[^>]+>/g, "").trim())).toBe("");
  });

  it("单条与多条备注按编号列表呈现，支持多行、图片链接与默认值", () => {
    const entries: ZentaoBugHistoryEntry[] = [
      { id: "1", actor: "测试同学", action: "opened", date: "2026-09-08 09:00:00", extra: "", comment: "创建问题", changes: [] },
      { id: "2", actor: "", action: "edited", date: null, extra: "", comment: "", changes: [] },
      {
        id: "3",
        actor: "",
        action: "commented",
        date: null,
        extra: "",
        comment: "第一行\n{708.png}",
        changes: [],
      },
    ];
    const result = formatBugHistorySection(entries, detail, (html, d) =>
      html.replace("{708.png}", imageLink("{708.png}", d)),
    );
    expect(result).toBe(
      [
        "历史记录：",
        "1. 2026-09-08 09:00:00 测试同学 备注：创建问题",
        "2. 时间未提供 未知操作人 备注：",
        "  第一行",
        "  图片：https://invalid.example/zentao/index.php?m=file&f=read&fileID=708",
      ].join("\n"),
    );
  });

  it("清洗图片链接查询参数，仅保留 m/f/fileID", () => {
    expect(imageLink("index.php?m=file&f=read&t=png&fileID=768&token=secret", detail)).toBe(
      "图片：https://invalid.example/zentao/index.php?m=file&f=read&fileID=768",
    );
  });
});
