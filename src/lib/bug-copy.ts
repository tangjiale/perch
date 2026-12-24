import { DateTime } from "luxon";
import type { ZentaoBug, ZentaoBugHistoryEntry } from "./types";

export function bugDetailUrl(baseUrl: string, remoteId: string) {
  const url = new URL("index.php", baseUrl.replace(/\/?$/, "/"));
  if (!["http:", "https:"].includes(url.protocol) || url.username || url.password)
    throw new Error("请检查禅道连接地址");
  url.search = new URLSearchParams({ m: "bug", f: "view", bugID: remoteId }).toString();
  return url;
}

export function imageLink(source: string, detail?: URL) {
  if (!source || /^(data|blob|file):/i.test(source)) return "[图片无可分享链接]";
  const match = source.match(/^(?:\{|%7B)(\d+)\.(png|jpe?g|gif|webp)(?:\}|%7D)$/i);
  try {
    const url = new URL(match ? `index.php?m=file&f=read&fileID=${match[1]}` : source, detail);
    if (!["http:", "https:"].includes(url.protocol) || url.username || url.password)
      return "[图片无可分享链接]";
    // 只保留禅道文件路由参数，避免分享会话、签名或令牌。
    for (const key of new Set(url.searchParams.keys())) {
      if (!["m", "f", "fileID"].includes(key)) url.searchParams.delete(key);
    }
    url.hash = "";
    return "图片：" + url.href;
  } catch {
    return "[图片无可分享链接]";
  }
}

function htmlToCopyText(html: string, detail?: URL) {
  // template 内容保持离屏且不激活资源，只提取文本和图片地址。
  const template = document.createElement("template");
  template.innerHTML = html;
  const body = template.content;
  body.querySelectorAll("script,style,iframe,object,svg,noscript").forEach(node => node.remove());
  body.querySelectorAll("img").forEach(img => {
    img.replaceWith("\n" + imageLink(img.getAttribute("src")?.trim() ?? "", detail) + "\n");
  });
  body.querySelectorAll("br").forEach(node => node.replaceWith("\n"));
  body.querySelectorAll("td,th").forEach(node => node.after("\t"));
  body.querySelectorAll("p,div,tr,pre,blockquote,h1,h2,h3,h4,h5,h6").forEach(node => {
    node.before("\n");
    node.after("\n");
  });
  body.querySelectorAll("ol,ul").forEach(list => {
    Array.from(list.children).forEach((item, index) => {
      if (item.tagName !== "LI") return;
      item.prepend(list.tagName === "OL" ? `${index + 1}. ` : "- ");
      item.before("\n");
      item.after("\n");
    });
  });
  return body.textContent?.replace(/\u00a0/g, " ").replace(/[ \t]*\n(?:[ \t]*\n)*/g, "\n").trim() ?? "";
}

function formatHistoryDate(value: string | null) {
  if (!value) return "时间未提供";
  const parsed = DateTime.fromISO(value.replace(" ", "T"), { setZone: true });
  return parsed.isValid ? parsed.toFormat("yyyy-MM-dd HH:mm:ss") : value;
}

export function formatBugHistorySection(
  entries: ZentaoBugHistoryEntry[],
  detail?: URL,
  convertHtml: (html: string, detail?: URL) => string = htmlToCopyText,
) {
  const items: string[] = [];
  for (const entry of entries) {
    if (!entry.comment) continue;
    const content = convertHtml(entry.comment, detail).trim();
    if (!content) continue;
    const time = formatHistoryDate(entry.date);
    const actor = entry.actor?.trim() || "未知操作人";
    const index = items.length + 1;
    if (content.includes("\n") || content.includes("图片：")) {
      const indented = content
        .split("\n")
        .map(line => `  ${line}`)
        .join("\n");
      items.push(`${index}. ${time} ${actor} 备注：\n${indented}`);
    } else {
      items.push(`${index}. ${time} ${actor} 备注：${content}`);
    }
  }
  if (!items.length) return "";
  return ["历史记录：", ...items].join("\n");
}

export function formatBugCopy(
  bug: ZentaoBug,
  baseUrl?: string,
  historyEntries?: ZentaoBugHistoryEntry[],
) {
  const local = bug.source === "local";
  const detail = !local && baseUrl ? bugDetailUrl(baseUrl, bug.remoteId) : undefined;
  const steps = htmlToCopyText(bug.steps, detail);
  const parts = [
    `禅道地址：${detail?.href ?? (local ? "本地 BUG" : "连接不可用")}`,
    `bugId：${local ? bug.id : bug.remoteId}`,
    `标题：${bug.title}`,
    "复现步骤：",
    steps || "未填写",
  ];
  if (!local && historyEntries?.length) {
    const historySection = formatBugHistorySection(historyEntries, detail);
    if (historySection) parts.push("", historySection);
  }
  return parts.join("\n");
}

export function formatBugAgentFooter(
  bug: Pick<
    ZentaoBug,
    "source" | "remoteId" | "connectionId" | "productName" | "projectName" | "status" | "readOnly"
  >,
) {
  if (bug.source === "local") {
    return "来源：本地 BUG（不支持通过栖点禅道 MCP 写入，仅供上下文参考）";
  }

  const lines: string[] = [];
  if (bug.connectionId) lines.push(`connectionId：${bug.connectionId}`);
  if (bug.productName) lines.push(`产品：${bug.productName}`);
  if (bug.projectName) lines.push(`项目：${bug.projectName}`);

  lines.push("");
  lines.push("### 处理说明（栖点 MCP）");
  if (bug.readOnly === true) {
    lines.push("- 当前 BUG 为只读记录（仅供查看），请勿调用写入工具，仅作为问题上下文参考。");
    return lines.join("\n");
  }

  const connPart = bug.connectionId ? `，"connection_id": ${JSON.stringify(bug.connectionId)}` : "";
  if (bug.status === "active") {
    const resolveArgs = JSON.stringify({
      bug_id: bug.remoteId,
      ...(bug.connectionId ? { connection_id: bug.connectionId } : {}),
      resolution: "fixed",
      resolved_build: "trunk",
      comment: "简述修复内容",
    });
    lines.push(
      `- 修复并验证完成后，请调用栖点 MCP（\`perch\`）的 \`zentao_resolve_bug\` 标记解决：\`${resolveArgs}\``,
    );
    lines.push(
      "- 未传 `assigned_to` 时默认指派给创建人；如需转交他人，请调用 `zentao_assign_bug`（未传 `assigned_to` 时默认指派给将此 BUG 指派给我的人）。",
    );
  } else if (bug.status === "resolved") {
    lines.push(
      `- 当前 BUG 状态为已解决；如需转派，请调用栖点 MCP（\`perch\`）的 \`zentao_assign_bug\`（\`"bug_id": ${JSON.stringify(bug.remoteId)}${connPart}\`，未传 \`assigned_to\` 时默认指派给将此 BUG 指派给我的人）。`,
    );
  } else {
    lines.push("- 当前 BUG 状态为已关闭，仅作上下文参考。");
  }

  return lines.join("\n");
}

export function formatBugCopyForAgent(
  bug: ZentaoBug,
  baseUrl?: string,
  historyEntries?: ZentaoBugHistoryEntry[],
) {
  return `${formatBugCopy(bug, baseUrl, historyEntries)}\n\n${formatBugAgentFooter(bug)}`;
}
