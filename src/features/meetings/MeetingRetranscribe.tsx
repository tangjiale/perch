import { Channel } from "@tauri-apps/api/core";
import { useEffect, useRef, useState } from "react";
import GlassSelect from "../../components/GlassSelect";
import Modal from "../../components/Modal";
import { api } from "../../lib/api";
import { localMeetingSpeechModelIds, localMeetingSpeechModels, type LocalMeetingSpeechModelId as Model } from "../../lib/meeting-speech";
import { meetingTime, speakerLabel, type Meeting } from "../../lib/meetings";

type Draft = Pick<Meeting, "segments" | "speakerNames">;

function transcript({ segments, speakerNames }: Draft) {
  const labels = new Map<string, string>();
  return segments.map(({ startMs, speaker, speakerCandidate, text }) => {
    if (speaker && !labels.has(speaker)) labels.set(speaker, speakerNames[speaker] || speakerLabel(speaker, segments));
    return [meetingTime(startMs), speaker ? labels.get(speaker) : speakerCandidate ? `${speakerNames[speakerCandidate] || speakerLabel(speakerCandidate, segments)}（待确认）` : "未知说话人", text].filter(Boolean).join("  ");
  }).join("\n\n") || "暂无文字";
}

export default function MeetingRetranscribe({ workspaceId, meeting, preferred, diarize, visible = true, onClose, onApplied }: {
  workspaceId: string;
  meeting: Meeting;
  preferred: Model;
  diarize: boolean;
  visible?: boolean;
  onClose: () => void;
  onApplied: (meeting: Meeting) => void;
}) {
  const { id, revision } = meeting;
  const [models, setModels] = useState<Model[]>();
  const [model, setModel] = useState<Model>(preferred);
  const [ready, setReady] = useState(false);
  const [speakers, setSpeakers] = useState(false);
  const [progress, setProgress] = useState<number>();
  const [draft, setDraft] = useState<Draft>();
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState("");
  const request = useRef<string | undefined>(undefined);

  useEffect(() => {
    let disposed = false;
    void Promise.all([
      Promise.all(localMeetingSpeechModelIds.map(async (key) => {
        const status = await api.meetingSpeechStatus(key).catch(() => null);
        return status?.state === "ready" && !status.unsupportedReason ? key : null;
      })),
      api.meetingSpeakerModelStatus().catch(() => null),
    ]).then(([results, status]) => {
      if (disposed) return;
      const installed = results.filter((key): key is Model => !!key);
      setModels(installed);
      setModel(installed.includes(preferred) ? preferred : installed[0] ?? preferred);
      const available = status?.state === "ready" && !status.unsupportedReason;
      setReady(available);
      setSpeakers(available && diarize);
    });
    return () => {
      disposed = true;
      const token = request.current;
      request.current = undefined;
      if (token) void api.meetingLocalFinish(workspaceId, id, token, false).catch(() => {});
    };
  }, [workspaceId, id, preferred, diarize]);

  async function start() {
    if (request.current) return;
    const requestId = crypto.randomUUID();
    request.current = requestId;
    setError("");
    setProgress(0);
    const channel = new Channel<number>();
    channel.onmessage = (value) => {
      if (request.current === requestId) setProgress(value);
    };
    try {
      const result = await api.meetingLocalPreview(workspaceId, id, { revision, requestId, model, speakers }, channel);
      if (request.current === requestId) setDraft(result);
    } catch (e) {
      if (request.current !== requestId) return;
      request.current = undefined;
      setProgress(undefined);
      setError(String(e));
    }
  }

  async function apply() {
    const token = request.current;
    if (!token || applying) return;
    setApplying(true);
    setError("");
    try {
      const saved = await api.meetingLocalFinish(workspaceId, id, token, true);
      if (!saved) throw new Error("未能替换转写");
      if (request.current !== token) return;
      request.current = undefined;
      onApplied(saved);
    } catch (e) {
      setError(String(e));
      setApplying(false);
    }
  }

  if (!visible) return null;

  return (
    <Modal title="本机重新转写" wide={!!draft} busy={applying} onClose={onClose}>
      {draft ? <>
        <div className="meeting-compare">
          <section><h4>原稿</h4><pre>{transcript(meeting)}</pre></section>
          <section><h4>新稿 · {localMeetingSpeechModels[model].name}</h4><pre>{transcript(draft)}</pre></section>
        </div>
        <p>替换后将覆盖原文、手工校对和说话人标记，已有纪要会标记为旧版。原录音保留。</p>
      </> : progress !== undefined ? (
        <p className="feedback-progress" role="status">正在本机转写 · {progress}%　取消会保留原稿。</p>
      ) : models?.length ? <>
        <p>使用已保存的录音生成预览，确认后才会替换原稿。</p>
        <GlassSelect aria-label="本机转写模型" value={model}
          options={models.map(value => ({ value, label: localMeetingSpeechModels[value].name }))}
          onValueChange={value => setModel(value as Model)} />
        <p><label><input type="checkbox" disabled={!ready} checked={speakers}
          onChange={event => setSpeakers(event.target.checked)} /> 区分说话人</label></p>
        {!ready && <p className="meeting-hint">请先在「设置与连接 → 会议语音」下载说话人模型。</p>}
      </> : <p>{models ? "没有可用的本机模型，请在「设置与连接 → 会议语音」下载。" : "正在检查本机模型…"}</p>}
      {error && <p role="alert" className="meeting-error">{error}</p>}
      <div className="meeting-dialog-actions">
        <button disabled={applying} onClick={onClose}>取消</button>
        {draft ? <button className="primary" disabled={applying} onClick={apply}>确认替换</button>
          : <button className="primary" disabled={!models?.length || progress !== undefined} onClick={start}>开始转写</button>}
      </div>
    </Modal>
  );
}
