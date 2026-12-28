import { useEffect, useRef, useState, type ReactNode } from "react";
import { closestCenter, pointerWithin, useDraggable, useDroppable, DndContext, KeyboardSensor, PointerSensor, useSensor, useSensors } from "@dnd-kit/core";
import { SortableContext, sortableKeyboardCoordinates, useSortable, verticalListSortingStrategy } from "@dnd-kit/sortable";
import { CSS } from "@dnd-kit/utilities";
import { ChevronRight, FolderInput, FolderPlus, GripVertical, Pencil } from "lucide-react";
import { api, type MeetingGroup, type MeetingGroupChange, type MeetingGroups } from "../../lib/api";
import { meetingTime, type Meeting } from "../../lib/meetings";
import GlassSelect from "../../components/GlassSelect";
import Modal from "../../components/Modal";

function GroupRow({ group, count, searching, busy, toggle, rename, children }: {
  group: MeetingGroup; count: number; searching: boolean; busy: boolean;
  toggle: () => void; rename: () => void; children: ReactNode;
}) {
  const { setNodeRef, setActivatorNodeRef, attributes, listeners, transform, transition, isDragging, active, isOver } =
    useSortable({ id: group.id, disabled: { draggable: busy || searching, droppable: busy } });
  const expanded = searching || !group.collapsed;
  return (
    <section ref={setNodeRef} className="meeting-group" data-target={isOver && !!active?.data.current?.meetingId || undefined} data-dragging={isDragging || undefined} style={{
      transform: CSS.Translate.toString(transform), transition, zIndex: isDragging ? 1 : undefined,
    }}>
      <div className="meeting-group-heading">
        <button className="icon-button" ref={setActivatorNodeRef} {...attributes} {...listeners}
          disabled={busy || searching} aria-label={`拖动排序：${group.name}`} title="拖动排序">
          <GripVertical size={14} />
        </button>
        <button className="meeting-group-toggle" aria-expanded={expanded} disabled={busy || searching} onClick={toggle}>
          <ChevronRight size={14} /><strong title={group.name}>{group.name}</strong><small>{count}</small>
        </button>
        <button className="icon-button" disabled={busy} title="重命名分组" aria-label={`重命名分组：${group.name}`} onClick={rename}>
          <Pencil size={13} />
        </button>
      </div>
      {expanded && children}
    </section>
  );
}

function MeetingCard({ m, selected, disabled, onSelect, canDrag, suppressClick }: {
  m: Meeting; selected?: string; disabled: boolean; onSelect: (meeting: Meeting) => void; canDrag: boolean; suppressClick: () => boolean;
}) {
  const { setNodeRef, attributes, listeners, transform, isDragging } = useDraggable({
    id: `meeting:${m.id}`, data: { meetingId: m.id }, disabled: !canDrag,
  });
  return (
        <button ref={setNodeRef} disabled={disabled}
          {...(canDrag ? attributes : {})}
          {...(canDrag ? listeners : {})}
          title={canDrag ? "拖动到分组或未分组区域" : undefined}
          data-movable={canDrag || undefined}
          data-moving={isDragging || undefined}
          style={isDragging ? { transform: CSS.Translate.toString(transform) } : undefined}
          className={`meeting-list-item ${selected === m.id ? "selected active" : ""}`}
          onClick={() => { if (!suppressClick()) onSelect(m); }}>
          <strong>{m.title}</strong>
          <span>{new Date(m.createdAt).toLocaleDateString("zh-CN")} · {meetingTime(m.durationMs)}</span>
          <p>{m.analysis?.summary || m.segments[0]?.text || "还没有转录内容"}</p>
        </button>
  );
}

function UngroupedDropZone({ active, children }: { active: boolean; children: ReactNode }) {
  const { setNodeRef, isOver } = useDroppable({ id: "__ungrouped__", disabled: !active });
  return (
    <div ref={setNodeRef} className="meeting-ungrouped-drop" data-target={active && isOver ? "true" : undefined}>
      {children}
    </div>
  );
}

type Dialog = { kind: "name"; id?: string } | { kind: "move"; meeting: Meeting };

export default function MeetingGroupList({ workspaceId, enabled, meetings, searching, selected, disabled, onSelect, speakerButton, children }: {
  workspaceId: string; enabled: boolean; meetings: Meeting[]; searching: boolean; selected?: string;
  disabled: boolean; onSelect: (meeting: Meeting) => void; speakerButton: ReactNode; children: ReactNode;
}) {
  const [state, setState] = useState<MeetingGroups>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [dialog, setDialog] = useState<Dialog>();
  const [value, setValue] = useState("");
  const [reload, setReload] = useState(0);
  const [draggingMeetingId, setDraggingMeetingId] = useState<string>();
  const lastDragEndRef = useRef(0);
  const suppressClick = () => Date.now() - lastDragEndRef.current < 250;
  const sensors = useSensors(useSensor(PointerSensor, { activationConstraint: { distance: 5 } }),
    useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }));
  useEffect(() => {
    if (!enabled) return;
    let active = true;
    api.meetingGroups(workspaceId).then(result => {
      if (active) { setState(result); setError(""); }
    }).catch(e => { if (active) setError(String(e)); });
    return () => { active = false; };
  }, [workspaceId, enabled, reload]);

  async function change(action: MeetingGroupChange) {
    if (!state || busy) return;
    setBusy(true);
    setError("");
    try {
      setState(await api.meetingGroups(workspaceId, state.revision, action));
      setDialog(undefined);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  }
  function open(next: Dialog, initial = "") {
    setError("");
    setValue(initial);
    setDialog(next);
  }
  const groups = state?.groups ?? [];
  const membership = new Map<string, string>();
  for (const group of groups) for (const id of group.members) membership.set(id, group.id);
  const buckets = new Map<string, Meeting[]>();
  for (const meeting of [...meetings].sort((a, b) => b.createdAt - a.createdAt)) {
    const id = membership.get(meeting.id) ?? "";
    if (!buckets.has(id)) buckets.set(id, []);
    buckets.get(id)!.push(meeting);
  }
  function item(m: Meeting) {
    return (
      <div className="meeting-entry" key={m.id}>
        <MeetingCard m={m} selected={selected} disabled={disabled} onSelect={onSelect}
          canDrag={!busy && !disabled && groups.length > 0} suppressClick={suppressClick} />
        {!!groups.length && <button className="icon-button" title="移动到分组" aria-label={`移动到分组：${m.title}`}
          disabled={busy} onClick={() => open({ kind: "move", meeting: m }, membership.get(m.id))}>
          <FolderInput size={15} />
        </button>}
      </div>
    );
  }
  const close = () => { setDialog(undefined); };
  return <>
    {enabled && <div className="meeting-group-actions">
      {speakerButton}
      <button disabled={!state || busy} onClick={() => open({ kind: "name" })}><FolderPlus size={15} />新建分组</button>
    </div>}
    {error && !dialog && <div role="alert" className="meeting-error">{error}
      <button onClick={() => { setState(undefined); setReload(n => n + 1); }}>刷新分组</button>
    </div>}
    <div className="meeting-list">
      <DndContext sensors={sensors} collisionDetection={args =>
        args.active.data.current?.meetingId ? pointerWithin(args) : closestCenter(args)
      } onDragStart={({ active }) => {
        const meeting = active.data.current?.meetingId;
        if (meeting) setDraggingMeetingId(String(meeting));
      }} onDragCancel={() => {
        setDraggingMeetingId(undefined);
        lastDragEndRef.current = Date.now();
      }} onDragEnd={({ active, over }) => {
        setDraggingMeetingId(undefined);
        lastDragEndRef.current = Date.now();
        const meeting = active.data.current?.meetingId;
        if (meeting) {
          if (!over) return;
          const target = String(over.id) === "__ungrouped__" ? null : String(over.id);
          const currentGroup = membership.get(String(meeting)) ?? null;
          if (target !== currentGroup) void change({ type: "move", meeting: String(meeting), group: target });
          return;
        }
        if (over && over.id !== active.id) void change({ type: "sort", id: String(active.id), target: String(over.id) });
      }}>
        <SortableContext items={groups} strategy={verticalListSortingStrategy}>
          {groups.map(group => {
            const rows = buckets.get(group.id) ?? [];
            if (searching && !rows.length) return null;
            return <GroupRow key={group.id} group={group} count={rows.length} busy={busy} searching={searching}
              toggle={() => void change({ type: "collapse", id: group.id, collapsed: !group.collapsed })}
              rename={() => open({ kind: "name", id: group.id }, group.name)}>
              {rows.map(item)}
            </GroupRow>;
          })}
        </SortableContext>
        <UngroupedDropZone active={!!draggingMeetingId && membership.has(draggingMeetingId)}>
          {buckets.get("")?.map(item)}
        </UngroupedDropZone>
      </DndContext>
      {children}
    </div>
    {dialog && <Modal title={dialog.kind === "move" ? "移动到分组" : dialog.id ? "重命名分组" : "新建分组"} busy={busy} onClose={close}>
      <form onSubmit={event => {
        event.preventDefault();
        if (dialog.kind === "move") void change({ type: "move", meeting: dialog.meeting.id, group: value || null });
        else if (dialog.id) void change({ type: "rename", id: dialog.id, name: value.trim() });
        else void change({ type: "create", name: value.trim() });
      }}>
        {dialog.kind === "move" ? <>
          <p>{dialog.meeting.title}</p>
          <GlassSelect aria-label="目标分组" disabled={busy} value={value} onValueChange={setValue}
            options={[{ value: "", label: "未分组" }, ...groups.map(g => ({ value: g.id, label: g.name }))]} />
        </> : <input className="meeting-group-name" autoFocus aria-label="分组名称" placeholder="输入分组名称" maxLength={48}
          disabled={busy} value={value} onChange={event => setValue(event.target.value)} />}
        {error && <p className="meeting-error" role="alert">{error}</p>}
        <div className="meeting-dialog-actions">
          <button type="button" disabled={busy} onClick={close}>取消</button>
          <button className="primary" type="submit" disabled={busy || (dialog.kind === "name" && !value.trim())}>
            {dialog.kind === "move" ? "确认移动" : "保存分组"}
          </button>
        </div>
      </form>
    </Modal>}
  </>;
}
