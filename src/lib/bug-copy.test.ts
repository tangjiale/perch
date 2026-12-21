import { describe, expect, it } from "vitest";
import { formatBugAgentFooter } from "./bug-copy";
import type { ZentaoBug } from "./types";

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
