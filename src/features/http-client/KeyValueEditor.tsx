import { useMemo, useState } from "react";
import { open } from "@tauri-apps/plugin-dialog";
import { FolderOpen, Plus, Trash2 } from "lucide-react";
import { native } from "../../lib/api";
import {
  COMMON_HEADER_NAMES,
  createEmptyFormPart,
  createEmptyKv,
  formatBulkKeyValues,
  parseBulkKeyValues,
  type HttpFormPart,
  type HttpKvItem,
} from "../../lib/http-client";

interface KeyValueEditorProps {
  items: HttpKvItem[];
  onChange: (items: HttpKvItem[]) => void;
  keyPlaceholder?: string;
  valuePlaceholder?: string;
  descPlaceholder?: string;
  headerAutocomplete?: boolean;
  allowBulk?: boolean;
}

export function KeyValueEditor({
  items,
  onChange,
  keyPlaceholder = "参数名",
  valuePlaceholder = "值（支持 <<变量>> / {{变量}}）",
  descPlaceholder = "说明",
  headerAutocomplete = false,
  allowBulk = true,
}: KeyValueEditorProps) {
  const [bulkMode, setBulkMode] = useState(false);
  const [bulkText, setBulkText] = useState("");
  const listId = useMemo(
    () => (headerAutocomplete ? "hc-common-headers-list" : undefined),
    [headerAutocomplete],
  );

  const toggleBulk = () => {
    if (!bulkMode) {
      setBulkText(formatBulkKeyValues(items));
      setBulkMode(true);
    } else {
      onChange(parseBulkKeyValues(bulkText));
      setBulkMode(false);
    }
  };

  const updateItem = (id: string, patch: Partial<HttpKvItem>) => {
    onChange(items.map((item) => (item.id === id ? { ...item, ...patch } : item)));
  };

  const removeItem = (id: string) => {
    onChange(items.filter((item) => item.id !== id));
  };

  return (
    <div className="hc-kv-wrap">
      {headerAutocomplete && (
        <datalist id={listId}>
          {COMMON_HEADER_NAMES.map((name) => (
            <option key={name} value={name} />
          ))}
        </datalist>
      )}
      <div className="hc-kv-toolbar">
        <span className="hc-kv-count">
          共 {items.filter((i) => i.enabled && i.key.trim()).length} 项启用
        </span>
        <div className="hc-kv-actions">
          {!bulkMode && (
            <button
              type="button"
              onClick={() => onChange([...items, createEmptyKv()])}
            >
              <Plus size={12} aria-hidden="true" />
              添加行
            </button>
          )}
          {allowBulk && (
            <button type="button" onClick={toggleBulk}>
              {bulkMode ? "切回表格" : "批量编辑"}
            </button>
          )}
          {!bulkMode && items.length > 0 && (
            <button type="button" onClick={() => onChange([])}>
              清空
            </button>
          )}
        </div>
      </div>

      {bulkMode ? (
        <textarea
          className="hc-bulk-textarea"
          value={bulkText}
          onChange={(e) => {
            setBulkText(e.target.value);
            onChange(parseBulkKeyValues(e.target.value));
          }}
          placeholder={"每行一条，格式：key: value\n以 // 开头的行表示禁用"}
          spellCheck={false}
        />
      ) : items.length === 0 ? (
        <div className="hc-kv-empty">
          暂无条目，点击「添加行」或切换「批量编辑」快速录入。
        </div>
      ) : (
        <div className="hc-kv-list">
          {items.map((item) => (
            <div key={item.id} className={`hc-kv-row${item.enabled ? "" : " is-disabled"}`}>
              <input
                type="checkbox"
                checked={item.enabled}
                aria-label="启用该项"
                onChange={(e) => updateItem(item.id, { enabled: e.target.checked })}
              />
              <input
                type="text"
                list={listId}
                value={item.key}
                placeholder={keyPlaceholder}
                spellCheck={false}
                onChange={(e) => updateItem(item.id, { key: e.target.value })}
              />
              <input
                type="text"
                value={item.value}
                placeholder={valuePlaceholder}
                spellCheck={false}
                onChange={(e) => updateItem(item.id, { value: e.target.value })}
              />
              <input
                type="text"
                className="hc-kv-desc"
                value={item.description}
                placeholder={descPlaceholder}
                onChange={(e) => updateItem(item.id, { description: e.target.value })}
              />
              <button
                type="button"
                className="icon-button hc-kv-del"
                title="删除行"
                onClick={() => removeItem(item.id)}
              >
                <Trash2 size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

export function MultipartEditor({
  items,
  onChange,
}: {
  items: HttpFormPart[];
  onChange: (items: HttpFormPart[]) => void;
}) {
  const updateItem = (id: string, patch: Partial<HttpFormPart>) => {
    onChange(items.map((item) => (item.id === id ? { ...item, ...patch } : item)));
  };

  const pickFile = async (id: string) => {
    if (!native) return;
    const picked = await open({
      multiple: false,
      directory: false,
      title: "选择上传文件",
    });
    if (typeof picked === "string" && picked.trim()) {
      updateItem(id, { filePath: picked, kind: "file" });
    }
  };

  return (
    <div className="hc-kv-wrap">
      <div className="hc-kv-toolbar">
        <span className="hc-kv-count">Multipart 表单字段（{items.length}）</span>
        <div className="hc-kv-actions">
          <button
            type="button"
            onClick={() => onChange([...items, createEmptyFormPart("", "", "text")])}
          >
            <Plus size={12} aria-hidden="true" />
            文本字段
          </button>
          <button
            type="button"
            onClick={() => onChange([...items, createEmptyFormPart("", "", "file")])}
          >
            <FolderOpen size={12} aria-hidden="true" />
            文件字段
          </button>
        </div>
      </div>

      {items.length === 0 ? (
        <div className="hc-kv-empty">暂无表单字段，可添加文本或本地文件上传。</div>
      ) : (
        <div className="hc-kv-list">
          {items.map((item) => (
            <div key={item.id} className={`hc-kv-row is-multipart${item.enabled ? "" : " is-disabled"}`}>
              <input
                type="checkbox"
                checked={item.enabled}
                onChange={(e) => updateItem(item.id, { enabled: e.target.checked })}
              />
              <input
                type="text"
                value={item.key}
                placeholder="字段名"
                spellCheck={false}
                onChange={(e) => updateItem(item.id, { key: e.target.value })}
              />
              {item.kind === "file" ? (
                <div className="hc-file-picker">
                  <span className="hc-file-path" title={item.filePath ?? ""}>
                    {item.filePath ? item.filePath.split(/[/\\]/).pop() : "未选择文件"}
                  </span>
                  <button type="button" disabled={!native} onClick={() => void pickFile(item.id)}>
                    选择
                  </button>
                </div>
              ) : (
                <input
                  type="text"
                  value={item.value}
                  placeholder="文本值"
                  spellCheck={false}
                  onChange={(e) => updateItem(item.id, { value: e.target.value })}
                />
              )}
              <button
                type="button"
                className="icon-button hc-kv-del"
                title="删除字段"
                onClick={() => onChange(items.filter((x) => x.id !== item.id))}
              >
                <Trash2 size={13} />
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
