import { useState } from "react";
import {
  BanIcon,
  CheckIcon,
  ChevronIcon,
  FileTextIcon,
  PencilIcon,
  SearchIcon,
  TerminalIcon,
  ToolIcon,
  XIcon,
} from "./PledIcons";
import { formatDuration } from "../protocol/ndjson";
import type { DiffStat, ToolStatus } from "../protocol/types";
import { HeaderCopyButton } from "./CopyControls";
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
    return <TerminalIcon size={14} className={cls} />;
  }
  if (
    lower.includes("edit") ||
    lower.includes("write") ||
    lower.includes("patch") ||
    lower.includes("replace")
  ) {
    return <PencilIcon size={14} className={cls} />;
  }
  if (lower.includes("read") || lower.includes("view") || lower.includes("cat")) {
    return <FileTextIcon size={14} className={cls} />;
  }
  if (
    lower.includes("search") ||
    lower.includes("grep") ||
    lower.includes("glob") ||
    lower.includes("find")
  ) {
    return <SearchIcon size={14} className={cls} />;
  }
  return <ToolIcon size={14} className={cls} />;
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
          <XIcon size={13} className="shrink-0 text-danger" />
        </>
      ) : (
        <CheckIcon size={13} className="shrink-0 text-ok" />
      );
    case "error":
      return (
        <>
          {nonZeroExit && (
            <span className="inline-flex h-5 items-center rounded-sm border border-danger/35 bg-danger-soft px-[7px] font-mono text-[11px] text-danger">
              exit {exitCode}
            </span>
          )}
          <XIcon size={13} className="shrink-0 text-danger" />
        </>
      );
    case "denied":
      return (
        <>
          <span className="inline-flex h-5 items-center rounded-sm border border-line bg-surface px-[7px] text-[11px] text-dim">
            denied
          </span>
          <BanIcon size={13} className="shrink-0 text-dim" />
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
  const copyCommand = rawSummary.replace(/^\$\s*/, "");

  return (
    <div
      className={`flex w-full max-w-full min-w-0 flex-col overflow-hidden rounded-md border ${
        open ? "border-line bg-surface" : "border-transparent"
      }`}
    >
      <div
        className={`transcript-tool-row flex min-h-[30px] w-full max-w-full flex-wrap items-center gap-x-1.5 gap-y-1 px-2 py-1 transition-colors hover:bg-hover sm:flex-nowrap sm:gap-2 sm:py-0.5 ${
          open ? "border-b border-line bg-surface" : "rounded-sm bg-transparent"
        }`}
      >
        <button
          type="button"
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
          className="flex min-w-0 flex-1 items-center gap-1.5 text-left sm:gap-2"
        >
          <ChevronIcon open={open} size={12} className="shrink-0 text-faint" />
          <ToolKindIcon name={name} failed={failed} />
          <span
            className={`shrink-0 text-[12.5px] font-medium ${
              status === "running" ? "text-strong" : "text-fg"
            }`}
          >
            {displayName}
          </span>
          {summary && (
            <span className="transcript-code max-w-full min-w-0 truncate font-mono text-dim">
              {summary}
            </span>
          )}
          {diff && (diff.added > 0 || diff.removed > 0) && (
            <span className="shrink-0 font-mono text-[11px] tabular-nums">
              <span className="text-ok">+{diff.added}</span>{" "}
              <span className="text-danger">-{diff.removed}</span>
            </span>
          )}
        </button>
        <div className="ml-auto flex shrink-0 items-center gap-2">
          {taskId && onOpenTasks && (
            <button
              type="button"
              onClick={onOpenTasks}
              className="tap inline-flex h-5 items-center rounded-sm border border-accent-line bg-accent-soft px-[7px] font-mono text-[11px] text-accent-text hover:bg-hover"
            >
              task
            </button>
          )}
          {durationMs !== undefined && (
            <span className="font-mono text-[11px] text-faint tabular-nums">
              {formatDuration(durationMs)}
            </span>
          )}
          <StatusIndicator status={status} exitCode={exitCode} />
        </div>
      </div>

      {open && (
        <div className="space-y-2 p-2">
          {intent && <p className="m-0 px-1 text-[12px] break-words text-dim">{intent}</p>}

          {isBash && copyCommand && (
            <div className="flex items-center justify-between gap-2 rounded-sm border border-line bg-side px-2.5 py-1.5">
              <code className="transcript-code min-w-0 flex-1 truncate font-mono text-strong">
                $ {copyCommand}
              </code>
              <HeaderCopyButton text={copyCommand} ariaLabel="Copy command" iconOnly />
            </div>
          )}

          {body ? (
            <div className="max-w-full overflow-hidden rounded-sm border border-line bg-side">
              <div className="flex h-8 items-center justify-between gap-2 border-b border-line px-2.5">
                <span className="text-[11px] font-medium text-dim">
                  {isDiff ? "Diff" : "Output"}
                </span>
                <HeaderCopyButton text={body} ariaLabel={isDiff ? "Copy diff" : "Copy output"} />
              </div>
              {isDiff ? (
                <div className="max-h-80 max-w-full overflow-y-auto">
                  <DiffView
                    text={body}
                    langHint={inferToolLang(name, title, body)}
                    filePath={title}
                  />
                </div>
              ) : (
                <pre className="transcript-code code-pre m-0 max-h-80 max-w-full overflow-auto px-3 py-2.5 font-mono text-fg">
                  <HighlightedCode value={body} lang={inferToolLang(name, title, body)} />
                </pre>
              )}
              {exitCode !== undefined && exitCode !== 0 && (
                <div className="border-t border-line px-2.5 py-1.5 font-mono text-[11px] text-dim">
                  exit <span className="text-danger">{exitCode}</span>
                </div>
              )}
            </div>
          ) : (
            <p className="m-0 px-1 py-1 text-[12px] text-faint italic">No output preview.</p>
          )}
        </div>
      )}
    </div>
  );
}
