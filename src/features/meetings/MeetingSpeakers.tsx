import { useEffect, useId, useRef, useState } from "react";
import { api, type MeetingSpeakerMark, type MeetingSpeakerProfile } from "../../lib/api";
import { meetingTime } from "../../lib/meetings";
import GlassSelect from "../../components/GlassSelect";
import Modal from "../../components/Modal";

function useSpeakerProfiles(workspaceId: string) {
  const [profiles, setProfiles] = useState<MeetingSpeakerProfile[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    let active = true;
    setLoading(true);
    setError("");
    void api.meetingSpeakerProfiles(workspaceId).then(
      (values) => { if (active) setProfiles(values); },
      (cause) => { if (active) setError(String(cause)); },
    ).finally(() => { if (active) setLoading(false); });
    return () => { active = false; };
  }, [workspaceId, attempt]);
  return { profiles, setProfiles, loading, error, reload: () => setAttempt((n) => n + 1) };
}

function ProfileLoadStatus({ loading, error, reload }: ReturnType<typeof useSpeakerProfiles>) {
  if (loading) return <p className="meeting-hint" role="status">正在读取已保存说话人…</p>;
  if (!error) return null;
  return (
    <div className="meeting-error" role="alert">
      无法读取已保存说话人。{error} <button type="button" onClick={reload}>重试读取</button>
    </div>
  );
}

export type SpeakerChoice = Pick<MeetingSpeakerMark, "name" | "profileId" | "remember" | "sampleRange" | "singleSegment">;

export function MeetingSpeakerMarkDialog({
  workspaceId, meetingId, initialName, startMs, endMs, canRemember, retry, available, onClose, onMark,
}: {
  workspaceId: string;
  meetingId: string;
  retry: boolean;
  initialName: string;
  startMs: number;
  endMs: number;
  canRemember: boolean;
  available: boolean;
  onClose: () => void;
  onMark: (choice: SpeakerChoice) => Promise<void>;
}) {
  const saved = useSpeakerProfiles(workspaceId);
  const [profileId, setProfileId] = useState("");
  const [name, setName] = useState(initialName);
  const [singleSegment, setSingleSegment] = useState(false);
  const [remember, setRemember] = useState(retry);
  const [sampleStart, setSampleStart] = useState(startMs);
  const [sampleEnd, setSampleEnd] = useState(Math.min(endMs, startMs + 20_000));
  const [previewing, setPreviewing] = useState(false);
  const [preview, setPreview] = useState("");
  const sampleRange = { startMs: sampleStart, endMs: sampleEnd };
  const canTrim = endMs - startMs >= 2_500;
  useEffect(() => { setPreview(""); }, [sampleStart, sampleEnd, profileId, remember]);
  async function previewSample() {
    setPreviewing(true);
    setError("");
    try {
      const audio = await api.meetingAudio(workspaceId, meetingId, sampleRange);
      setPreview(`data:audio/wav;base64,${audio.audioBase64}`);
    } catch (cause) {
      setError(String(cause));
    } finally {
      setPreviewing(false);
    }
  }
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const locked = useRef(false);
  const nameId = useId();
  const rememberHintId = useId();
  const busy = pending || previewing;
  const start = meetingTime(startMs);
  const end = meetingTime(endMs);
  const canSubmit = !!(available && (profileId
    ? !saved.loading && !saved.error && saved.profiles.some((profile) => profile.id === profileId)
    : name.trim()));

  return (
    <Modal title="标记说话人" busy={busy} onClose={onClose}>
      <form className="meeting-speaker-form" onSubmit={async (event) => {
        event.preventDefault();
        if (locked.current || !canSubmit) return;
        locked.current = true;
        setPending(true);
        setError("");
        try {
          await onMark(profileId
            ? { profileId, remember: false, singleSegment }
            : {
              name: name.trim(), singleSegment, remember: canRemember && remember,
              ...(canRemember && remember && canTrim ? { sampleRange } : {}),
            });
        } catch (cause) {
          setError(String(cause));
          if (profileId) saved.reload();
        } finally {
          locked.current = false;
          setPending(false);
        }
      }}>
        <p className="meeting-hint">转录片段 {start === end ? start : `${start}–${end}`}</p>
        <GlassSelect aria-label="标记范围" disabled={busy} value={singleSegment ? "one" : "all"}
          options={[{ value: "all", label: "同步本场同一说话人" }, { value: "one", label: "仅修改这一段" }]}
          onValueChange={v => setSingleSegment(v === "one")} />
        <p className="meeting-hint">{singleSegment ? "此段独立标记，不更改其他发言。" : canRemember
          ? "保存后自动匹配本场未命名的发言。录音中标记会在结束后匹配，无需记住声纹。"
          : "相同说话人编号会同步改名。安装说话人模型后，还可匹配本场其他未命名发言。"}</p>
        <ProfileLoadStatus {...saved} />
        {(saved.profiles.length > 0 || !!profileId) && (
          <GlassSelect
            aria-label="选择已保存说话人或手填名字"
            disabled={busy}
            value={profileId}
            onValueChange={setProfileId}
            options={[{ value: "", label: "手填名字" }, ...saved.profiles.map((profile) => ({
              value: profile.id, label: profile.name,
            }))]}
          />
        )}
        {!profileId && (
          <>
            <label htmlFor={nameId}>说话人姓名</label>
            <input id={nameId} value={name} disabled={busy} onChange={(event) => setName(event.target.value)} />
            {canRemember && (
              <div>
                <label className="meeting-speaker-check">
                  <input type="checkbox" checked={remember} disabled={busy} aria-describedby={rememberHintId}
                    onChange={(event) => setRemember(event.target.checked)} />
                  记住声纹
                </label>
                <p id={rememberHintId} className="meeting-hint">
                  {remember
                    ? "声纹仅在本机用于跨会议匹配。请选择约 3–20 秒清晰单人发言，姓名仍标记整段。"
                    : "只保存姓名不会加入说话人管理。勾选后将尝试登记声纹。"}
                </p>
                {remember && (canTrim ? (
                  <div className="meeting-voice-sample">
                    <label>起点 {meetingTime(sampleStart)}
                      <input type="range" min={startMs} max={endMs - 2500} step={1} value={sampleStart}
                        disabled={busy} onChange={(e) => {
                          const start = e.target.valueAsNumber;
                          setSampleStart(start);
                          setSampleEnd(Math.min(endMs, start + sampleEnd - sampleStart));
                        }} />
                    </label>
                    <label>终点 {meetingTime(sampleEnd)}
                      <input type="range" min={sampleStart + 2500} max={Math.min(endMs, sampleStart + 20000)}
                        step={1} value={sampleEnd} disabled={busy} onChange={(e) => setSampleEnd(e.target.valueAsNumber)} />
                    </label>
                    {preview ? <audio aria-label="声纹选段试听" controls autoPlay src={preview} /> :
                      <button type="button" disabled={busy || !available} onClick={() => void previewSample()}>
                        {previewing ? "正在读取…" : `试听选段（${((sampleEnd - sampleStart) / 1000).toFixed(1)} 秒）`}
                      </button>}
                  </div>
                ) : <p className="meeting-hint">本段不足 2.5 秒，只能保存本次姓名。请选更长的发言登记声纹。</p>)}
              </div>
            )}
          </>
        )}
        {!available && <p className="meeting-hint" role="status">转录片段已变化，请返回列表重新选择。</p>}
        {error && <p className="meeting-error" role="alert">{error}</p>}
        <div className="meeting-dialog-actions">
          <button type="button" disabled={busy} onClick={onClose}>取消</button>
          <button className="primary" type="submit" disabled={busy || !canSubmit}>
            {pending ? (remember && !profileId ? "正在登记声纹…" : "正在标记…") : "保存标记"}
          </button>
        </div>
      </form>
    </Modal>
  );
}

export function MeetingSpeakerProfilesDialog({ workspaceId, onClose }: { workspaceId: string; onClose: () => void }) {
  const saved = useSpeakerProfiles(workspaceId);
  const [action, setAction] = useState<{ type: "rename" | "remove"; profile: MeetingSpeakerProfile }>();
  const [name, setName] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const locked = useRef(false);
  const nameId = useId();
  function choose(type: "rename" | "remove", profile: MeetingSpeakerProfile) {
    setError("");
    setName(profile.name);
    setAction({ type, profile });
  }
  async function submit() {
    if (!action || locked.current || (action.type === "rename" && !name.trim())) return;
    const { profile, type } = action;
    locked.current = true;
    setBusy(true);
    setError("");
    try {
      if (type === "rename") {
        const updated = await api.meetingSpeakerProfileRename(workspaceId, profile.id, profile.revision, name.trim());
        saved.setProfiles((all) => all.map((item) => item.id === updated.id ? updated : item));
      } else {
        await api.meetingSpeakerProfileDelete(workspaceId, profile.id, profile.revision);
        saved.setProfiles((all) => all.filter((item) => item.id !== profile.id));
      }
    } catch (cause) {
      setError(`操作未确认。${String(cause)}`);
      saved.reload();
    } finally {
      locked.current = false;
      setBusy(false);
      setAction(undefined);
    }
  }

  return (
    <Modal title="说话人管理" busy={busy} onClose={onClose}>
      {error && <p className="meeting-error" role="alert">{error}</p>}
      {action ? (
        <form className="meeting-speaker-form" onSubmit={(event) => { event.preventDefault(); void submit(); }}>
          {action.type === "rename" ? (
            <>
              <label htmlFor={nameId}>说话人姓名</label>
              <input id={nameId} value={name} disabled={busy} onChange={(event) => setName(event.target.value)} />
            </>
          ) : <p>确认移除「{action.profile.name}」的已保存声纹？已有会议中的说话人标记会保留。</p>}
          <div className="meeting-dialog-actions">
            <button type="button" disabled={busy} onClick={() => setAction(undefined)}>取消</button>
            <button className={action.type === "rename" ? "primary" : "danger"} type="submit"
              disabled={busy || (action.type === "rename" && (!name.trim() || name.trim() === action.profile.name))}>
              {action.type === "rename" ? "保存姓名" : "确认移除"}
            </button>
          </div>
        </form>
      ) : (
        <>
          <ProfileLoadStatus {...saved} />
          {!saved.loading && !saved.error && (saved.profiles.length ? (
            <ul className="meeting-speaker-profiles">
              {saved.profiles.map((profile) => (
                <li key={profile.id}>
                  <span>{profile.name}</span>
                  <button type="button" aria-label={`改名 ${profile.name}`} onClick={() => choose("rename", profile)}>改名</button>
                  <button type="button" aria-label={`移除 ${profile.name}`} onClick={() => choose("remove", profile)}>移除</button>
                </li>
              ))}
            </ul>
          ) : <p className="meeting-hint">暂无已保存说话人。在转录片段标记姓名时可选择记住声纹。</p>)}
        </>
      )}
    </Modal>
  );
}
