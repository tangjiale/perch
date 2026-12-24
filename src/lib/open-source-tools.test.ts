import { describe, expect, it } from "vitest";
import {
  collectAllTags,
  filterOpenSourceTools,
  formatOpenSourceToolsHtml,
  formatOpenSourceToolsMarkdown,
  normalizeTags,
  parseTagInput,
  safeWebUrl,
  toolCategoryNames,
  toolCategoryFields,
} from "./open-source-tools";
import type { OpenSourceTool, OpenSourceToolCategory } from "./types";

const categories: OpenSourceToolCategory[] = [
  { id: "c1", name: "效率软件", createdAt: "", updatedAt: "", revision: 1 },
  { id: "c2", name: "AI 生态", createdAt: "", updatedAt: "", revision: 1 },
];

const tools: OpenSourceTool[] = [
  {
    id: "t1",
    name: "Raycast [macOS]",
    kind: "software",
    categoryId: "c1",
    url: "https://www.raycast.com/",
    description: "快速启动器\n支持丰富插件",
    tags: ["macOS", "免费"],
    logo: "",
    favorite: true,
    createdAt: "",
    updatedAt: "",
    revision: 1,
  },
  {
    id: "t2",
    name: "Tauri",
    kind: "opensource",
    categoryId: null,
    url: "https://tauri.app/",
    description: "Rust 桌面应用框架",
    tags: ["Rust", "macOS"],
    logo: "",
    favorite: false,
    createdAt: "",
    updatedAt: "",
    revision: 1,
  },
];

describe("open-source-tools helpers", () => {
  it("exports standalone HTML with safe links and escaped text", () => {
    const html = formatOpenSourceToolsHtml([
      { ...tools[0], description: "<script>alert(1)</script>", tags: ["A&B"] },
      { ...tools[1], url: "javascript:alert(1)" },
    ], categories);
    expect(html).toContain("<h2>效率软件</h2>");
    expect(html).toContain('href="https://www.raycast.com/"');
    expect(html).toContain("&lt;script&gt;");
    expect(html).toContain("#A&amp;B");
    expect(html).not.toMatch(/<script|javascript:/i);
  });

  it("validates web URLs safely", () => {
    expect(safeWebUrl("https://github.com/tauri-apps/tauri")).toBe(
      "https://github.com/tauri-apps/tauri",
    );
    expect(safeWebUrl("javascript:alert(1)")).toBeNull();
    expect(safeWebUrl("https://user:pass@example.com")).toBeNull();
    expect(safeWebUrl("ftp://example.com")).toBeNull();
  });

  it("normalizes and deduplicates tags case-insensitively", () => {
    expect(normalizeTags(["macOS", "macos", "  AI  ", ""])).toEqual(["macOS", "AI"]);
    expect(parseTagInput("AI，Rust, rust\n免费")).toEqual(["AI", "Rust", "免费"]);
    expect(collectAllTags(tools)).toEqual(["免费", "macOS", "Rust"]);
  });

  it("uses one category per tool and combines it with tags, favorite and search", () => {
    const names = toolCategoryNames(categories);
    const filter = { categoryId: "software", tag: "", favoriteOnly: false, query: "" };
    expect(filterOpenSourceTools(tools, filter, names)).toEqual([]);
    expect(toolCategoryFields("c1", "software")).toEqual({ kind: "software", categoryId: "c1" });
    expect(toolCategoryFields("skill", "software")).toEqual({ kind: "skill", categoryId: null });
    expect(
      filterOpenSourceTools(
        tools,
        { categoryId: "opensource", tag: "", favoriteOnly: false, query: "" },
        names,
      ).map((t) => t.id),
    ).toEqual(["t2"]);

    expect(
      filterOpenSourceTools(
        tools,
        { categoryId: "c1", tag: "MACOS", favoriteOnly: true, query: "启动器" },
        names,
      ).map((t) => t.id),
    ).toEqual(["t1"]);
  });

  it("exports grouped markdown with escaped link names under the displayed category", () => {
    const md = formatOpenSourceToolsMarkdown(tools, categories, "我的开源工具");
    expect(md).toContain("# 我的开源工具");
    expect(md).toContain("## 效率软件");
    expect(md).toContain("## 开源项目");
    expect(md).not.toContain("（软件）");
    expect(md).toContain("★ [Raycast \\[macOS\\]](https://www.raycast.com/)");
    expect(md).toContain("  - 快速启动器");
    expect(md).toContain("  - 支持丰富插件");
  });
});
