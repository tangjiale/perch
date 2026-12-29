import { useEffect, useMemo, useRef, useState } from "react";
import {
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  ChevronUp,
  ChevronsUpDown,
  Copy,
  FileCode2,
  Folder,
  FolderOpen,
  GitBranch,
  Loader2,
  RefreshCw,
} from "lucide-react";
import Modal from "../../components/Modal";
import { api, native } from "../../lib/api";
import type {
  AgentHubGitFileChange,
  AgentHubGitFileDiff,
  AgentHubGitSnapshot,
} from "../../lib/agent-hub";

export interface GitFileTreeNode {
  kind: "dir" | "file";
  name: string;
  path: string;
  file?: AgentHubGitFileChange;
  children: GitFileTreeNode[];
  fileCount: number;
  additions: number;
  deletions: number;
}

export interface ParsedDiffLine {
  kind: "meta" | "hunk" | "add" | "del" | "context" | "note";
  oldLine?: number;
  newLine?: number;
  content: string;
}

export type CodexDiffRow =
  | {
      kind: "sep";
      hiddenCount: number;
      position: "top" | "between";
    }
  | {
      kind: "add" | "del" | "context" | "note";
      lineNo?: number;
      content: string;
    };

export function buildCodexDiffRows(parsed: ParsedDiffLine[]): CodexDiffRow[] {
  const rows: CodexDiffRow[] = [];
  let prevNewEnd: number | null = null;
  let seenHunk = false;

  for (const line of parsed) {
    if (line.kind === "meta") {
      continue;
    }
    if (line.kind === "hunk") {
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line.content);
      const nextNewStart = m ? Number(m[2]) : null;
      if (!seenHunk) {
        seenHunk = true;
        if (nextNewStart !== null && nextNewStart > 1) {
          rows.push({
            kind: "sep",
            hiddenCount: nextNewStart - 1,
            position: "top",
          });
        }
      } else if (nextNewStart !== null && prevNewEnd !== null) {
        const gap = nextNewStart - prevNewEnd - 1;
        if (gap > 0) {
          rows.push({
            kind: "sep",
            hiddenCount: gap,
            position: "between",
          });
        }
      }
      if (nextNewStart !== null) {
        prevNewEnd = nextNewStart - 1;
      }
      continue;
    }
    if (line.kind === "note") {
      rows.push({ kind: "note", content: line.content });
      continue;
    }
    if (line.kind === "del") {
      rows.push({ kind: "del", lineNo: line.oldLine, content: line.content });
      continue;
    }
    if (line.kind === "add") {
      if (line.newLine !== undefined) prevNewEnd = line.newLine;
      rows.push({ kind: "add", lineNo: line.newLine, content: line.content });
      continue;
    }
    if (line.newLine !== undefined) prevNewEnd = line.newLine;
    rows.push({ kind: "context", lineNo: line.newLine ?? line.oldLine, content: line.content });
  }

  return rows;
}

export function gitStatusMeta(status: string): { badge: string; label: string; tone: string } {
  switch (status) {
    case "added":
      return { badge: "A", label: "新增", tone: "added" };
    case "untracked":
      return { badge: "U", label: "未跟踪", tone: "untracked" };
    case "deleted":
      return { badge: "D", label: "删除", tone: "deleted" };
    case "renamed":
      return { badge: "R", label: "重命名", tone: "renamed" };
    case "copied":
      return { badge: "C", label: "复制", tone: "renamed" };
    case "unmerged":
      return { badge: "!", label: "冲突", tone: "deleted" };
    default:
      return { badge: "M", label: "修改", tone: "modified" };
  }
}

export function buildGitFileTree(files: AgentHubGitFileChange[]): GitFileTreeNode[] {
  interface MutableDir {
    name: string;
    path: string;
    dirs: Map<string, MutableDir>;
    files: GitFileTreeNode[];
  }

  const root: MutableDir = { name: "", path: "", dirs: new Map(), files: [] };

  for (const file of files) {
    const normalized = file.path.replace(/\\/g, "/").replace(/^\/+/, "");
    const parts = normalized.split("/").filter(Boolean);
    if (parts.length === 0) continue;
    let cursor = root;
    for (let i = 0; i < parts.length - 1; i++) {
      const seg = parts[i];
      const nextPath = cursor.path ? `${cursor.path}/${seg}` : seg;
      let child = cursor.dirs.get(seg);
      if (!child) {
        child = { name: seg, path: nextPath, dirs: new Map(), files: [] };
        cursor.dirs.set(seg, child);
      }
      cursor = child;
    }
    const fileName = parts[parts.length - 1];
    cursor.files.push({
      kind: "file",
      name: fileName,
      path: file.path,
      file,
      children: [],
      fileCount: 1,
      additions: file.additions,
      deletions: file.deletions,
    });
  }

  const finalize = (dir: MutableDir): GitFileTreeNode[] => {
    const dirNodes: GitFileTreeNode[] = [];
    for (const sub of dir.dirs.values()) {
      let cur = sub;
      let label = sub.name;
      while (cur.dirs.size === 1 && cur.files.length === 0) {
        const only = cur.dirs.values().next().value!;
        label = `${label}/${only.name}`;
        cur = only;
      }
      const children = finalize(cur);
      let fileCount = 0;
      let additions = 0;
      let deletions = 0;
      for (const c of children) {
        fileCount += c.fileCount;
        additions += c.additions;
        deletions += c.deletions;
      }
      dirNodes.push({
        kind: "dir",
        name: label,
        path: cur.path,
        children,
        fileCount,
        additions,
        deletions,
      });
    }
    dirNodes.sort((a, b) => a.name.localeCompare(b.name));
    const fileNodes = [...dir.files].sort((a, b) => a.name.localeCompare(b.name));
    return [...dirNodes, ...fileNodes];
  };

  return finalize(root);
}

export function collectGitDirPaths(nodes: GitFileTreeNode[]): string[] {
  const out: string[] = [];
  const walk = (list: GitFileTreeNode[]) => {
    for (const node of list) {
      if (node.kind === "dir") {
        out.push(node.path);
        walk(node.children);
      }
    }
  };
  walk(nodes);
  return out;
}

export function parseUnifiedDiff(raw: string): ParsedDiffLine[] {
  if (!raw) return [];
  const lines = raw.split(/\r?\n/);
  if (lines.length > 0 && lines[lines.length - 1] === "") {
    lines.pop();
  }
  const result: ParsedDiffLine[] = [];
  let oldLine = 0;
  let newLine = 0;
  let inHunk = false;

  for (const line of lines) {
    if (line.startsWith("@@ ")) {
      const m = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(line);
      if (m) {
        oldLine = Number(m[1]);
        newLine = Number(m[2]);
        inHunk = true;
      }
      result.push({ kind: "hunk", content: line });
      continue;
    }
    if (!inHunk) {
      result.push({ kind: "meta", content: line });
      continue;
    }
    if (line.startsWith("diff --git ")) {
      inHunk = false;
      result.push({ kind: "meta", content: line });
      continue;
    }
    if (line.startsWith("\\ ")) {
      result.push({ kind: "note", content: line });
      continue;
    }
    if (line.startsWith("+")) {
      result.push({ kind: "add", newLine, content: line.slice(1) });
      newLine += 1;
      continue;
    }
    if (line.startsWith("-")) {
      result.push({ kind: "del", oldLine, content: line.slice(1) });
      oldLine += 1;
      continue;
    }
    result.push({
      kind: "context",
      oldLine,
      newLine,
      content: line.startsWith(" ") ? line.slice(1) : line,
    });
    oldLine += 1;
    newLine += 1;
  }
  return result;
}

export function GitFileTree({
  nodes,
  collapsedDirs,
  onToggleDir,
  selectedPath,
  onSelectFile,
}: {
  nodes: GitFileTreeNode[];
  collapsedDirs: Set<string>;
  onToggleDir: (dirPath: string) => void;
  selectedPath?: string | null;
  onSelectFile: (path: string) => void;
}) {
  const renderNodes = (list: GitFileTreeNode[], depth: number) =>
    list.map((node) => {
      if (node.kind === "dir") {
        const collapsed = collapsedDirs.has(node.path);
        return (
          <div key={`d:${node.path}`} className="ah-git-tree-group">
            <button
              type="button"
              className="ah-git-tree-dir"
              style={{ paddingLeft: 6 + depth * 12 }}
              title={node.path}
              onClick={() => onToggleDir(node.path)}
            >
              {collapsed ? (
                <ChevronRight size={12} className="ah-git-tree-chev" />
              ) : (
                <ChevronDown size={12} className="ah-git-tree-chev" />
              )}
              {collapsed ? (
                <Folder size={13} className="ah-git-tree-folder" />
              ) : (
                <FolderOpen size={13} className="ah-git-tree-folder" />
              )}
              <span className="ah-git-tree-dir-name">{node.name}</span>
              <span className="ah-git-tree-dir-count">{node.fileCount}</span>
            </button>
            {!collapsed && renderNodes(node.children, depth + 1)}
          </div>
        );
      }

      const file = node.file!;
      const meta = gitStatusMeta(file.status);
      const isSelected = selectedPath === file.path;
      return (
        <button
          key={`f:${file.path}`}
          type="button"
          className={`ah-git-tree-file tone-${meta.tone}${isSelected ? " active" : ""}`}
          style={{ paddingLeft: 20 + depth * 12 }}
          title={`${file.oldPath ? `${file.oldPath} → ` : ""}${file.path}（${meta.label}${file.binary ? " · 二进制" : ` · +${file.additions} -${file.deletions}`}）— 点击查看代码变更`}
          onClick={() => onSelectFile(file.path)}
        >
          <span className={`ah-git-status-badge tone-${meta.tone}`} aria-label={meta.label}>
            {meta.badge}
          </span>
          <span className="ah-git-tree-file-name">{node.name}</span>
          <span className="ah-git-tree-stats">
            {file.binary ? (
              <span className="ah-git-stat-bin">二进制</span>
            ) : (
              <>
                {file.additions > 0 && (
                  <span className="ah-git-stat-add">+{file.additions}</span>
                )}
                {file.deletions > 0 && (
                  <span className="ah-git-stat-del">-{file.deletions}</span>
                )}
                {file.additions === 0 && file.deletions === 0 && (
                  <span className="ah-git-stat-zero">0</span>
                )}
              </>
            )}
          </span>
        </button>
      );
    });

  return <div className="ah-git-tree">{renderNodes(nodes, 0)}</div>;
}

export function GitDiffModal({
  conversationId,
  git,
  selectedPath,
  onSelectPath,
  onRefreshGit,
  onClose,
}: {
  conversationId: string;
  git: AgentHubGitSnapshot;
  selectedPath: string;
  onSelectPath: (path: string) => void;
  onRefreshGit: () => Promise<void>;
  onClose: () => void;
}) {
  const files = useMemo(() => git.files ?? [], [git.files]);
  const tree = useMemo(() => buildGitFileTree(files), [files]);
  const [collapsedDirs, setCollapsedDirs] = useState<Set<string>>(() => new Set());
  const [diffData, setDiffData] = useState<AgentHubGitFileDiff | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const [copied, setCopied] = useState(false);
  const [refreshing, setRefreshing] = useState(false);
  const reqSeqRef = useRef(0);

  const selectedFile = useMemo(
    () => files.find((f) => f.path === selectedPath) ?? null,
    [files, selectedPath],
  );
  const selectedIndex = useMemo(
    () => files.findIndex((f) => f.path === selectedPath),
    [files, selectedPath],
  );
  const codexRows = useMemo(
    () => buildCodexDiffRows(parseUnifiedDiff(diffData?.diff ?? "")),
    [diffData?.diff],
  );
  const { pathDir, pathBase } = useMemo(() => {
    const idx = selectedPath.lastIndexOf("/");
    if (idx < 0) return { pathDir: "", pathBase: selectedPath };
    return {
      pathDir: selectedPath.slice(0, idx + 1),
      pathBase: selectedPath.slice(idx + 1),
    };
  }, [selectedPath]);

  const loadDiff = async (path: string) => {
    const seq = ++reqSeqRef.current;
    if (!native) {
      setError("仅原生桌面端支持读取本地 Git 代码差异");
      setDiffData(null);
      return;
    }
    setLoading(true);
    setError("");
    try {
      const res = await api.agentHubGitFileDiff(conversationId, path);
      if (seq === reqSeqRef.current) {
        setDiffData(res);
      }
    } catch (e) {
      if (seq === reqSeqRef.current) {
        setError(String(e));
        setDiffData(null);
      }
    } finally {
      if (seq === reqSeqRef.current) {
        setLoading(false);
      }
    }
  };

  useEffect(() => {
    if (selectedPath) {
      void loadDiff(selectedPath);
    }
  }, [conversationId, selectedPath]);

  const handleToggleDir = (dirPath: string) => {
    setCollapsedDirs((prev) => {
      const next = new Set(prev);
      if (next.has(dirPath)) next.delete(dirPath);
      else next.add(dirPath);
      return next;
    });
  };

  const handleCopyPath = () => {
    void navigator.clipboard?.writeText(selectedPath).then(() => {
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1400);
    });
  };

  const handleRefresh = async () => {
    setRefreshing(true);
    try {
      await onRefreshGit();
      await loadDiff(selectedPath);
    } finally {
      setRefreshing(false);
    }
  };

  const statusMeta = gitStatusMeta(diffData?.status ?? selectedFile?.status ?? "modified");
  const totalAdd = git.totalAdditions ?? files.reduce((s, f) => s + f.additions, 0);
  const totalDel = git.totalDeletions ?? files.reduce((s, f) => s + f.deletions, 0);

  return (
    <Modal
      title="代码变更对比"
      wide
      className="ah-git-diff-modal"
      onClose={onClose}
    >
      <div className="ah-git-diff-toolbar">
        <div className="ah-git-diff-summary">
          {git.branch && (
            <span className="ah-tag">
              <GitBranch size={11} style={{ marginRight: 4 }} />
              {git.branch}
            </span>
          )}
          <span className="ah-git-diff-total">
            共 {files.length} 个文件
            <strong className="ah-git-stat-add">+{totalAdd}</strong>
            <strong className="ah-git-stat-del">-{totalDel}</strong>
          </span>
        </div>

        <div className="ah-git-diff-toolbar-actions">
          <button
            type="button"
            className="ah-icon-btn"
            title="上一个文件"
            disabled={selectedIndex <= 0}
            onClick={() => {
              if (selectedIndex > 0) onSelectPath(files[selectedIndex - 1].path);
            }}
          >
            <ChevronLeft size={15} />
          </button>
          <span className="ah-git-diff-index">
            {selectedIndex >= 0 ? `${selectedIndex + 1} / ${files.length}` : "-"}
          </span>
          <button
            type="button"
            className="ah-icon-btn"
            title="下一个文件"
            disabled={selectedIndex < 0 || selectedIndex >= files.length - 1}
            onClick={() => {
              if (selectedIndex >= 0 && selectedIndex < files.length - 1) {
                onSelectPath(files[selectedIndex + 1].path);
              }
            }}
          >
            <ChevronRight size={15} />
          </button>
          <button
            type="button"
            className="ah-icon-btn"
            title="刷新变更"
            disabled={refreshing}
            onClick={() => void handleRefresh()}
          >
            <RefreshCw size={13} className={refreshing ? "ah-spin" : undefined} />
          </button>
        </div>
      </div>

      <div className="ah-git-diff-layout">
        <div className="ah-git-diff-viewer">
          <div className="ah-git-diff-filehead">
            <span className={`ah-git-status-badge tone-${statusMeta.tone}`}>
              {statusMeta.badge}
            </span>
            <FileCode2 size={14} className="ah-git-diff-fileicon" />
            <span className="ah-git-diff-filepath" title={selectedPath}>
              {pathDir && <span className="ah-git-diff-dir">{pathDir}</span>}
              <span className="ah-git-diff-base">{pathBase}</span>
            </span>
            <button
              type="button"
              className="ah-icon-btn"
              title="复制文件路径"
              onClick={handleCopyPath}
            >
              {copied ? <Check size={13} /> : <Copy size={13} />}
            </button>
            <span className="ah-git-diff-filestats">
              {(diffData?.binary ?? selectedFile?.binary) ? (
                <span className="ah-git-stat-bin">二进制文件</span>
              ) : (
                <>
                  <span className="ah-git-stat-add">
                    +{diffData?.additions ?? selectedFile?.additions ?? 0}
                  </span>
                  <span className="ah-git-stat-del">
                    -{diffData?.deletions ?? selectedFile?.deletions ?? 0}
                  </span>
                </>
              )}
            </span>
          </div>

          <div className="ah-git-diff-code-wrap">
            {loading ? (
              <div className="ah-git-diff-empty">
                <Loader2 size={16} className="ah-spin" />
                <span>正在读取代码差异…</span>
              </div>
            ) : error ? (
              <div className="ah-git-diff-empty is-error">
                <span>{error}</span>
                <button type="button" onClick={() => void loadDiff(selectedPath)}>
                  重试
                </button>
              </div>
            ) : diffData?.binary ? (
              <div className="ah-git-diff-empty">
                <span>二进制文件，暂不支持文本逐行对比</span>
              </div>
            ) : codexRows.length === 0 ? (
              <div className="ah-git-diff-empty">
                <span>当前文件无文本内容差异</span>
              </div>
            ) : (
              <>
                {diffData?.truncated && (
                  <div className="ah-git-diff-notice">
                    差异内容较大，已截断显示前 160 KB。
                  </div>
                )}
                <div className="ah-diff-canvas" role="region" aria-label="代码差异内容">
                  {codexRows.map((row, idx) => {
                    if (row.kind === "sep") {
                      return (
                        <div key={idx} className="ah-diff-sep">
                          <span className="ah-diff-sep-icon" aria-hidden="true">
                            {row.position === "top" ? (
                              <ChevronUp size={13} />
                            ) : (
                              <ChevronsUpDown size={13} />
                            )}
                          </span>
                          <span>{row.hiddenCount} 行未修改</span>
                        </div>
                      );
                    }
                    if (row.kind === "note") {
                      return (
                        <div key={idx} className="ah-diff-line is-note">
                          <span className="ah-diff-gutter" aria-hidden="true" />
                          <span className="ah-diff-code">{row.content}</span>
                        </div>
                      );
                    }
                    return (
                      <div key={idx} className={`ah-diff-line is-${row.kind}`}>
                        <span className="ah-diff-gutter" aria-hidden="true">
                          {row.lineNo ?? ""}
                        </span>
                        <span className="ah-diff-code">{row.content || " "}</span>
                      </div>
                    );
                  })}
                </div>
              </>
            )}
          </div>
        </div>

        <aside className="ah-git-diff-sidebar" aria-label="变更文件树">
          <div className="ah-git-diff-sidebar-head">已更改的文件</div>
          <div className="ah-git-diff-sidebar-scroll">
            <GitFileTree
              nodes={tree}
              collapsedDirs={collapsedDirs}
              onToggleDir={handleToggleDir}
              selectedPath={selectedPath}
              onSelectFile={onSelectPath}
            />
          </div>
        </aside>
      </div>
    </Modal>
  );
}
