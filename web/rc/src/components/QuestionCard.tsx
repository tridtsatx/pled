import { useState } from "react";
import { Question as QuestionIcon } from "@phosphor-icons/react";
import type { Question, QuestionAnswer } from "../protocol/types";

export function QuestionCard({
  question,
  onAnswer,
}: {
  question: Question;
  onAnswer: (questionId: string, answer: QuestionAnswer) => void;
}) {
  const [selected, setSelected] = useState<number[]>(() => {
    const rec = question.options.findIndex((o) => o.recommended);
    return rec !== -1 && !question.multi_select ? [rec] : [];
  });
  const [freeText, setFreeText] = useState("");

  const toggle = (idx: number) => {
    if (question.multi_select) {
      setSelected((prev) =>
        prev.includes(idx) ? prev.filter((i) => i !== idx) : [...prev, idx].sort((a, b) => a - b),
      );
    } else {
      setSelected([idx]);
    }
  };

  const canSubmit = selected.length > 0 || freeText.trim().length > 0;

  return (
    <div className="max-w-full min-w-0 overflow-hidden rounded-md border border-line2 bg-raised p-3">
      <div className="flex flex-wrap items-center gap-2">
        <QuestionIcon size={15} className="shrink-0 text-accent-text" />
        {question.header && (
          <span className="inline-flex h-5 items-center rounded-sm border border-accent-line bg-accent-soft px-[7px] font-mono text-[10.5px] text-accent-text">
            {question.header}
          </span>
        )}
        <span className="text-[13px] font-semibold text-strong">Model question</span>
        <span className="ml-auto max-w-full truncate font-mono text-[11px] text-dim">{question.agent_name}</span>
      </div>

      <p className="mt-2 text-[13.5px] leading-relaxed break-words text-strong">{question.question}</p>

      <div className="mt-2.5 space-y-1.5">
        {question.options.map((opt, idx) => {
          const active = selected.includes(idx);
          return (
            <button
              key={idx}
              type="button"
              onClick={() => toggle(idx)}
              className={`tap flex min-h-[44px] w-full flex-col items-start rounded-sm border px-3 py-2.5 text-left sm:min-h-0 sm:py-2 ${
                active
                  ? "border-accent-line bg-sel text-strong"
                  : "border-line bg-surface text-fg hover:border-line2 hover:bg-hover"
              }`}
            >
              <div className="flex w-full flex-wrap items-center gap-2">
                <span className="min-w-0 break-words text-[13px] font-medium text-strong">{opt.label}</span>
                {opt.recommended && (
                  <span className="shrink-0 rounded-sm border border-accent-line bg-accent-soft px-1.5 font-mono text-[10px] text-accent-text">
                    recommended
                  </span>
                )}
              </div>
              {opt.description && (
                <span className="mt-0.5 w-full min-w-0 break-words text-[12px] text-dim">{opt.description}</span>
              )}
            </button>
          );
        })}
      </div>

      <input
        type="text"
        value={freeText}
        onChange={(e) => setFreeText(e.target.value)}
        placeholder="Or type a custom answer…"
        className="mt-2.5 h-10 w-full rounded-sm border border-line2 bg-surface2 px-2.5 text-[16px] text-strong placeholder:text-faint sm:h-7 sm:px-2 sm:text-[13px]"
      />

      <div className="mt-3 flex flex-wrap items-center gap-2 sm:gap-1.5">
        <button
          type="button"
          disabled={!canSubmit}
          onClick={() =>
            onAnswer(question.id, {
              selected,
              ...(freeText.trim() ? { free_text: freeText.trim() } : {}),
              cancelled: false,
            })
          }
          className="tap h-11 rounded-md bg-accent px-4 text-[13px] font-semibold text-accent-ink hover:bg-strong disabled:opacity-40 sm:h-7 sm:px-3 sm:text-[12px]"
        >
          Submit answer
        </button>
        <button
          type="button"
          onClick={() => onAnswer(question.id, { selected: [], cancelled: true })}
          className="tap h-11 rounded-md border border-line2 bg-transparent px-4 text-[13px] text-dim hover:border-faint hover:bg-hover hover:text-strong sm:h-7 sm:px-3 sm:text-[12px]"
        >
          Cancel
        </button>
      </div>
    </div>
  );
}
