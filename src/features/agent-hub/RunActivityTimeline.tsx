import { useMemo, useState } from "react";
import {
  BookOpen,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Globe,
  Loader2,
  Pencil,
  Plug,
  SquareTerminal,
  Wrench,
  XCircle,
} from "lucide-react";
import {
  buildSubagentGroupInfo,
  buildToolGroupSummary,
  extractToolDetailPreview,
  formatWorkDuration,
  type AgentHubToolStep,
  type ToolGroupSummary,
} from "../../lib/agent-hub";

const SUBAGENT_COLORS = [
  "#4c8bf5", // blue (Euclid style)
  "#e05252", // coral red (Sagan style)
  "#40b58a", // mint green (Faraday style)
  "#9b6bdf", // violet
  "#e09b3d", // amber
];

function hashName(name: string): number {
  let h = 0;
  for (let i = 0; i < name.length; i += 1) {
    h = (h * 31 + name.charCodeAt(i)) >>> 0;
  }
  return h;
}

function SubagentGlyph({ name }: { name: string }) {
  const hash = hashName(name);
  const color = SUBAGENT_COLORS[hash % SUBAGENT_COLORS.length];
  const shape = hash % 3;
  return (
    <span className="ah-subagent-glyph" style={{ color }} aria-hidden="true">
      <svg width="13" height="13" viewBox="0 0 16 16" fill="currentColor">
        {shape === 0 ? (
          <path d="M8 1.5c1.1 0 1.9.8 2 1.9.1.7.7 1.3 1.4 1.4 1.1.1 1.9.9 1.9 2s-.8 1.9-1.9 2c-.7.1-1.3.7-1.4 1.4-.1 1.1-.9 1.9-2 1.9s-1.9-.8-2-1.9c-.1-.7-.7-1.3-1.4-1.4-1.1-.1-1.9-.9-1.9-2s.8-1.9 1.9-2c.7-.1 1.3-.7 1.4-1.4.1-1.1.9-1.9 2-1.9Z" />
        ) : shape === 1 ? (
          <path d="M5.2 2.4c1.3 0 2.3.8 2.8 1.9.5-1.1 1.5-1.9 2.8-1.9 1.7 0 3 1.3 3 3 0 1.3-.8 2.3-1.9 2.8 1.1.5 1.9 1.5 1.9 2.8 0 1.7-1.3 3-3 3-1.3 0-2.3-.8-2.8-1.9-.5 1.1-1.5 1.9-2.8 1.9-1.7 0-3-1.3-3-3 0-1.3.8-2.3 1.9-2.8C3 7.7 2.2 6.7 2.2 5.4c0-1.7 1.3-3 3-3Z" />
        ) : (
          <path d="M8 1.8 13.8 12.6a1.1 1.1 0 0 1-1 1.6H3.2a1.1 1.1 0 0 1-1-1.6L8 1.8Z" />
        )}
      </svg>
    </span>
  );
}

function ToolCategoryIcon({
  icon,
  isRunning,
}: {
  icon: ToolGroupSummary["icon"];
  isRunning: boolean;
}) {
  if (isRunning) return <Loader2 size={13} className="ah-spin ah-inline-act-icon" />;
  switch (icon) {
    case "edit":
      return <Pencil size={13} className="ah-inline-act-icon" />;
    case "read":
      return <BookOpen size={13} className="ah-inline-act-icon" />;
    case "command":
      return <SquareTerminal size={13} className="ah-inline-act-icon" />;
    case "web":
      return <Globe size={13} className="ah-inline-act-icon" />;
    case "mcp":
      return <Plug size={13} className="ah-inline-act-icon" />;
    default:
      return <Wrench size={13} className="ah-inline-act-icon" />;
  }
}

interface Props {
  groupKey: string;
  subagentSteps: AgentHubToolStep[];
  toolSteps: AgentHubToolStep[];
  nowTickMs?: number;
}

export default function RunActivityTimeline({
  groupKey,
  subagentSteps,
  toolSteps,
  nowTickMs,
}: Props) {
  const [subOpen, setSubOpen] = useState(false);
  const [toolsOpen, setToolsOpen] = useState(false);
  const [expandedStepIds, setExpandedStepIds] = useState<Record<string, boolean>>({});

  const subInfo = useMemo(
    () => (subagentSteps.length > 0 ? buildSubagentGroupInfo(subagentSteps) : null),
    [subagentSteps],
  );
  const toolSummary = useMemo(
    () => (toolSteps.length > 0 ? buildToolGroupSummary(toolSteps) : null),
    [toolSteps],
  );

  if (!subInfo && !toolSummary) return null;

  return (
    <div className="ah-inline-activity-group" data-group-key={groupKey}>
      {subInfo && (
        <div className="ah-inline-activity-block">
          <button
            type="button"
            className="ah-inline-activity-row is-subagent"
            aria-expanded={subOpen}
            onClick={() => setSubOpen((v) => !v)}
          >
            <span className="ah-subagent-avatars">
              {subInfo.items.slice(0, 4).map((item) => (
                <SubagentGlyph key={item.id} name={item.nickname} />
              ))}
            </span>
            <span className={`ah-inline-activity-text${subInfo.hasRunning ? " chat-thinking-label" : ""}`}>
              {subInfo.summaryText}
            </span>
            <span className="ah-inline-activity-chevron" aria-hidden="true">
              {subOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
            </span>
          </button>
          {subOpen && (
            <div className="ah-inline-activity-drawer">
              {subInfo.items.map((item) => (
                <div key={item.id} className="ah-subagent-card">
                  <div className="ah-subagent-card-head">
                    <SubagentGlyph name={item.nickname} />
                    <span className="ah-subagent-card-name">{item.nickname}</span>
                    {item.role && (
                      <span className="ah-subagent-card-meta">{item.role}</span>
                    )}
                    {item.model && (
                      <span className="ah-subagent-card-meta">{item.model}</span>
                    )}
                    <span className={`ah-subagent-card-status status-${item.status}`}>
                      {item.status === "completed"
                        ? "已完成"
                        : item.status === "failed"
                          ? "已中断"
                          : item.status === "interacted"
                            ? "交互中"
                            : "工作中"}
                    </span>
                  </div>
                  {(item.message || item.prompt) && (
                    <div className="ah-subagent-card-body">
                      {item.message || item.prompt}
                    </div>
                  )}
                </div>
              ))}
            </div>
          )}
        </div>
      )}

      {toolSummary && (
        <div className="ah-inline-activity-block">
          <button
            type="button"
            className="ah-inline-activity-row is-tools"
            aria-expanded={toolsOpen}
            onClick={() => setToolsOpen((v) => !v)}
          >
            <ToolCategoryIcon icon={toolSummary.icon} isRunning={toolSummary.isRunning} />
            <span className={`ah-inline-activity-text${toolSummary.isRunning ? " chat-thinking-label" : ""}`}>
              {toolSummary.summaryText}
            </span>
            <span className="ah-inline-activity-chevron" aria-hidden="true">
              {toolsOpen ? <ChevronDown size={12} /> : <ChevronRight size={12} />}
            </span>
          </button>
          {toolsOpen && (
            <div className="ah-inline-activity-drawer">
              {toolSteps.map((step) => {
                const stepExpanded = Boolean(expandedStepIds[step.id]);
                const preview = extractToolDetailPreview(step.detail);
                const dur =
                  step.phase === "running" && nowTickMs
                    ? formatWorkDuration(Math.max(0, nowTickMs - step.startedAt))
                    : step.endedAt && step.endedAt > step.startedAt
                      ? formatWorkDuration(step.endedAt - step.startedAt)
                      : null;
                return (
                  <div key={step.id} className="ah-step-item">
                    <button
                      type="button"
                      className="ah-step-toggle"
                      disabled={!preview}
                      aria-expanded={preview ? stepExpanded : undefined}
                      onClick={() => {
                        if (!preview) return;
                        setExpandedStepIds((prev) => ({
                          ...prev,
                          [step.id]: !prev[step.id],
                        }));
                      }}
                    >
                      {step.phase === "running" ? (
                        <Loader2 size={12} className="ah-spin" />
                      ) : step.phase === "completed" ? (
                        <CheckCircle2 size={12} className="ah-step-icon-ok" />
                      ) : (
                        <XCircle size={12} className="ah-step-icon-fail" />
                      )}
                      <span className="ah-run-tool-name">{step.name}</span>
                      <span className="ah-run-tool-phase">
                        {step.phase === "failed"
                          ? "失败"
                          : dur || (step.phase === "running" ? "执行中" : "完成")}
                      </span>
                      {preview &&
                        (stepExpanded ? (
                          <ChevronDown size={11} />
                        ) : (
                          <ChevronRight size={11} />
                        ))}
                    </button>
                    {stepExpanded && preview && (
                      <pre className="ah-step-detail-pre">{preview}</pre>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
