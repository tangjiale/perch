import { describe, expect, it } from "vitest";
import { buildMcpPreviewSnippet, PERCH_MCP_TOOLS } from "./mcp-server-snippets";

const endpoint = "http://127.0.0.1:19480/mcp";

describe("mcp-server-snippets", () => {
  it("generates auth placeholder when token is hidden and real token when revealed", () => {
    const hidden = buildMcpPreviewSnippet("claude_code", endpoint, true, null);
    expect(hidden).toContain("claude mcp add --transport http perch");
    expect(hidden).toContain("<PERCH_MCP_TOKEN>");

    const revealed = buildMcpPreviewSnippet("claude_code", endpoint, true, "perch_mcp_abc");
    expect(revealed).toContain("Authorization: Bearer perch_mcp_abc");
    expect(revealed).not.toContain("<PERCH_MCP_TOKEN>");
  });

  it("omits Authorization header when auth is disabled", () => {
    for (const target of [
      "claude_code",
      "codex",
      "cursor",
      "antigravity",
      "generic_json",
      "stdio_bridge",
    ] as const) {
      const text = buildMcpPreviewSnippet(target, endpoint, false, "unused");
      expect(text).not.toContain("Authorization");
    }
  });

  it("builds valid JSON for cursor, antigravity, generic_json and stdio_bridge", () => {
    const cursor = JSON.parse(buildMcpPreviewSnippet("cursor", endpoint, true, "tok"));
    expect(cursor.mcpServers.perch.url).toBe(endpoint);
    expect(cursor.mcpServers.perch.type).toBeUndefined();
    expect(cursor.mcpServers.perch.headers.Authorization).toBe("Bearer tok");

    const generic = JSON.parse(buildMcpPreviewSnippet("generic_json", endpoint, true, "tok"));
    expect(generic.mcpServers.perch.type).toBe("http");

    const bridge = JSON.parse(buildMcpPreviewSnippet("stdio_bridge", endpoint, true, "tok"));
    expect(bridge.mcpServers.perch.command).toBe("npx");
    expect(bridge.mcpServers.perch.args).toContain("mcp-remote");
    expect(bridge.mcpServers.perch.args).toContain("Authorization: Bearer tok");
  });

  it("builds agent prompt containing all exposed tools", () => {
    const prompt = buildMcpPreviewSnippet("agent_prompt", endpoint, true, null);
    for (const tool of PERCH_MCP_TOOLS) {
      expect(prompt).toContain(tool.name);
    }
    expect(prompt).toContain(endpoint);
    expect(PERCH_MCP_TOOLS.map((t) => t.name)).toContain("zentao_resolve_bug");
    expect(PERCH_MCP_TOOLS.map((t) => t.name)).toContain("zentao_assign_bug");
  });
});
