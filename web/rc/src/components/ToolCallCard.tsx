import { useState } from "react";
import {
  CaretDown,
  CaretRight,
  Check,
  FileText,
  MagnifyingGlass,
  PencilSimple,
  Prohibit,
  Terminal,
  Wrench,
  X,
} from "@phosphor-icons/react";
import { formatDuration } from "../protocol/ndjson";
import type { DiffStat, ToolStatus } from "../protocol/types";
import { DiffView, looksLikeUnifiedDiff } from "./DiffView";
import { HighlightedCode } from "./Markdown";
import { PledBrailleSpinner } from "./PledBrailleSpinner";
import { inferToolLang } from "../syntax/highlight";

/** Extracts trailing `[exit code N]` marker matching the desktop GUI's `model_transcript.rs`. */
function extractExitCodeAndBody(preview: string): { exitCode?: number; body: string } {
  if (!preview) return { body: "" };
  let exitCode: number | undefined;
  const kept: string[] = [];
  for (const line of preview.split("\n")) {
    const trimmed = line.trim();
    if (trimmed.startsWith("[exit code ") && trimmed.endsWith("]")) {
      const raw = trimmed.slice("[exit code ".length, -1).trim();
      const parsed = Number.parseInt(raw, 10);
      if (Number.isInteger(parsed) && String(parsed) === raw) {
        exitCode = parsed;
        continue;
      }
    }
    kept.push(line);
  }
  return { exitCode, body: kept.join("\n") };
}

function ToolKindIcon({ name, failed }: { name: string; failed: boolean }) {
  const lower = name.toLowerCase();
  const cls = `shrink-0 ${failed ? "text-danger" : "text-dim"}`;
  if (lower.includes("bash") || lower.includes("shell") || lower.includes("exec")) {
    return <Terminal size={14} className={cls} />;
  }
  if (
    lower.includes("edit") ||
    lower.includes("write") ||
    lower.includes("patch") ||
    lower.includes("replace")
  ) {
    return <PencilSimple size={14} className={cls} />;
  }
  if (lower.includes("read") || lower.includes("view") || lower.includes("cat")) {
    return <FileText size={14} className={cls} />;
  }
  if (
    lower.includes("search") ||
    lower.includes("grep") ||
    lower.includes("glob") ||
    lower.includes("find")
  ) {
    return <MagnifyingGlass size={14} className={cls} />;
  }
  return <Wrench size={14} className={cls} />;
}

function formatToolLabel(name: string): string {
  if (!name) return "Tool";
  if (/^[a-z]+$/.test(name)) {
    return name[0].toUpperCase() + name.slice(1);
  }
  return name;
}

function StatusIndicator({ status, exitCode }: { status: ToolStatus; exitCode?: number }) {
  const nonZeroExit = exitCode !== undefined && exitCode !== 0;
  switch (status) {
    case "running":
      return <PledBrailleSpinner size={13} className="shrink-0 text-dim" />;
    case "ok":
      return nonZeroExit ? (
        <>
          <span className="inline-flex h-5 items-center rounded-sm border border-danger/35 bg-danger-soft px-[7px] font-mono text-[11px] text-danger">
            exit {exitCode}
          </span>
          <X size={14} className="shrink-0 text-danger" />
        </>
      ) : (
        <Check size={14} className="shrink-0 text-ok" />
      );
    case "error":
      return (
        <>
          {nonZeroExit && (
            <span className="inline-flex h-5 items-center rounded-sm border border-danger/35 bg-danger-soft px-[7px] font-mono text-[11px] text-danger">
              exit {exitCode}
            </span>
          )}
          <X size={14} className="shrink-0 text-danger" />
        </>
      );
    case "denied":
      return (
        <>
          <span className="inline-flex h-5 items-center rounded-sm border border-line bg-surface px-[7px] text-[11px] text-dim">
            denied
          </span>
          <Prohibit size={13} className="shrink-0 text-dim" />
        </>
      );
    case "backgrounded":
      return (
        <span className="inline-flex h-5 items-center rounded-sm border border-cyan/35 bg-cyan-soft px-[7px] font-mono text-[11px] text-cyan">
          bg
        </span>
      );
  }
}

export function ToolCallCard({
  title,
  name,
  intent,
  status,
  preview,
  diff,
  durationMs,
  taskId,
  onOpenTasks,
}: {
  title: string;
  name: string;
  intent?: string;
  status: ToolStatus;
  preview: string;
  diff?: DiffStat;
  durationMs?: number;
  taskId?: string;
  onOpenTasks?: () => void;
}) {
  const { exitCode, body } = extractExitCodeAndBody(preview);
  const failed = status === "error" || (exitCode !== undefined && exitCode !== 0);
  const [open, setOpen] = useState(status === "error" || status === "denied");
  const isDiff = body.length > 0 && looksLikeUnifiedDiff(body);
  const isBash = /bash|shell|exec/i.test(name);
  const displayName = formatToolLabel(name);
  const rawSummary = title && title.trim() !== name.trim() ? title.trim() : "";
  const summary =
    isBash && rawSummary && !rawSummary.startsWith("$") && !rawSummary.startsWith(displayName)
      ? `$ ${rawSummary}`
      : rawSummary;

  return (
    <div className="flex w-full flex-col">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className={`transcript-tool-row flex w-full flex-wrap items-center gap-x-1.5 gap-y-1 rounded-sm py-0.5 pr-2 pl-1 text-left transition-colors hover:bg-hover sm:flex-nowrap sm:gap-2 sm:py-0 ${
          open ? "bg-hover" : "bg-transparent"
        }`}
      >
        {open ? (
          <CaretDown size={12} className="shrink-0 text-faint" />
        ) : (
          <CaretRight size={12} className="shrink-0 text-faint" />
        )}
        <ToolKindIcon name={name} failed={failed} />
        <span
          className={`shrink-0 text-[12.5px] font-medium ${
            status === "running" ? "text-strong" : "text-fg"
          }`}
        >
          {displayName}
        </span>
        {summary && (
          <span className="transcript-code min-w-0 truncate font-mono text-dim">{summary}</span>
        )}
        {diff && (diff.added > 0 || diff.removed > 0) && (
          <span className="shrink-0 font-mono text-[11px] tabular-nums">
            <span className="text-ok">+{diff.added}</span>{" "}
            <span className="text-danger">-{diff.removed}</span>
          </span>
        )}
        <span className="ml-auto flex shrink-0 items-center gap-2">
          {taskId && onOpenTasks && (
            <span
              role="button"
              tabIndex={0}
              onClick={(e) => {
                e.stopPropagation();
                onOpenTasks();
              }}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === " ") {
                  e.stopPropagation();
                  onOpenTasks();
                }
              }}
              className="inline-flex h-5 items-center rounded-sm border border-accent-line bg-accent-soft px-[7px] font-mono text-[11px] text-accent-text hover:bg-hover"
            >
              task
            </span>
          )}
          {durationMs !== undefined && (
            <span className="font-mono text-[11px] text-faint tabular-nums">
              {formatDuration(durationMs)}
            </span>
          )}
          <StatusIndicator status={status} exitCode={exitCode} />
        </span>
      </button>
      {open && (
        <div className="mt-1 overflow-hidden rounded-md border border-line bg-side">
          {intent && (
            <p className="m-0 border-b border-line bg-surface px-3 py-1.5 text-[12px] break-words text-dim">
              {intent}
            </p>
          )}
          {body ? (
            isDiff ? (
              <DiffView text={body} />
            ) : (
              <pre className="transcript-code code-pre m-0 max-h-80 overflow-auto p-3 font-mono text-fg">
                <HighlightedCode value={body} lang={inferToolLang(name, title, body)} />
              </pre>
            )
          ) : (
            <p className="m-0 px-3 py-2 text-[12px] text-faint italic">No output preview.</p>
          )}
        </div>
      )}
    </div>
  );
}
