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
  { value: "mcp", label: "MCP" },
  { value: "skill", label: "Skill" },
];

export function reservedCategoryName(name: string) {
  const key = name.trim().toLowerCase();
  return key === "全部" || OPEN_SOURCE_TOOL_KINDS.some((item) => item.label.toLowerCase() === key);
}

export function toolCategoryNames(categories: OpenSourceToolCategory[]) {
  const names = new Map<string, string>(OPEN_SOURCE_TOOL_KINDS.map(({ value, label }) => [value, label]));
  for (const { id, name } of categories) {
    // 旧数据可能与默认分类同名，保留独立入口以便重命名。
    names.set(id, reservedCategoryName(name) ? name + "（自定义）" : name);
  }
  return names;
}

// 旧记录保留原类型，移除自定义分类时可自动回到默认分类。
export function toolCategoryFields(value: string, fallback: OpenSourceToolKind) {
  const preset = OPEN_SOURCE_TOOL_KINDS.find((item) => item.value === value);
  return preset
    ? { kind: preset.value, categoryId: null }
    : { kind: fallback, categoryId: value };
}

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
    const category = item.categoryId ?? item.kind;
    if (filter.categoryId && category !== filter.categoryId) return false;
    if (filter.favoriteOnly && !item.favorite) return false;
    if (tagKey && !item.tags.some((t) => t.trim().toLowerCase() === tagKey)) {
      return false;
    }
    if (keyword) {
      const haystack = [
        item.name,
        item.url,
        item.description,
        categoryNames.get(category),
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

function exportGroups(tools: OpenSourceTool[], categories: OpenSourceToolCategory[]) {
  const categoryNameMap = toolCategoryNames(categories);
  const grouped = new Map<string, OpenSourceTool[]>();
  for (const tool of tools) {
    const key = tool.categoryId ?? tool.kind;
    const list = grouped.get(key) ?? [];
    list.push(tool);
    grouped.set(key, list);
  }

  return Array.from(grouped, ([id, items]) => ({
    groupName: categoryNameMap.get(id) ?? "未知分类",
    items,
  })).sort((a, b) => a.groupName.localeCompare(b.groupName, "zh-CN"));
}

export function formatOpenSourceToolsMarkdown(
  tools: OpenSourceTool[],
  categories: OpenSourceToolCategory[],
  title = "开源工具清单",
): string {
  const lines: string[] = [`# ${title}`, "", `> 共收录 ${tools.length} 项。`, ""];
  if (tools.length === 0) {
    lines.push("暂无条目。");
    return lines.join("\n");
  }

  for (const { groupName, items } of exportGroups(tools, categories)) {
    lines.push(`## ${groupName}`, "");
    for (const item of items) {
      const star = item.favorite ? "★ " : "";
      const safeName = escapeMarkdownLinkText(item.name);
      const tagSuffix = item.tags.length > 0 ? ` · ${item.tags.map((t) => `\`${t}\``).join(" ")}` : "";
      lines.push(`- ${star}[${safeName}](${item.url})${tagSuffix}`);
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

function escapeHtml(text: string) {
  return text.replaceAll("&", "&amp;").replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;").replaceAll('"', "&quot;").replaceAll("'", "&#39;");
}

export function formatOpenSourceToolsHtml(
  tools: OpenSourceTool[],
  categories: OpenSourceToolCategory[],
  title = "开源工具清单",
): string {
  const heading = escapeHtml(title);
  const lines = [`<!doctype html>
<html lang="zh-CN"><head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'">
<title>${heading}</title>
<style>
  :root { color-scheme: light dark; }
  body { max-width: 56rem; margin: auto; padding: 1.5rem; font: 1rem/1.6 system-ui,sans-serif; overflow-wrap: anywhere; }
  h1 { margin: 0; font-size: 1.6rem; }
  h2 { margin-bottom: 0; font-size: 1.2rem; }
  article { padding: .8rem 0; border-top: 1px solid #87969a55; }
  a { color: #176b82; font-weight: 600; text-underline-offset: .2em; }
  @media (prefers-color-scheme: dark) { a { color: #88d5ea; } }
  p { white-space: pre-wrap; margin: .3rem 0; }
  small { opacity: .8; }
</style></head><body>
<h1>${heading}</h1><small>共收录 ${tools.length} 项。</small>`];
  if (!tools.length) lines.push("<p>暂无条目。</p>");
  for (const { groupName, items } of exportGroups(tools, categories)) {
    lines.push(`<h2>${escapeHtml(groupName)}</h2>`);
    for (const item of items) {
      const url = safeWebUrl(item.url);
      const name = escapeHtml(item.name);
      const link = url ? `<a href="${escapeHtml(url)}" target="_blank" rel="noopener noreferrer">${name}</a>` : name;
      lines.push(`<article>${item.favorite ? "★ " : ""}${link}`);
      if (item.description) lines.push(`<p>${escapeHtml(item.description)}</p>`);
      if (item.tags.length) lines.push(`<small>${item.tags.map(tag => "#" + escapeHtml(tag)).join(" · ")}</small>`);
      lines.push("</article>");
    }
  }
  return [...lines, "</body></html>", ""].join("\n");
}
