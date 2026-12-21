import { useEffect, useState } from "react";
import { Copy, Eye, EyeOff, Plus, RefreshCw, Trash2, Zap } from "lucide-react";
import Modal from "../components/Modal";
import { api, native, type EnvironmentSnapshot } from "../lib/api";
import syncScript from "./environment-sync.zsh?raw";
import "./environment.css";

type Entry = EnvironmentSnapshot["entries"][number];
type Draft = { mode: "新增" | "修改" | "覆盖" | "删除"; name: string; value: string };
const validName = /^[A-Za-z_][A-Za-z0-9_]*$/;
const sources = {
  process: "启动时继承",
  complex: "动态或重复配置 · 只读",
  zshrc: "~/.zshrc",
};
const warning = "保存会将值以纯文本写入 ~/.zshrc，请勿填写密码或密钥。值按字面保存，不展开变量或执行命令。";

// 与侧栏折叠状态一样，仅保存本机列表偏好，不保存变量值。
const hiddenKey = "perch:environment:hidden-names";
function readHidden(): Set<string> {
  try {
    const names = JSON.parse(localStorage.getItem(hiddenKey) ?? "[]");
    if (Array.isArray(names)) return new Set(names.filter(n => typeof n === "string" && validName.test(n)));
  } catch { /* 存储不可用时仍可使用本次会话 */ }
  return new Set();
}

export default function EnvironmentTool({ notify }: { notify: (text: string) => void }) {
  const [snapshot, setSnapshot] = useState<EnvironmentSnapshot>();
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState(true);
  const [applying, setApplying] = useState(false);
  const [applyResult, setApplyResult] = useState<{ ok: boolean; text: string }>();
  const [error, setError] = useState("");
  const [hidden, setHidden] = useState(readHidden);
  const [showHidden, setShowHidden] = useState(false);
  const [shown, setShown] = useState(new Map<string, string | null>());
  const [draft, setDraft] = useState<Draft>();
  const [visible, setVisible] = useState(false);
  const [removed, setRemoved] = useState<string[]>([]);

  useEffect(() => {
    if (!native) return;
    let active = true;
    api.environmentList().then(
      (data) => { if (active) setSnapshot(data); },
      () => { if (active) setError("读取环境变量失败，请刷新重试。"); },
    ).finally(() => { if (active) setBusy(false); });
    return () => { active = false; };
  }, []);

  if (!native) return <p className="tool-panel">浏览器预览不支持环境变量管理，请使用栖点桌面端。</p>;

  const filter = query.trim().toLowerCase();
  const hiddenCount = snapshot?.entries.filter(e => hidden.has(e.name)).length ?? 0;
  const entries = snapshot?.entries.filter(({ name }) =>
    (showHidden || !hidden.has(name)) && name.toLowerCase().includes(filter)) ?? [];
  const allShown = entries.length > 0 && entries.every(e => shown.has(e.name));
  const conflict = draft?.mode === "新增" && snapshot?.entries.find(e => e.name === draft.name);
  const invalid = draft && !validName.test(draft.name);
  // 只拼接已校验的标识符，复制后仍保留删除记录，方便多个终端分别生效。
  const command = removed.length
    ? `unset ${removed.join(" ")} && source ~/.zshrc`
    : "source ~/.zshrc";

  // 交互式 zsh 默认不识别粘贴的注释。只发送固定脚本和经过校验的名称。
  const syncCommand = `{
[[ ! -f ~/.zshrc ]] || { ${command}; }
${syncScript.replace(/^#.*$/gm, "").trim()}
}`;

  async function applyNow() {
    if (!snapshot?.writable || busy) return;
    setShown(new Map());
    setError("");
    setApplyResult(undefined);
    setApplying(true);
    setBusy(true);
    try {
      await api.environmentApply(snapshot.revision);
      setApplyResult({ ok: true, text: "已在系统终端当前标签页加载 ~/.zshrc" });
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : "";
      setApplyResult({ ok: false, text: /\p{Script=Han}/u.test(message)
        ? message : "无法确认加载结果，请查看系统终端。" });
    } finally {
      setApplying(false);
      setBusy(false);
    }
  }

  async function refresh() {
    setApplyResult(undefined);
    setShown(new Map());
    setBusy(true);
    setError("");
    try {
      const next = await api.environmentList();
      setSnapshot(next);
      setRemoved(names => names.filter(name =>
        !next.entries.some(e => e.name === name && e.source !== "process")));
    } catch {
      setError("刷新失败，请检查配置文件后重试。");
    } finally {
      setBusy(false);
    }
  }

  function open(mode: Draft["mode"], name = "", value = "") {
    setError("");
    setShown(new Map());
    setVisible(false);
    setDraft({ mode, name, value });
  }

  function mask(name: string) {
    const next = new Map(shown);
    next.delete(name);
    setShown(next);
  }

  function toggleHidden(name: string) {
    const next = new Set(hidden);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    mask(name);
    setHidden(next);
    if (!next.size) setShowHidden(false);
    try {
      localStorage.setItem(hiddenKey, JSON.stringify([...next]));
    } catch {
      notify("无法保存隐藏偏好，仅本次有效");
    }
  }

  async function reveal(names: string[], edit = false) {
    if (!snapshot || busy || !names.length) return;
    setError("");
    setBusy(true);
    try {
      const values = await api.environmentReveal(snapshot.revision, names);
      if (edit) {
        const value = values[0]?.[1];
        if (value == null) throw new Error();
        open("修改", names[0], value);
      } else {
        setShown(new Map([...shown, ...values]));
      }
    } catch {
      setShown(new Map());
      setError("无法读取变量值，配置可能已变化，请刷新重试。");
    } finally {
      setBusy(false);
    }
  }

  function close() {
    setDraft(undefined);
    setError("");
  }

  async function save() {
    if (!draft || !snapshot?.writable || busy || invalid || conflict) return;
    const { name, mode, value } = draft;
    const deleting = mode === "删除";
    setBusy(true);
    setError("");
    try {
      const next = await api.environmentChange(snapshot.revision, name, deleting ? null : value);
      setSnapshot(next);
      setApplyResult(undefined);
      setRemoved(names => deleting ? [...new Set([...names, name])] : names.filter(n => n !== name));
      close();
      notify(deleting ? "已删除配置，可点击「立即生效」更新系统终端" : "已保存到 ~/.zshrc");
    } catch (cause) {
      const message = cause instanceof Error ? cause.message : "";
      setError(/\p{Script=Han}/u.test(message)
        ? message
        : "未能确认写入结果，请关闭弹窗并刷新后核对配置。");
    } finally {
      setBusy(false);
    }
  }

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      notify("已复制，请在已打开的 zsh 终端中执行");
    } catch {
      notify("复制失败，请手动复制生效命令");
    }
  }

  return (
    <section className="env-panel" aria-label="环境变量管理">
      <div className="env-toolbar">
        <input type="search" aria-label="搜索变量名" placeholder="搜索变量名" value={query}
          disabled={busy} onChange={e => { setQuery(e.target.value); setShown(new Map()); }} />
        <button disabled={busy || !hiddenCount} aria-pressed={showHidden}
          onClick={() => { setShowHidden(!showHidden); setShown(new Map()); }}>
          {showHidden ? "收起隐藏项" : "显示隐藏项"}（{hiddenCount}）
        </button>
        <button disabled={busy || !entries.length} aria-pressed={allShown}
          onClick={() => allShown ? setShown(new Map()) : void reveal(entries.map(e => e.name))}>
          {allShown ? <EyeOff size={15} /> : <Eye size={15} />}
          {allShown ? "隐藏全部变量值" : "显示全部变量值"}
        </button>
        <button disabled={busy} onClick={refresh}><RefreshCw size={15} />刷新</button>
        {snapshot?.writable && <button className="primary" disabled={busy} onClick={() => open("新增")}>
          <Plus size={15} />新增变量
        </button>}
      </div>
      {snapshot && (snapshot.writable ? (
        <>
          <p className="tool-hint">{warning} 新开的交互式 zsh 自动生效。</p>
          <div className="env-command">
            <div>
              <strong>macOS 终端 · 当前标签页</strong>
              <p>将在最前窗口的本地 zsh 中重新加载 ~/.zshrc。请先确保提示符为空，避免误执行未提交的输入。</p>
              {applyResult && <p role={applyResult.ok ? "status" : "alert"}
                className={applyResult.ok ? "env-applied" : "tool-error"}>{applyResult.text}</p>}
            </div>
            <button className="primary" disabled={busy} onClick={applyNow}>
              <Zap size={15} />{applying ? "正在生效…" : "立即生效"}
            </button>
          </div>
          <details className="env-sync">
            <summary>其他终端的手动命令与自动同步</summary>
            <code>{command}</code>
            <button disabled={busy} onClick={() => copy(command)}><Copy size={15} />复制生效命令</button>
            <p>在每个已打开的 zsh 终端执行一次下方脚本。它会重新加载 ~/.zshrc，之后在执行下一条命令前同步更改。其他编辑器替换此文件时，单引号赋值和删除也可能同步。关闭终端后失效。</p>
            <button disabled={busy} onClick={() => copy(syncCommand)}><Copy size={15} />复制自动同步脚本</button>
            <pre>{syncCommand}</pre>
          </details>
          <p className="tool-hint">栖点启动时继承的变量只能用同名配置覆盖，不能直接删除。动态或重复配置仅可查看。</p>
        </>
      ) : <p className="tool-hint">当前系统仅支持查看栖点启动时继承的环境变量。仅 macOS 支持编辑。</p>)}
      {busy && !applying && !draft && <p role="status">正在读取环境变量…</p>}
      {error && !draft && <p role="alert" className="tool-error">{error}</p>}
      {!busy && snapshot && !entries.length && <p role="status">{filter ? "没有匹配的变量" : hiddenCount ? "所有变量均已隐藏，可点击顶部「显示隐藏项」查看。" : "暂无环境变量"}</p>}
      {entries.map(({ name, source }: Entry) => {
        const revealed = shown.has(name);
        const value = shown.get(name);
        const isHidden = hidden.has(name);
        const writable = snapshot?.writable && validName.test(name);
        return (
          <div className="env-row" key={name}>
            <div>
              <strong>{name}</strong>
              <small>{sources[source]}</small>
              <code>{revealed ? value === null ? "（无法读取）" : value || "（空值）" : "••••••••"}</code>
            </div>
            <button className="icon-button" title={revealed ? "隐藏值" : "查看值"}
              aria-label={`${revealed ? "隐藏" : "查看"} ${name}`} disabled={busy}
              onClick={() => revealed ? mask(name) : reveal([name])}>
              {revealed ? <EyeOff size={16} /> : <Eye size={16} />}
            </button>
            <button disabled={busy} aria-label={`${isHidden ? "取消隐藏" : "隐藏变量"} ${name}`}
              onClick={() => toggleHidden(name)}>
              {isHidden ? "取消隐藏" : "隐藏此项"}
            </button>
            {writable && source === "process" &&
              <button disabled={busy} onClick={() => open("覆盖", name)}>同名覆盖</button>}
            {writable && source === "zshrc" && <>
              <button disabled={busy} onClick={() => reveal([name], true)}>修改</button>
              <button className="icon-button danger" disabled={busy} title="删除"
                aria-label={`删除 ${name}`} onClick={() => open("删除", name)}><Trash2 size={16} /></button>
            </>}
          </div>
        );
      })}
      {draft && (
        <Modal title={`${draft.mode}环境变量`} busy={busy} onClose={close}>
          <form className="tool-dialog-form env-form" onSubmit={e => { e.preventDefault(); void save(); }}>
            {draft.mode === "删除" ? (
              <p>确定从 ~/.zshrc 删除 <strong>{draft.name}</strong> 吗？删除后可能仍会显示栖点启动时继承的同名变量。</p>
            ) : <>
              <label className="tool-field">变量名
                <input required autoComplete="off" spellCheck={false} value={draft.name}
                  disabled={busy || draft.mode !== "新增"}
                  onChange={e => setDraft({ ...draft, name: e.target.value })} />
              </label>
              {draft.name && invalid && <span className="tool-error">请使用英文字母、数字或下划线，首位不能是数字。</span>}
              {conflict && <span className="tool-error">该变量已存在，请在列表中{conflict.source === "process" ? "选择同名覆盖" : conflict.source === "complex" ? "查看只读配置" : "选择修改"}。</span>}
              <label className="tool-field">变量值
                <input type={visible ? "text" : "password"} autoComplete="new-password"
                  spellCheck={false} disabled={busy} value={draft.value}
                  onPaste={event => {
                    if (/[\r\n]/.test(event.clipboardData.getData("text/plain"))) {
                      event.preventDefault();
                      setError("变量值仅支持单行，已取消粘贴。");
                    }
                  }}
                  onChange={e => {
                    setError("");
                    setDraft({ ...draft, value: e.target.value });
                  }} />
              </label>
              <button type="button" disabled={busy} onClick={() => setVisible(!visible)}>
                {visible ? "隐藏值" : "显示值"}
              </button>
              <p className="tool-hint">{warning}{draft.value === "" && " 当前将保存为空值。"}</p>
            </>}
            {error && <p role="alert" className="tool-error">{error}</p>}
            <div className="tool-actions">
              <button type="button" disabled={busy} onClick={close}>取消</button>
              <button type="submit" className={draft.mode === "删除" ? "danger" : "primary"}
                disabled={busy || invalid || !!conflict}>
                {draft.mode === "删除" ? "确认删除" : "保存"}
              </button>
            </div>
          </form>
        </Modal>
      )}
    </section>
  );
}
