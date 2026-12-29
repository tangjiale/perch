import { useEffect, useState } from "react";
import { Check, ChevronLeft, ChevronRight, X } from "lucide-react";
import {
  formatInteractivePromptReply,
  type AgentHubInteractivePrompt,
} from "../../lib/agent-hub";

interface InteractiveChoiceCardProps {
  prompt: AgentHubInteractivePrompt;
  disabled?: boolean;
  onSubmit: (replyText: string) => void;
  onDismiss: () => void;
}

export default function InteractiveChoiceCard({
  prompt,
  disabled,
  onSubmit,
  onDismiss,
}: InteractiveChoiceCardProps) {
  const [stepIndex, setStepIndex] = useState(0);
  const [selections, setSelections] = useState<Record<string, string[]>>({});
  const [customInputs, setCustomInputs] = useState<Record<string, string>>({});
  const [customOpen, setCustomOpen] = useState<Record<string, boolean>>({});

  useEffect(() => {
    setStepIndex(0);
    setSelections({});
    setCustomInputs({});
    setCustomOpen({});
  }, [prompt.sourceMessageId]);

  const total = prompt.questions.length;
  const safeIndex = Math.min(Math.max(0, stepIndex), Math.max(0, total - 1));
  const current = prompt.questions[safeIndex];
  if (!current) return null;

  const isMultiQ = total > 1;
  const isMultiSelect = Boolean(current.multiSelect);
  const pickedIds = selections[current.id] || [];
  const currentCustom = customInputs[current.id] || "";
  const isCustomOpen = Boolean(customOpen[current.id]);

  const answeredCount = prompt.questions.reduce((acc, q) => {
    const hasOpt = (selections[q.id]?.length ?? 0) > 0;
    const hasCustom = Boolean(customInputs[q.id]?.trim());
    return acc + (hasOpt || hasCustom ? 1 : 0);
  }, 0);

  const canSubmit = answeredCount > 0 && !disabled;

  function toggleOption(optionId: string) {
    if (disabled) return;
    if (isMultiSelect) {
      setSelections((prev) => {
        const list = prev[current.id] || [];
        const exists = list.includes(optionId);
        return {
          ...prev,
          [current.id]: exists
            ? list.filter((id) => id !== optionId)
            : [...list, optionId],
        };
      });
      return;
    }

    const nextSelections = {
      ...selections,
      [current.id]: [optionId],
    };
    setSelections(nextSelections);

    if (isMultiQ) {
      const nextUnanswered = prompt.questions.findIndex((q, idx) => {
        if (idx <= safeIndex) return false;
        const hasOpt = (nextSelections[q.id]?.length ?? 0) > 0;
        const hasCustom = Boolean(customInputs[q.id]?.trim());
        return !hasOpt && !hasCustom;
      });
      if (nextUnanswered !== -1) {
        window.setTimeout(() => {
          setStepIndex(nextUnanswered);
        }, 120);
      }
    }
  }

  function handleSubmit() {
    if (!canSubmit) return;
    const reply = formatInteractivePromptReply(prompt, selections, customInputs);
    if (!reply.trim()) return;
    onSubmit(reply);
  }

  return (
    <div className="ah-choice-card" role="region" aria-label="方案选择">
      <div className="ah-choice-head">
        <div className="ah-choice-title-wrap">
          <span className="ah-choice-title">{current.title}</span>
          {isMultiSelect && <span className="ah-choice-chip">可多选</span>}
        </div>
        <div className="ah-choice-head-right">
          {isMultiQ && (
            <div className="ah-choice-stepper" aria-label={`第 ${safeIndex + 1} 题，共 ${total} 题`}>
              <button
                type="button"
                className="ah-choice-icon-btn"
                disabled={safeIndex <= 0}
                aria-label="上一题"
                onClick={() => setStepIndex((i) => Math.max(0, i - 1))}
              >
                <ChevronLeft size={13} />
              </button>
              <span className="ah-choice-step-text">
                {safeIndex + 1} / {total}
              </span>
              <button
                type="button"
                className="ah-choice-icon-btn"
                disabled={safeIndex >= total - 1}
                aria-label="下一题"
                onClick={() => setStepIndex((i) => Math.min(total - 1, i + 1))}
              >
                <ChevronRight size={13} />
              </button>
            </div>
          )}
          <button
            type="button"
            className="ah-choice-icon-btn"
            title="关闭卡片，改由输入框手动回复"
            aria-label="关闭选择卡片"
            onClick={onDismiss}
          >
            <X size={13} />
          </button>
        </div>
      </div>

      <div
        className="ah-choice-options"
        role={isMultiSelect ? "group" : "radiogroup"}
        aria-label={current.title}
      >
        {current.options.map((opt) => {
          const selected = pickedIds.includes(opt.id);
          return (
            <button
              key={opt.id}
              type="button"
              role={isMultiSelect ? "checkbox" : "radio"}
              aria-checked={selected}
              className={`ah-choice-option${selected ? " selected" : ""}`}
              disabled={disabled}
              onClick={() => toggleOption(opt.id)}
            >
              <span
                className={`ah-choice-marker${isMultiSelect ? " square" : ""}${selected ? " selected" : ""}`}
                aria-hidden="true"
              >
                {isMultiSelect ? (
                  selected ? <Check size={11} strokeWidth={2.8} /> : null
                ) : (
                  opt.key
                )}
              </span>
              <span className="ah-choice-option-body">
                <span className="ah-choice-option-line">
                  <span className="ah-choice-option-label">{opt.label}</span>
                  {opt.recommended && (
                    <span className="ah-choice-rec-chip">推荐</span>
                  )}
                </span>
                {opt.description && (
                  <span className="ah-choice-option-desc">{opt.description}</span>
                )}
              </span>
              {selected && !isMultiSelect && (
                <Check size={14} className="ah-choice-check" aria-hidden="true" />
              )}
            </button>
          );
        })}

        <div className="ah-choice-custom-wrap">
          {!isCustomOpen && !currentCustom ? (
            <button
              type="button"
              className="ah-choice-custom-trigger"
              onClick={() =>
                setCustomOpen((prev) => ({ ...prev, [current.id]: true }))
              }
            >
              其他 / 自定义说明…
            </button>
          ) : (
            <input
              type="text"
              className="ah-choice-custom-input"
              placeholder="输入其他方案或补充说明…"
              value={currentCustom}
              autoFocus={isCustomOpen && !currentCustom}
              onChange={(e) =>
                setCustomInputs((prev) => ({
                  ...prev,
                  [current.id]: e.target.value,
                }))
              }
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey) {
                  e.preventDefault();
                  if (isMultiQ && safeIndex < total - 1) {
                    setStepIndex((i) => i + 1);
                  } else {
                    handleSubmit();
                  }
                }
              }}
            />
          )}
        </div>
      </div>

      <div className="ah-choice-foot">
        <span className="ah-choice-status">
          {isMultiQ
            ? `已选 ${answeredCount} / ${total} 题`
            : isMultiSelect
              ? "可勾选多项后发送"
              : "点击选择方案，或填写补充说明"}
        </span>
        <div className="ah-choice-foot-actions">
          {isMultiQ && safeIndex > 0 && (
            <button
              type="button"
              className="ah-choice-ghost-btn"
              onClick={() => setStepIndex((i) => Math.max(0, i - 1))}
            >
              上一题
            </button>
          )}
          {isMultiQ && safeIndex < total - 1 && (
            <button
              type="button"
              className="ah-choice-ghost-btn"
              onClick={() => setStepIndex((i) => Math.min(total - 1, i + 1))}
            >
              下一题
            </button>
          )}
          <button
            type="button"
            className="ah-choice-submit-btn"
            disabled={!canSubmit}
            onClick={handleSubmit}
          >
            确认发送
          </button>
        </div>
      </div>
    </div>
  );
}
