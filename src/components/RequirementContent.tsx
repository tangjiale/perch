import { useRef, useState, type SyntheticEvent } from "react";
import { Download, Paperclip, X } from "lucide-react";
import { api } from "../lib/api";
import type { RequirementAttachment, TaskAttachment } from "../lib/types";
import { RequirementRichTextEditor } from "./TaskRichTextEditor";
import "./requirement-content.css";

const fileLimit = 5 * 1024 * 1024;
const prefix = "data:application/octet-stream;base64,";

function byteSize(file: TaskAttachment) {
  if ("fileId" in file) return file.size;
  const padding = file.dataUrl.endsWith("==") ? 2 : file.dataUrl.endsWith("=") ? 1 : 0;
  return (file.dataUrl.length - prefix.length) * 3 / 4 - padding;
}

function readAttachment(file: File): Promise<RequirementAttachment> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve({ name: file.name, dataUrl: String(reader.result) });
    reader.onerror = reader.onabort = () => reject(Error("附件读取失败，请重新选择。"));
    reader.readAsDataURL(file.slice(0, file.size, "application/octet-stream"));
  });
}

type FileProps<T extends TaskAttachment = RequirementAttachment> = {
  attachments: T[];
  disabled?: boolean;
  onAttachmentsChange?: (files: T[]) => void;
};

export function RequirementAttachments<T extends TaskAttachment>({ attachments, disabled, onAttachmentsChange }: FileProps<T>) {
  const [error, setError] = useState("");
  const [saving, setSaving] = useState(false);
  const [notice, setNotice] = useState("");
  async function download(file: TaskAttachment) {
    setSaving(true);
    setNotice("");
    setError("");
    try {
      if (await api.downloadRequirementAttachment(file)) setNotice("附件已保存");
    } catch {
      setError("附件保存失败，请检查保存位置。");
    } finally {
      setSaving(false);
    }
  }

  if (!attachments.length) return null;
  return <div className="requirement-files">
    {attachments.map((file, index) => (
      <div className="requirement-file" key={index}>
        <Paperclip size={15} />
        <span>{file.name}</span>
        <small>{Math.ceil(byteSize(file) / 1024)} KB</small>
        <button className="icon-button" type="button" title="另存附件" aria-label={`另存 ${file.name}`}
          disabled={saving || disabled} onClick={() => void download(file)}><Download size={15} /></button>
        {onAttachmentsChange && <button className="icon-button" type="button" title="移除附件"
          aria-label={`移除 ${file.name}`} disabled={saving || disabled}
          onClick={() => onAttachmentsChange(attachments.filter((_, i) => i !== index))}><X size={15} /></button>}
      </div>
    ))}
    {error && <span role="alert" className="error">{error}</span>}
    {notice && <span role="status">{notice}</span>}
  </div>;
}

type Props = FileProps & {
  value: string;
  onChange?: (html: string) => void;
  onBusyChange?: (busy: boolean) => void;
};

export function RequirementContent({ value, onChange, attachments, onAttachmentsChange, disabled, onBusyChange }: Props) {
  const input = useRef<HTMLInputElement>(null);
  const [processing, setProcessing] = useState(false);
  const [error, setError] = useState("");
  function setBusy(busy: boolean) {
    setProcessing(busy);
    onBusyChange?.(busy);
  }
  async function add(files: File[]) {
    if (!files.length || !onAttachmentsChange || processing || disabled) return;
    setError("");
    if (files.length + attachments.length > 20 || files.some(file => file.size > fileLimit)) {
      setError("最多 20 个附件，每个不超过 5 MB。");
      return;
    }
    if (attachments.reduce((n, f) => n + byteSize(f), 0) + files.reduce((n, f) => n + f.size, 0) > 2 * fileLimit) {
      setError("附件合计不能超过 10 MB。");
      return;
    }
    setBusy(true);
    try {
      onAttachmentsChange([...attachments, ...await Promise.all(files.map(readAttachment))]);
    } catch {
      setError("无法读取附件，请重新选择。");
    } finally {
      setBusy(false);
    }
  }
  function receive(event: SyntheticEvent, files: FileList) {
    if (!files.length || !onAttachmentsChange) return;
    // 单张图片交给正文编辑器，普通文件和多文件作为附件整体加入，避免只读取首项。
    if (files.length === 1 && /^image\/(png|jpeg|gif|webp)$/.test(files[0].type)
      && (event.target as Element).closest(".task-rich-body")) return;
    event.preventDefault();
    event.stopPropagation();
    void add([...files]);
  }
  return <div className="requirement-content"
    onPasteCapture={e => receive(e, e.clipboardData.files)}
    onDropCapture={e => receive(e, e.dataTransfer.files)}
    onDragOver={e => { if (e.dataTransfer.types.includes("Files")) e.preventDefault(); }}>
    <RequirementRichTextEditor value={value} disabled={!onChange || !!disabled || processing}
      readOnly={!onChange} onBusyChange={setBusy} onChange={html => onChange?.(html)} />
    {onAttachmentsChange && <div className="requirement-add-file">
      <input ref={input} type="file" hidden multiple onChange={event => {
        void add([...(event.target.files ?? [])]);
        event.target.value = "";
      }} />
      <button type="button" disabled={disabled || processing} onClick={() => input.current?.click()}>
        <Paperclip size={15} />添加附件
      </button>
      <small>可粘贴截图或插入图片。单个文件限 5 MB，附件合计限 10 MB。</small>
    </div>}
    {error && <span role="alert" className="error">{error}</span>}
    <RequirementAttachments attachments={attachments} onAttachmentsChange={onAttachmentsChange}
      disabled={disabled || processing} />
  </div>;
}
