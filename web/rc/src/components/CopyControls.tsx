import { useEffect, useRef, useState } from "react";
import { CheckIcon, CopyIcon } from "./PledIcons";

/** Safe clipboard copy hook with rejection guard and timer cleanup on unmount. */
export function useCopyFeedback(delayMs = 1400): {
  copied: boolean;
  copy: (text: string) => void;
} {
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  const copy = (text: string) => {
    const clip = navigator.clipboard;
    if (!clip?.writeText) return;
    clip
      .writeText(text)
      .then(() => {
        setCopied(true);
        if (timerRef.current !== null) window.clearTimeout(timerRef.current);
        timerRef.current = window.setTimeout(() => {
          timerRef.current = null;
          setCopied(false);
        }, delayMs);
      })
      .catch(() => {
        // Ignore clipboard denials in restricted contexts.
      });
  };

  return { copied, copy };
}

export function HeaderCopyButton({
  text,
  ariaLabel,
  iconOnly = false,
}: {
  text: string;
  ariaLabel: string;
  iconOnly?: boolean;
}) {
  const { copied, copy } = useCopyFeedback();
  return (
    <button
      type="button"
      onClick={(e) => {
        e.stopPropagation();
        copy(text);
      }}
      aria-label={copied ? "Copied" : ariaLabel}
      className={
        iconOnly
          ? "tap flex h-6 w-6 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
          : "tap inline-flex h-6 shrink-0 items-center gap-1 rounded-sm border border-line2 bg-surface px-2 text-[11px] text-dim hover:border-faint hover:bg-hover hover:text-strong"
      }
    >
      {copied ? <CheckIcon size={12} className="text-ok" /> : <CopyIcon size={12} />}
      {!iconOnly && <span>{copied ? "Copied" : "Copy"}</span>}
    </button>
  );
}
