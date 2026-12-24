import { useMemo, useState, type FormEvent } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { openUrl } from "@tauri-apps/plugin-opener";
import { save as saveFileDialog } from "@tauri-apps/plugin-dialog";
import {
  Plus,
  Search,
  Star,
  ExternalLink,
  Copy,
  Check,
  Pencil,
  Trash2,
  FolderCog,
  FileDown,
  GitBranch,
  Puzzle,
  AppWindow,
  Wrench,
  Package,
  X,
} from "lucide-react";
import AppLogoPicker from "../components/AppLogoPicker";
import GlassSelect from "../components/GlassSelect";
import Modal from "../components/Modal";
import { api, native } from "../lib/api";
import type {
  OpenSourceTool,
  OpenSourceToolCategory,
  OpenSourceToolInput,
  OpenSourceToolKind,
} from "../lib/types";
import {
  collectAllTags,
  compactDisplayUrl,
  filterOpenSourceTools,
  formatOpenSourceToolsHtml,
  formatOpenSourceToolsMarkdown,
  normalizeTags,
  reservedCategoryName,
  toolCategoryFields,
  toolCategoryNames,
  parseTagInput,
  safeWebUrl,
} from "../lib/open-source-tools";
import "./open-source-tools.css";

interface OpenSourceToolsProps {
  workspaceId: string;
  dataRoot: string;
  search?: string;
  notify: (message: string) => void;
}

const KIND_ICON: Record<OpenSourceToolKind, typeof GitBranch> = {
  opensource: GitBranch,
  plugin: Puzzle,
  software: AppWindow,
  tool: Wrench,
  mcp: Package,
  skill: Puzzle,
};

function emptyDraft(): OpenSourceToolInput {
  return {
    name: "",
    kind: "opensource",
    categoryId: null,
    url: "",
    description: "",
    tags: [],
    logo: "",
    favorite: false,
  };
}

export default function OpenSourceTools({
  workspaceId,
  dataRoot,
  search = "",
  notify,
}: OpenSourceToolsProps) {
  const client = useQueryClient();
  const toolsKey = ["open-source-tools", workspaceId, dataRoot] as const;
  const categoriesKey = ["open-source-tool-categories", workspaceId, dataRoot] as const;

  const {
    data: tools = [],
    isPending,
    error: loadError,
    refetch: refetchTools,
  } = useQuery({
    queryKey: toolsKey,
    queryFn: () => api.listOpenSourceTools(workspaceId),
    enabled: Boolean(workspaceId),
  });

  const {
    data: categories = [],
    error: categoryError,
    refetch: refetchCategories,
  } = useQuery({
    queryKey: categoriesKey,
    queryFn: () => api.listOpenSourceToolCategories(workspaceId),
    enabled: Boolean(workspaceId),
  });

  const [categoryFilter, setCategoryFilter] = useState("");
  const [tagFilter, setTagFilter] = useState("");
  const [favoriteOnly, setFavoriteOnly] = useState(false);
  const [localQuery, setLocalQuery] = useState("");
  const [copiedId, setCopiedId] = useState<string | null>(null);

  // 编辑器状态
  const [draft, setDraft] = useState<OpenSourceToolInput | null>(null);
  const [draftSession, setDraftSession] = useState(0);
  const [tagText, setTagText] = useState("");
  const [formError, setFormError] = useState("");

  // 删除、分类管理、导出状态
  const [removeTarget, setRemoveTarget] = useState<OpenSourceTool | null>(null);
  const [removeError, setRemoveError] = useState("");
  const [categoryModalOpen, setCategoryModalOpen] = useState(false);
  const [newCategoryName, setNewCategoryName] = useState("");
  const [editingCategoryId, setEditingCategoryId] = useState<string | null>(null);
  const [editingCategoryName, setEditingCategoryName] = useState("");
  const [categoryModalError, setCategoryModalError] = useState("");
  const [exportOpen, setExportOpen] = useState(false);
  const [exportScope, setExportScope] = useState<"filtered" | "all">("filtered");
  const [exportFormat, setExportFormat] = useState<"Markdown" | "HTML">("Markdown");
  const [exportBusy, setExportBusy] = useState(false);

  const categoryNames = useMemo(
    () => toolCategoryNames(categories),
    [categories],
  );

  const categoryCounts = useMemo(() => {
    const counts = new Map<string, number>();
    for (const tool of tools) {
      const id = tool.categoryId ?? tool.kind;
      counts.set(id, (counts.get(id) ?? 0) + 1);
    }
    return counts;
  }, [tools]);

  const allTags = useMemo(() => collectAllTags(tools), [tools]);

  const effectiveQuery = localQuery.trim() || search.trim();

  const filteredTools = useMemo(
    () =>
      filterOpenSourceTools(
        tools,
        {
          categoryId: categoryFilter,
          tag: tagFilter,
          favoriteOnly,
          query: effectiveQuery,
        },
        categoryNames,
      ),
    [tools, categoryFilter, tagFilter, favoriteOnly, effectiveQuery, categoryNames],
  );

  const saveToolMutation = useMutation({
    mutationFn: (value: OpenSourceToolInput) => api.saveOpenSourceTool(workspaceId, value),
    onSuccess: async (_saved, variables) => {
      await client.invalidateQueries({ queryKey: toolsKey });
      setDraft(null);
      setTagText("");
      setFormError("");
      notify(variables.id ? "开源工具已更新" : "开源工具已添加");
    },
    onError: (err) => setFormError((err as Error).message),
  });

  const toggleFavoriteMutation = useMutation({
    mutationFn: (item: OpenSourceTool) =>
      api.saveOpenSourceTool(workspaceId, {
        id: item.id,
        revision: item.revision,
        name: item.name,
        kind: item.kind,
        categoryId: item.categoryId,
        url: item.url,
        description: item.description,
        tags: item.tags,
        logo: item.logo,
        favorite: !item.favorite,
      }),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: toolsKey });
    },
    onError: (err) => notify((err as Error).message),
  });

  const deleteToolMutation = useMutation({
    mutationFn: (item: OpenSourceTool) =>
      api.deleteOpenSourceTool(workspaceId, item.id, item.revision),
    onSuccess: async () => {
      await client.invalidateQueries({ queryKey: toolsKey });
      setRemoveTarget(null);
      setRemoveError("");
      notify("已删除");
    },
    onError: (err) => setRemoveError((err as Error).message),
  });

  const saveCategoryMutation = useMutation({
    mutationFn: (input: { name: string; id?: string; revision?: number }) => {
      if (reservedCategoryName(input.name)) throw new Error("该名称已用于默认分类，请换一个名称");
      return api.saveOpenSourceToolCategory(
        workspaceId,
        input.id && input.revision
          ? { id: input.id, revision: input.revision, name: input.name }
          : { name: input.name },
      );
    },
    onSuccess: async (_saved, variables) => {
      await client.invalidateQueries({ queryKey: categoriesKey });
      setNewCategoryName("");
      setEditingCategoryId(null);
      setEditingCategoryName("");
      setCategoryModalError("");
      notify(variables.id ? "分类已重命名" : "分类已创建");
    },
    onError: (err) => setCategoryModalError((err as Error).message),
  });

  const deleteCategoryMutation = useMutation({
    mutationFn: (cat: OpenSourceToolCategory) =>
      api.deleteOpenSourceToolCategory(workspaceId, cat.id, cat.revision),
    onSuccess: async (_res, cat) => {
      await Promise.all([
        client.invalidateQueries({ queryKey: categoriesKey }),
        client.invalidateQueries({ queryKey: toolsKey }),
      ]);
      if (categoryFilter === cat.id) setCategoryFilter("");
      setDraft((current) =>
        current && current.categoryId === cat.id ? { ...current, categoryId: null } : current,
      );
      setCategoryModalError("");
      notify("分类已删除，原有条目已回到默认分类");
    },
    onError: (err) => setCategoryModalError((err as Error).message),
  });

  function openCreate() {
    setDraftSession((n) => n + 1);
    const initial = emptyDraft();
    setDraft(categoryFilter ? { ...initial, ...toolCategoryFields(categoryFilter, "tool") } : initial);
    setTagText("");
    setFormError("");
  }

  function openEdit(item: OpenSourceTool) {
    setDraftSession((n) => n + 1);
    setDraft({
      id: item.id,
      revision: item.revision,
      name: item.name,
      kind: item.kind,
      categoryId: item.categoryId,
      url: item.url,
      description: item.description,
      tags: [...item.tags],
      logo: item.logo,
      favorite: item.favorite,
    });
    setTagText("");
    setFormError("");
  }

  function addDraftTags(raw: string) {
    if (!draft) return;
    const incoming = parseTagInput(raw);
    if (incoming.length === 0) return;
    setDraft({ ...draft, tags: normalizeTags([...draft.tags, ...incoming]) });
    setTagText("");
  }

  function handleSave(event: FormEvent) {
    event.preventDefault();
    if (!draft || saveToolMutation.isPending) return;
    if (!native) {
      notify("浏览器预览不保存数据，请在栖点桌面端中操作");
      return;
    }
    const pendingTags = tagText.trim() ? parseTagInput(tagText) : [];
    const mergedTags = normalizeTags([...draft.tags, ...pendingTags]);
    const validUrl = safeWebUrl(draft.url);
    if (!draft.name.trim()) {
      setFormError("请输入名称");
      return;
    }
    if (!validUrl) {
      setFormError("请输入完整的 HTTP(S) 链接地址");
      return;
    }
    setFormError("");
    saveToolMutation.mutate({
      ...draft,
      name: draft.name.trim(),
      url: validUrl,
      description: draft.description.trim(),
      tags: mergedTags,
    });
  }

  async function openExternal(url: string) {
    const valid = safeWebUrl(url);
    if (!valid) {
      notify("链接地址无效，无法打开");
      return;
    }
    try {
      await openUrl(valid);
    } catch {
      notify("无法在外部浏览器中打开链接");
    }
  }

  async function copyText(text: string, key: string, message: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedId(key);
      notify(message);
      window.setTimeout(() => {
        setCopiedId((current) => (current === key ? null : current));
      }, 1800);
    } catch {
      notify("复制失败，请检查剪贴板权限");
    }
  }

  const isHtml = exportFormat === "HTML";
  const extension = isHtml ? "html" : "md";
  const exportCopyKey = `export-${extension}-${exportScope}`;
  const exportContent = useMemo(() => {
    if (!exportOpen) return "";
    const source = exportScope === "filtered" ? filteredTools : tools;
    const title = exportScope === "filtered" && source.length !== tools.length
      ? "开源工具清单（筛选结果）"
      : "开源工具清单";
    const format = isHtml ? formatOpenSourceToolsHtml : formatOpenSourceToolsMarkdown;
    return format(source, categories, title);
  }, [exportOpen, isHtml, exportScope, filteredTools, tools, categories]);

  async function handleSaveExport() {
    const filename = `open-source-tools.${extension}`;
    setExportBusy(true);
    try {
      if (native) {
        const destination = await saveFileDialog({
          title: `导出开源工具 ${exportFormat} 清单`,
          defaultPath: filename,
          filters: [{ name: `${exportFormat} 文件`, extensions: [extension] }],
        });
        if (!destination) return;
        if (!destination.toLowerCase().endsWith(`.${extension}`)) {
          notify(`请将文件保存为 .${extension} 格式`);
          return;
        }
        await api.exportOpenSourceTools(destination, exportContent);
        notify(`${exportFormat} 清单已导出`);
      } else {
        const blob = new Blob([exportContent], { type: isHtml ? "text/html;charset=utf-8" : "text/markdown;charset=utf-8" });
        const href = URL.createObjectURL(blob);
        const anchor = document.createElement("a");
        anchor.href = href;
        anchor.download = filename;
        anchor.click();
        URL.revokeObjectURL(href);
        notify(`已触发 ${exportFormat} 文件下载`);
      }
    } catch (err) {
      notify((err as Error).message || "导出失败");
    } finally {
      setExportBusy(false);
    }
  }

  const customCategories = new Map(categories.map((cat) => [cat.id, cat]));
  const categorySelectOptions = Array.from(categoryNames, ([value, label]) => ({ value, label }));

  const hasFilters =
    Boolean(categoryFilter) || Boolean(tagFilter) || favoriteOnly || Boolean(effectiveQuery);

  return (
    <div className="ost-page">
      {!native && (
        <div className="ost-preview-notice">
          浏览器预览不保存数据，请在栖点桌面端中新增、编辑或管理开源工具。
        </div>
      )}

      <div className="ost-toolbar ost-main-toolbar">
        <div className="ost-toolbar-left">
          <div className="segmented" role="tablist" aria-label="分类筛选">
            <button
              type="button"
              role="tab"
              aria-selected={!categoryFilter}
              className={!categoryFilter ? "active" : ""}
              onClick={() => setCategoryFilter("")}
            >
              全部
            </button>
            {categorySelectOptions.map((item) => (
              <button
                key={item.value}
                type="button"
                role="tab"
                aria-selected={categoryFilter === item.value}
                className={categoryFilter === item.value ? "active" : ""}
                onClick={() => setCategoryFilter(item.value)}
              >
                {item.label}
              </button>
            ))}
          </div>

          <button
            type="button"
            className={`ost-fav-toggle ${favoriteOnly ? "active" : ""}`}
            aria-pressed={favoriteOnly}
            onClick={() => setFavoriteOnly((v) => !v)}
          >
            <Star size={14} fill={favoriteOnly ? "currentColor" : "none"} />
            收藏
          </button>

          <label className="ost-search-box" aria-label="搜索开源工具">
            <Search size={14} aria-hidden="true" />
            <input
              placeholder="搜索名称、简介或标签"
              value={localQuery}
              onChange={(e) => setLocalQuery(e.target.value)}
            />
          </label>
        </div>

        <div className="ost-toolbar-right">
          <button
            type="button"
            onClick={() => {
              setCategoryModalError("");
              setCategoryModalOpen(true);
            }}
          >
            <FolderCog size={15} />
            分类
          </button>
          <button
            type="button"
            disabled={tools.length === 0}
            onClick={() => {
              setExportScope(hasFilters ? "filtered" : "all");
              setExportOpen(true);
            }}
          >
            <FileDown size={15} />
            导出
          </button>
          <button type="button" className="primary" onClick={openCreate}>
            <Plus size={15} />
            新增
          </button>
        </div>
      </div>

      {allTags.length > 0 && (
        <div className="ost-tag-bar" role="group" aria-label="按标签筛选">
          <span className="ost-tag-bar-label">标签：</span>
          {tagFilter && (
            <button
              type="button"
              className="ost-tag-chip"
              onClick={() => setTagFilter("")}
            >
              全部标签
            </button>
          )}
          {allTags.map((tag) => {
            const active = tagFilter.toLowerCase() === tag.toLowerCase();
            return (
              <button
                key={tag}
                type="button"
                className={`ost-tag-chip ${active ? "active" : ""}`}
                aria-pressed={active}
                onClick={() => setTagFilter(active ? "" : tag)}
              >
                #{tag}
              </button>
            );
          })}
        </div>
      )}

      {(loadError || categoryError) && (
        <div className="error-panel" role="alert">
          <p>{(loadError || categoryError)?.message}</p>
          <button
            type="button"
            onClick={() => {
              void refetchTools();
              void refetchCategories();
            }}
          >
            重试
          </button>
        </div>
      )}

      {isPending && (
        <p className="muted" role="status">
          正在加载开源工具…
        </p>
      )}

      {!isPending && !loadError && filteredTools.length === 0 && (
        <div className="empty">
          <Package size={32} />
          <p>{hasFilters ? "未找到匹配的开源工具" : "还没有收藏任何开源项目、插件或软件"}</p>
          {!hasFilters && (
            <button type="button" className="primary" onClick={openCreate}>
              <Plus size={15} />
              添加第一条
            </button>
          )}
        </div>
      )}

      {!isPending && filteredTools.length > 0 && (
        <div className="ost-grid">
          {filteredTools.map((item) => {
            const Icon = KIND_ICON[item.kind];
            const catName = categoryNames.get(item.categoryId ?? item.kind);
            const validUrl = safeWebUrl(item.url);
            return (
              <article className="ost-card" key={item.id}>
                <div className="ost-card-head">
                  <div className={`ost-logo kind-${item.kind}`} aria-hidden="true">
                    {item.logo ? <img src={item.logo} alt="" /> : <Icon size={20} />}
                  </div>
                  <div className="ost-card-title-wrap">
                    <button
                      type="button"
                      className="ost-card-title-btn"
                      title={`在外部浏览器打开：${item.url}`}
                      disabled={!validUrl}
                      onClick={() => void openExternal(item.url)}
                    >
                      <span>{item.name}</span>
                      <ExternalLink size={13} aria-hidden="true" />
                    </button>
                    <div className="ost-badges">
                      <span className={item.categoryId ? "ost-badge" : `ost-badge kind-${item.kind}`}>
                        {catName}
                      </span>
                    </div>
                  </div>
                  <button
                    type="button"
                    className={`icon-button ost-star-btn ${item.favorite ? "active" : ""}`}
                    title={item.favorite ? "取消收藏" : "收藏置顶"}
                    aria-label={item.favorite ? `取消收藏 ${item.name}` : `收藏 ${item.name}`}
                    disabled={!native || toggleFavoriteMutation.isPending}
                    onClick={() => toggleFavoriteMutation.mutate(item)}
                  >
                    <Star size={16} fill={item.favorite ? "currentColor" : "none"} />
                  </button>
                </div>

                <p className="ost-desc" title={item.description || undefined}>
                  {item.description || "暂无功能简介"}
                </p>

                {item.tags.length > 0 && (
                  <div className="ost-card-tags">
                    {item.tags.map((tag) => (
                      <button
                        key={tag}
                        type="button"
                        className="ost-mini-tag"
                        title={`按标签「${tag}」筛选`}
                        onClick={() => setTagFilter(tag)}
                      >
                        #{tag}
                      </button>
                    ))}
                  </div>
                )}

                <span className="ost-url-line" title={item.url}>
                  {compactDisplayUrl(item.url)}
                </span>

                <div className="ost-card-footer">
                  <button
                    type="button"
                    className="ost-open-btn"
                    disabled={!validUrl}
                    onClick={() => void openExternal(item.url)}
                  >
                    <ExternalLink size={13} />
                    打开链接
                  </button>
                  <div className="ost-icon-actions">
                    <button
                      type="button"
                      className="icon-button"
                      title={copiedId === item.id ? "已复制" : "复制链接"}
                      aria-label={`复制 ${item.name} 链接`}
                      onClick={() => void copyText(item.url, item.id, "已复制链接")}
                    >
                      {copiedId === item.id ? <Check size={15} /> : <Copy size={15} />}
                    </button>
                    <button
                      type="button"
                      className="icon-button"
                      title={`编辑 ${item.name}`}
                      onClick={() => openEdit(item)}
                    >
                      <Pencil size={15} />
                    </button>
                    <button
                      type="button"
                      className="icon-button"
                      title={`删除 ${item.name}`}
                      onClick={() => {
                        setRemoveError("");
                        setRemoveTarget(item);
                      }}
                    >
                      <Trash2 className="danger" size={15} />
                    </button>
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}

      {/* 新增 / 编辑弹窗 */}
      {draft && (
        <Modal
          title={draft.id ? "编辑开源工具" : "新增开源工具"}
          busy={saveToolMutation.isPending}
          onClose={() => {
            if (!saveToolMutation.isPending) {
              setDraft(null);
              setTagText("");
              setFormError("");
            }
          }}
        >
          <form className="form-grid" onSubmit={handleSave}>
            <label>
              名称
              <input
                required
                maxLength={128}
                placeholder="例如：Raycast、Obsidian、ripgrep"
                value={draft.name}
                onChange={(e) => setDraft({ ...draft, name: e.target.value })}
              />
            </label>

            <label>
              分类
              <div className="ost-category-field">
                <GlassSelect
                  aria-label="分类"
                  value={draft.categoryId ?? draft.kind}
                  options={categorySelectOptions}
                  onValueChange={(value) =>
                    setDraft({ ...draft, ...toolCategoryFields(value, draft.id ? draft.kind : "tool") })
                  }
                />
                <button
                  type="button"
                  className="icon-button"
                  title="管理分类"
                  onClick={() => {
                    setCategoryModalError("");
                    setCategoryModalOpen(true);
                  }}
                >
                  <FolderCog size={15} />
                </button>
              </div>
            </label>

            <label>
              链接（外部浏览器打开）
              <input
                type="url"
                required
                placeholder="https://github.com/..."
                value={draft.url}
                onChange={(e) => setDraft({ ...draft, url: e.target.value })}
              />
            </label>

            <label>
              功能简介
              <textarea
                rows={4}
                maxLength={2000}
                placeholder="简要记录核心功能、适用场景或推荐理由…"
                value={draft.description}
                onChange={(e) => setDraft({ ...draft, description: e.target.value })}
              />
            </label>

            <div className="ost-tag-editor">
              <label htmlFor="ost-tag-input">自定义标签（回车或逗号添加，最多 20 个）</label>
              <div className="ost-tag-input-row">
                <input
                  id="ost-tag-input"
                  placeholder="如：macOS, AI, 免费"
                  value={tagText}
                  onChange={(e) => setTagText(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === "," || e.key === "，") {
                      e.preventDefault();
                      addDraftTags(tagText);
                    }
                  }}
                />
                <button type="button" onClick={() => addDraftTags(tagText)}>
                  添加
                </button>
              </div>
              {draft.tags.length > 0 && (
                <div className="ost-selected-tags">
                  {draft.tags.map((tag) => (
                    <span className="ost-selected-tag" key={tag}>
                      #{tag}
                      <button
                        type="button"
                        aria-label={`移除标签 ${tag}`}
                        onClick={() =>
                          setDraft({
                            ...draft,
                            tags: draft.tags.filter((t) => t !== tag),
                          })
                        }
                      >
                        <X size={12} />
                      </button>
                    </span>
                  ))}
                </div>
              )}
              {allTags.some(
                (tag) => !draft.tags.some((t) => t.toLowerCase() === tag.toLowerCase()),
              ) && (
                <div className="ost-suggest-tags">
                  {allTags
                    .filter(
                      (tag) => !draft.tags.some((t) => t.toLowerCase() === tag.toLowerCase()),
                    )
                    .slice(0, 12)
                    .map((tag) => (
                      <button
                        key={tag}
                        type="button"
                        className="ost-tag-chip"
                        onClick={() => addDraftTags(tag)}
                      >
                        + {tag}
                      </button>
                    ))}
                </div>
              )}
            </div>

            <div className="ost-logo-row">
              <AppLogoPicker
                key={`ost-logo-${draftSession}`}
                url={draft.url}
                value={draft.logo || undefined}
                onChange={(logo) => setDraft((cur) => (cur ? { ...cur, logo } : cur))}
              />
              {draft.logo && (
                <button
                  type="button"
                  onClick={() => setDraft({ ...draft, logo: "" })}
                >
                  清除图标
                </button>
              )}
            </div>

            <label className="check-label">
              <input
                type="checkbox"
                checked={draft.favorite}
                onChange={(e) => setDraft({ ...draft, favorite: e.target.checked })}
              />
              收藏并置顶显示
            </label>

            {formError && (
              <p className="error" role="alert">
                {formError}
              </p>
            )}

            <footer>
              <button
                type="button"
                disabled={saveToolMutation.isPending}
                onClick={() => {
                  setDraft(null);
                  setTagText("");
                  setFormError("");
                }}
              >
                取消
              </button>
              <button type="submit" className="primary" disabled={saveToolMutation.isPending}>
                {saveToolMutation.isPending ? "正在保存…" : "保存"}
              </button>
            </footer>
          </form>
        </Modal>
      )}

      {/* 删除确认弹窗 */}
      {removeTarget && (
        <Modal
          title="删除开源工具"
          busy={deleteToolMutation.isPending}
          onClose={() => {
            if (!deleteToolMutation.isPending) setRemoveTarget(null);
          }}
        >
          <p>确定删除「{removeTarget.name}」吗？</p>
          {removeError && (
            <p className="error" role="alert">
              {removeError}
            </p>
          )}
          <div className="modal-actions">
            <button
              type="button"
              disabled={deleteToolMutation.isPending}
              onClick={() => setRemoveTarget(null)}
            >
              取消
            </button>
            <button
              type="button"
              className="danger"
              disabled={deleteToolMutation.isPending}
              onClick={() => deleteToolMutation.mutate(removeTarget)}
            >
              <Trash2 size={14} />
              {deleteToolMutation.isPending ? "正在删除…" : "删除"}
            </button>
          </div>
        </Modal>
      )}

      {/* 分类管理弹窗 */}
      {categoryModalOpen && (
        <Modal
          title="管理分类"
          onClose={() => {
            setCategoryModalOpen(false);
            setEditingCategoryId(null);
            setCategoryModalError("");
          }}
        >
          <div className="ost-category-manager">
            <form
              className="ost-category-add"
              onSubmit={(e) => {
                e.preventDefault();
                const name = newCategoryName.trim();
                if (!name) return;
                if (!native) {
                  notify("浏览器预览不保存数据，请在栖点桌面端中操作");
                  return;
                }
                saveCategoryMutation.mutate({ name });
              }}
            >
              <input
                maxLength={48}
                placeholder="输入新分类名称（如：AI 生态、命令行工具）"
                value={newCategoryName}
                onChange={(e) => setNewCategoryName(e.target.value)}
              />
              <button
                type="submit"
                className="primary"
                disabled={!newCategoryName.trim() || saveCategoryMutation.isPending}
              >
                <Plus size={14} />
                添加
              </button>
            </form>

            {categoryModalError && (
              <p className="error" role="alert">
                {categoryModalError}
              </p>
            )}

            <div className="ost-category-list">
              {categorySelectOptions.map(({ value: id, label }) => {
                const cat = customCategories.get(id);
                const count = categoryCounts.get(id) ?? 0;
                return (
                  <div className="ost-category-row" key={id}>
                    {cat && editingCategoryId === id ? (
                      <>
                        <input
                          autoFocus
                          maxLength={48}
                          value={editingCategoryName}
                          onChange={(e) => setEditingCategoryName(e.target.value)}
                        />
                        <button
                          type="button"
                          className="primary"
                          disabled={
                            !editingCategoryName.trim() || saveCategoryMutation.isPending
                          }
                          onClick={() =>
                            saveCategoryMutation.mutate({
                              id: cat.id,
                              revision: cat.revision,
                              name: editingCategoryName.trim(),
                            })
                          }
                        >
                          保存
                        </button>
                        <button
                          type="button"
                          onClick={() => {
                            setEditingCategoryId(null);
                            setEditingCategoryName("");
                          }}
                        >
                          取消
                        </button>
                      </>
                    ) : (
                      <>
                        <span className="ost-category-row-name" title={label}>{label}</span>
                        <span className="ost-category-row-count">{count} 项</span>
                        {cat ? (
                          <>
                            <button
                              type="button"
                              className="icon-button"
                              title={`重命名 ${cat.name}`}
                              onClick={() => {
                                setEditingCategoryId(cat.id);
                                setEditingCategoryName(cat.name);
                                setCategoryModalError("");
                              }}
                            >
                              <Pencil size={14} />
                            </button>
                            <button
                              type="button"
                              className="icon-button"
                              title={`删除 ${cat.name}（关联条目会回到默认分类）`}
                              disabled={deleteCategoryMutation.isPending}
                              onClick={() => deleteCategoryMutation.mutate(cat)}
                            >
                              <Trash2 className="danger" size={14} />
                            </button>
                          </>
                        ) : (
                          <span className="ost-category-preset">默认</span>
                        )}
                      </>
                    )}
                  </div>
                );
              })}
            </div>
            <p className="muted" style={{ fontSize: 12, margin: 0 }}>
              删除自定义分类后，工具会回到原来的默认分类。
            </p>
          </div>
        </Modal>
      )}

      {/* 导出弹窗 */}
      {exportOpen && (
        <Modal
          title="导出开源工具"
          busy={exportBusy}
          wide
          onClose={() => {
            if (!exportBusy) setExportOpen(false);
          }}
        >
          <div className="ost-toolbar">
            <div className="segmented" role="tablist" aria-label="导出范围">
              <button
                type="button"
                role="tab"
                aria-selected={exportScope === "filtered"}
                className={exportScope === "filtered" ? "active" : ""}
                onClick={() => setExportScope("filtered")}
              >
                当前筛选（{filteredTools.length}）
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={exportScope === "all"}
                className={exportScope === "all" ? "active" : ""}
                onClick={() => setExportScope("all")}
              >
                全部条目（{tools.length}）
              </button>
            </div>
            <div className="segmented" role="group" aria-label="导出格式">
              {(["Markdown", "HTML"] as const).map((format) => (
                <button
                  key={format}
                  type="button"
                  aria-pressed={exportFormat === format}
                  className={exportFormat === format ? "active" : ""}
                  disabled={exportBusy}
                  onClick={() => setExportFormat(format)}
                >
                  {format}
                </button>
              ))}
            </div>
          </div>
          {isHtml ? (
            <iframe className="ost-export-preview" title="HTML 清单预览" sandbox="" srcDoc={exportContent} />
          ) : (
            <pre className="ost-export-preview">{exportContent}</pre>
          )}
          <div className="ost-toolbar-right ost-export-actions">
            <button
              type="button"
              onClick={() =>
                void copyText(exportContent, exportCopyKey, `已复制 ${exportFormat} 清单`)
              }
            >
              {copiedId === exportCopyKey ? <Check size={14} /> : <Copy size={14} />}
              {copiedId === exportCopyKey ? "已复制" : `复制 ${exportFormat}`}
            </button>
            <button
              type="button"
              className="primary"
              disabled={exportBusy}
              onClick={() => void handleSaveExport()}
            >
              <FileDown size={14} />
              {exportBusy ? "正在导出…" : `保存为 .${extension} 文件`}
            </button>
          </div>
        </Modal>
      )}
    </div>
  );
}
