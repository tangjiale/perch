import type {
  OpenSourceTool,
  OpenSourceToolCategory,
  OpenSourceToolKind,
} from "./types";

export const OPEN_SOURCE_TOOL_KINDS: { value: OpenSourceToolKind; label: string }[] = [
  { value: "opensource", label: "开源项目" },
  { value: "plugin", label: "插件" },
  { value: "software", label: "软件" },
  { value: "tool", label: "工具" },
];

export const OPEN_SOURCE_TOOL_KIND_LABEL: Record<OpenSourceToolKind, string> = {
  opensource: "开源项目",
  plugin: "插件",
  software: "软件",
  tool: "工具",
};

export const UNGROUPED_CATEGORY = "__uncategorized__";

export function safeWebUrl(value: string): string | null {
  const trimmed = value.trim();
  const authority = /^https?:\/\/([^/?#]+)/i.exec(trimmed)?.[1];
  if (!authority || authority.includes("@") || /[\\\p{White_Space}\p{Cc}]/u.test(trimmed)) {
    return null;
  }
  try {
    const parsed = new URL(trimmed);
    return ["http:", "https:"].includes(parsed.protocol) && parsed.hostname ? parsed.href : null;
  } catch {
    return null;
  }
}

export function compactDisplayUrl(value: string): string {
  try {
    const parsed = new URL(value);
    const path = parsed.pathname === "/" ? "" : parsed.pathname;
    return `${parsed.host}${path}`;
  } catch {
    return value;
  }
}

export function normalizeTags(tags: string[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of tags) {
    const tag = raw.trim();
    if (!tag) continue;
    const key = tag.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(tag);
    if (out.length >= 20) break;
  }
  return out;
}

export function parseTagInput(raw: string): string[] {
  return normalizeTags(raw.split(/[,，\n]/));
}

export function collectAllTags(tools: OpenSourceTool[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const tool of tools) {
    for (const tag of tool.tags) {
      const trimmed = tag.trim();
      if (!trimmed) continue;
      const key = trimmed.toLowerCase();
      if (seen.has(key)) continue;
      seen.add(key);
      out.push(trimmed);
    }
  }
  return out.sort((a, b) => a.localeCompare(b, "zh-CN"));
}

export interface OpenSourceToolFilter {
  kind: OpenSourceToolKind | "all";
  categoryId: string;
  tag: string;
  favoriteOnly: boolean;
  query: string;
}

export function filterOpenSourceTools(
  tools: OpenSourceTool[],
  filter: OpenSourceToolFilter,
  categoryNames: Map<string, string>,
): OpenSourceTool[] {
  const keyword = filter.query.trim().toLowerCase();
  const tagKey = filter.tag.trim().toLowerCase();
  return tools.filter((item) => {
    if (filter.kind !== "all" && item.kind !== filter.kind) return false;
    if (filter.favoriteOnly && !item.favorite) return false;
    if (filter.categoryId) {
      if (filter.categoryId === UNGROUPED_CATEGORY) {
        if (item.categoryId !== null) return false;
      } else if (item.categoryId !== filter.categoryId) {
        return false;
      }
    }
    if (tagKey && !item.tags.some((t) => t.trim().toLowerCase() === tagKey)) {
      return false;
    }
    if (keyword) {
      const categoryName = item.categoryId ? categoryNames.get(item.categoryId) ?? "" : "";
      const haystack = [
        item.name,
        item.url,
        item.description,
        OPEN_SOURCE_TOOL_KIND_LABEL[item.kind],
        categoryName,
        ...item.tags,
      ]
        .join("\n")
        .toLowerCase();
      if (!haystack.includes(keyword)) return false;
    }
    return true;
  });
}

function escapeMarkdownLinkText(text: string): string {
  return text.replace(/\\/g, "\\\\").replace(/\[/g, "\\[").replace(/\]/g, "\\]");
}

export function formatOpenSourceToolsMarkdown(
  tools: OpenSourceTool[],
  categories: OpenSourceToolCategory[],
  title = "开源工具清单",
): string {
  const categoryNameMap = new Map(categories.map((c) => [c.id, c.name]));
  const grouped = new Map<string, OpenSourceTool[]>();
  for (const tool of tools) {
    const key =
      tool.categoryId && categoryNameMap.has(tool.categoryId)
        ? categoryNameMap.get(tool.categoryId)!
        : "未分类";
    const list = grouped.get(key) ?? [];
    list.push(tool);
    grouped.set(key, list);
  }

  const orderedGroups = Array.from(grouped.keys()).sort((a, b) => {
    if (a === "未分类") return 1;
    if (b === "未分类") return -1;
    return a.localeCompare(b, "zh-CN");
  });

  const lines: string[] = [`# ${title}`, "", `> 共收录 ${tools.length} 项。`, ""];
  if (tools.length === 0) {
    lines.push("暂无条目。");
    return lines.join("\n");
  }

  for (const groupName of orderedGroups) {
    lines.push(`## ${groupName}`, "");
    const items = grouped.get(groupName) ?? [];
    for (const item of items) {
      const star = item.favorite ? "★ " : "";
      const safeName = escapeMarkdownLinkText(item.name);
      const kindLabel = OPEN_SOURCE_TOOL_KIND_LABEL[item.kind];
      const tagSuffix = item.tags.length > 0 ? ` · ${item.tags.map((t) => `\`${t}\``).join(" ")}` : "";
      lines.push(`- ${star}[${safeName}](${item.url})（${kindLabel}）${tagSuffix}`);
      if (item.description.trim()) {
        for (const descLine of item.description.trim().split(/\r?\n/)) {
          if (descLine.trim()) lines.push(`  - ${descLine.trim()}`);
        }
      }
    }
    lines.push("");
  }

  return lines.join("\n").trimEnd() + "\n";
}
