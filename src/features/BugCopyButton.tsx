import { useEffect, useState } from "react";
import { CheckCircle2, Copy, Sparkles, XCircle } from "lucide-react";
import { formatBugCopy, formatBugCopyForAgent } from "../lib/bug-copy";
import type { ZentaoBug, ZentaoBugHistoryEntry } from "../lib/types";

export default function BugCopyButton({
  bug,
  baseUrl,
  variant = "default",
  historyEntries,
  fetchHistory,
}: {
  bug: ZentaoBug;
  baseUrl?: string;
  variant?: "default" | "agent";
  historyEntries?: ZentaoBugHistoryEntry[];
  fetchHistory?: () => Promise<ZentaoBugHistoryEntry[]>;
}) {
  const isAgent = variant === "agent";
  const [state, setState] = useState<"idle" | "pending" | "success" | "error">("idle");

  useEffect(() => {
    if (state !== "success" && state !== "error") return;
    const timer = window.setTimeout(() => setState("idle"), state === "success" ? 2000 : 4000);
    return () => window.clearTimeout(timer);
  }, [state]);

  async function copy() {
    setState("pending");
    try {
      let entries = historyEntries;
      if (entries === undefined && fetchHistory) {
        try {
          entries = await fetchHistory();
        } catch {
          entries = [];
        }
      }
      const text = isAgent
        ? formatBugCopyForAgent(bug, baseUrl, entries)
        : formatBugCopy(bug, baseUrl, entries);
      await navigator.clipboard.writeText(text);
      setState("success");
    } catch {
      setState("error");
    }
  }

  return (
    <span className={isAgent ? "bugs-copy-agent" : "bugs-copy"}>
      <button type="button" disabled={state === "pending"} onClick={copy}>
        {isAgent ? <Sparkles size={15} /> : <Copy size={15} />}
        {isAgent ? "复制给 Agent" : "复制BUG"}
      </button>
      <span role="status" aria-atomic="true">
        {state === "success" && (
          <span className="bugs-copy-tip"><CheckCircle2 size={15} />复制成功</span>
        )}
        {state === "error" && (
          <span className="bugs-copy-tip"><XCircle size={15} />复制失败，请检查禅道地址和剪贴板权限</span>
        )}
      </span>
    </span>
  );
}
