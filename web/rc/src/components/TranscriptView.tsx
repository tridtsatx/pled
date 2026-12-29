import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  CaretDown,
  CaretRight,
  Check,
  Copy,
  File as FileIcon,
  GitBranch,
  Image as ImageIcon,
  PencilSimple,
  Robot,
  Terminal,
  WarningCircle,
  X,
} from "@phosphor-icons/react";
import { formatBytes } from "../protocol/ndjson";
import type {
  PermissionDecision,
  QuestionAnswer,
  TranscriptItem,
} from "../protocol/types";
import type { SessionViewState } from "../state/sessionReducer";
import { Markdown } from "./Markdown";
import { PermissionCard } from "./PermissionCard";
import { PledBrailleSpinner } from "./PledBrailleSpinner";
import { QuestionCard } from "./QuestionCard";
import { ToolCallCard } from "./ToolCallCard";

function CopyButton({ text, label = "Copy" }: { text: string; label?: string }) {
  const [copied, setCopied] = useState(false);
  return (
    <button
      type="button"
      onClick={() => {
        void navigator.clipboard?.writeText(text).then(() => {
          setCopied(true);
          setTimeout(() => setCopied(false), 1400);
        });
      }}
      className="tap inline-flex items-center gap-1 rounded-sm px-1.5 py-0.5 text-[11px] text-faint hover:bg-hover hover:text-fg"
    >
      {copied ? <Check size={11} className="text-ok" /> : <Copy size={11} />}
      <span>{copied ? "Copied" : label}</span>
    </button>
  );
}

function ReasoningBlock({
  text,
  complete,
  defaultExpanded = false,
}: {
  text: string;
  complete: boolean;
  defaultExpanded?: boolean;
}) {
  const [open, setOpen] = useState(!complete || defaultExpanded);

  useEffect(() => {
    setOpen(!complete || defaultExpanded);
  }, [complete, defaultExpanded]);

  return (
    <div className="flex w-full flex-col gap-1">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex h-6 w-fit items-center gap-1.5 rounded-sm px-1.5 text-left text-[12px] text-dim hover:bg-hover hover:text-fg"
      >
        {open ? (
          <CaretDown size={12} className="shrink-0 text-faint" />
        ) : (
          <CaretRight size={12} className="shrink-0 text-faint" />
        )}
        {!complete && <PledBrailleSpinner size={12} className="shrink-0 text-dim" />}
        <span>{complete ? "Thought" : "Thinking…"}</span>
      </button>
      {open && (
        <div className="transcript-body ml-[14px] border-l-2 border-line2 py-1 pl-3 leading-[1.5] text-dim whitespace-pre-wrap break-words">
          {text.trim()}
        </div>
      )}
    </div>
  );
}

function BashCommandRow({
  command,
  output,
  exitCode,
}: {
  command: string;
  output: string;
  exitCode?: number;
}) {
  const [open, setOpen] = useState(output.length > 0);
  const failed = exitCode !== undefined && exitCode !== 0;
  return (
    <div className="flex w-full flex-col">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className={`transcript-tool-row flex w-full items-center gap-2 rounded-sm pr-2 pl-1 text-left transition-colors hover:bg-hover ${
          open ? "bg-hover" : "bg-transparent"
        }`}
      >
        {open ? (
          <CaretDown size={12} className="shrink-0 text-faint" />
        ) : (
          <CaretRight size={12} className="shrink-0 text-faint" />
        )}
        <Terminal size={14} className={`shrink-0 ${failed ? "text-danger" : "text-dim"}`} />
        <span className="shrink-0 text-[12.5px] font-medium text-fg">Bash</span>
        <span className="transcript-code min-w-0 truncate font-mono text-dim">$ {command}</span>
        <span className="ml-auto flex shrink-0 items-center gap-2">
          {exitCode !== undefined && failed && (
            <span className="inline-flex h-5 items-center rounded-sm border border-danger/35 bg-danger-soft px-[7px] font-mono text-[11px] text-danger">
              exit {exitCode}
            </span>
          )}
          {exitCode !== undefined &&
            (failed ? (
              <X size={14} className="shrink-0 text-danger" />
            ) : (
              <Check size={14} className="shrink-0 text-ok" />
            ))}
        </span>
      </button>
      {open && output && (
        <div className="mt-1 overflow-hidden rounded-md border border-line bg-side">
          <pre className="transcript-code code-pre m-0 max-h-64 overflow-auto p-3 font-mono text-fg">
            {output}
          </pre>
        </div>
      )}
    </div>
  );
}

export function findStreamingReasoningSeq(
  transcript: readonly TranscriptItem[],
  turnActive: boolean,
): number | null {
  if (!turnActive) return null;
  for (let i = transcript.length - 1; i >= 0; i -= 1) {
    const item = transcript[i];
    if (item.kind === "notice") continue;
    if (item.kind === "reasoning" && !item.complete && item.text.trim().length > 0) {
      return item.seq;
    }
    return null;
  }
  return null;
}

function TranscriptRow({
  item,
  turnNumber,
  showThinking,
  isStreamingReasoning,
  onBranchFrom,
  onBranchEdit,
  onOpenTasks,
}: {
  item: TranscriptItem;
  turnNumber: number;
  showThinking: boolean;
  isStreamingReasoning: boolean;
  onBranchFrom: (seq: number) => void;
  onBranchEdit: (seq: number, text: string) => void;
  onOpenTasks: () => void;
}) {
  switch (item.kind) {
    case "user":
      return (
        <div className="transcript-user-block group w-full rounded-md bg-surface">
          <div className="transcript-body leading-[1.57] text-strong whitespace-pre-wrap break-words">
            {item.text}
          </div>
          <div className="mt-1.5 flex flex-wrap items-center justify-between gap-2 text-[11px] text-faint">
            <span className="tabular-nums">Turn {turnNumber}</span>
            <div className="flex items-center gap-0.5 opacity-75 sm:opacity-0 sm:transition-opacity sm:group-hover:opacity-100 focus-within:opacity-100">
              <CopyButton text={item.text} />
              <button
                type="button"
                onClick={() => onBranchFrom(item.seq)}
                className="tap inline-flex items-center gap-1 rounded-sm px-1.5 py-0.5 text-[11px] text-faint hover:bg-hover hover:text-fg"
                title="Clone session including this message"
              >
                <GitBranch size={11} />
                <span>Branch</span>
              </button>
              <button
                type="button"
                onClick={() => onBranchEdit(item.seq, item.text)}
                className="tap inline-flex items-center gap-1 rounded-sm px-1.5 py-0.5 text-[11px] text-faint hover:bg-hover hover:text-fg"
                title="Branch before this message and edit it"
              >
                <PencilSimple size={11} />
                <span>Edit branch</span>
              </button>
            </div>
          </div>
        </div>
      );

    case "assistant":
      return (
        <div className="group flex w-full flex-col items-start">
          <div className="w-full min-w-0 max-w-full">
            <Markdown content={item.text} />
            {!item.complete && (
              <span className="mt-1 inline-block h-3.5 w-1.5 animate-pulse bg-accent align-middle" />
            )}
          </div>
          {item.complete && (
            <div className="mt-1 flex items-center gap-0.5 opacity-75 sm:opacity-0 sm:transition-opacity sm:group-hover:opacity-100 focus-within:opacity-100">
              <CopyButton text={item.text} />
              <button
                type="button"
                onClick={() => onBranchFrom(item.seq)}
                className="tap inline-flex items-center gap-1 rounded-sm px-1.5 py-0.5 text-[11px] text-faint hover:bg-hover hover:text-fg"
                title="Branch session from this reply"
              >
                <GitBranch size={11} />
                <span>Branch from here</span>
              </button>
            </div>
          )}
        </div>
      );

    case "reasoning":
      return (
        <ReasoningBlock
          text={item.text}
          complete={item.complete || !isStreamingReasoning}
          defaultExpanded={showThinking}
        />
      );

    case "tool_call":
      return (
        <ToolCallCard
          title={item.title}
          name={item.name}
          intent={item.intent}
          status={item.status}
          preview={item.preview}
          diff={item.diff}
          durationMs={item.duration_ms}
          taskId={item.task}
          onOpenTasks={onOpenTasks}
        />
      );

    case "bash_command":
      return (
        <BashCommandRow
          command={item.command}
          output={item.output}
          exitCode={item.exit_code}
        />
      );

    case "notice": {
      const tone =
        item.level === "error"
          ? "border-danger/40 bg-danger-soft text-danger"
          : item.level === "warn"
            ? "border-warn/40 bg-warn-soft text-warn"
            : item.level === "success"
              ? "border-ok/35 bg-ok-soft text-ok"
              : "border-line bg-surface text-dim";
      return (
        <div className={`min-w-0 rounded-md border px-3 py-2 text-[12px] break-words ${tone}`}>
          {item.text}
        </div>
      );
    }

    case "files":
      return (
        <div className="flex flex-wrap gap-1.5">
          {item.files.map((f, idx) => (
            <span
              key={idx}
              className="inline-flex h-6 max-w-full min-w-0 items-center gap-1.5 rounded-sm border border-line bg-surface px-2 font-mono text-[11px] text-fg"
            >
              <FileIcon size={12} className="shrink-0 text-dim" />
              <span className="max-w-[200px] min-w-0 truncate">{f.name}</span>
              <span className="shrink-0 text-faint">{formatBytes(f.size)}</span>
            </span>
          ))}
        </div>
      );

    case "images":
      return (
        <div className="flex flex-wrap gap-1.5">
          {item.images.map((img, idx) => (
            <span
              key={idx}
              className="inline-flex h-6 max-w-full min-w-0 items-center gap-1.5 rounded-sm border border-line bg-surface px-2 font-mono text-[11px] text-fg"
            >
              <ImageIcon size={12} className="shrink-0 text-dim" />
              <span className="max-w-[240px] min-w-0 truncate">{img.name || img.mime}</span>
            </span>
          ))}
        </div>
      );

    case "agent_message":
      return (
        <div className="rounded-md border border-line bg-surface px-3 py-2 text-[12.5px]">
          <div className="mb-1 flex items-center gap-1.5 font-mono text-[11px] text-dim">
            <Robot size={13} className="text-cyan" />
            <span className="text-strong">
              {item.direction === "to_subagent"
                ? `→ ${item.subagent_name}`
                : `${item.subagent_name} asks`}
            </span>
          </div>
          <p className="m-0 min-w-0 whitespace-pre-wrap break-words text-fg">{item.text}</p>
          {item.reply && item.reply.outcome === "answered" && (
            <div className="mt-1.5 min-w-0 border-t border-line pt-1.5 text-[12px] text-dim whitespace-pre-wrap break-words">
              Reply: {item.reply.text}
            </div>
          )}
        </div>
      );

    case "permission":
      return (
        <div className="min-w-0 rounded-md border border-line bg-surface px-3 py-1.5 font-mono text-[11.5px] break-words text-dim">
          Permission: {item.title}
        </div>
      );

    case "question":
      return (
        <div className="min-w-0 rounded-md border border-line bg-surface px-3 py-2 text-[12.5px] break-words text-dim">
          <span className="font-semibold text-fg">{item.question.question}</span>
          {item.answer && (
            <div className="mt-1 font-mono text-[11.5px] text-accent-text">
              {item.answer.cancelled
                ? "Dismissed"
                : [
                    ...item.answer.selected
                      .map((i) => item.question.options[i]?.label)
                      .filter(Boolean),
                    item.answer.free_text,
                  ]
                    .filter(Boolean)
                    .join(" · ") || "Answered"}
            </div>
          )}
        </div>
      );
  }
}

export function TranscriptView({
  session,
  showThinking = false,
  onLoadHistory,
  onBranchFrom,
  onBranchEdit,
  onReplyPermission,
  onExplainPermission,
  onAnswerQuestion,
  onOpenTasks,
}: {
  session: SessionViewState;
  showThinking?: boolean;
  onLoadHistory: () => void;
  onBranchFrom: (seq: number) => void;
  onBranchEdit: (seq: number, text: string) => void;
  onReplyPermission: (permissionId: string, decision: PermissionDecision, reason?: string) => void;
  onExplainPermission: (permissionId: string) => void;
  onAnswerQuestion: (questionId: string, answer: QuestionAnswer) => void;
  onOpenTasks: () => void;
}) {
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [autoFollow, setAutoFollow] = useState(true);
  const lastScrollTopRef = useRef(0);
  const prevFirstSeqRef = useRef<number | null>(null);
  const prevScrollHeightRef = useRef<number>(0);
  const prevSessionIdRef = useRef<string>(session.meta.id);

  const handleScroll = () => {
    const el = scrollRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (el.scrollTop < lastScrollTopRef.current - 2 && distanceFromBottom > 48) {
      setAutoFollow(false);
    } else if (distanceFromBottom <= 24) {
      setAutoFollow(true);
    }
    if (
      el.scrollTop < 120 &&
      session.hasMoreHistory &&
      !session.loadingHistory &&
      !session.syncing
    ) {
      onLoadHistory();
    }
    lastScrollTopRef.current = el.scrollTop;
  };

  useEffect(() => {
    setAutoFollow(true);
  }, [session.meta.id]);

  useLayoutEffect(() => {
    const el = scrollRef.current;
    const currentFirstSeq = session.transcript[0]?.seq ?? null;
    if (!el) return;
    if (prevSessionIdRef.current !== session.meta.id) {
      prevSessionIdRef.current = session.meta.id;
      prevFirstSeqRef.current = currentFirstSeq;
      prevScrollHeightRef.current = el.scrollHeight;
      return;
    }
    if (
      !autoFollow &&
      prevFirstSeqRef.current !== null &&
      currentFirstSeq !== null &&
      currentFirstSeq < prevFirstSeqRef.current
    ) {
      const delta = el.scrollHeight - prevScrollHeightRef.current;
      if (delta > 0) {
        el.scrollTop += delta;
        lastScrollTopRef.current = el.scrollTop;
      }
    }
    prevFirstSeqRef.current = currentFirstSeq;
    prevScrollHeightRef.current = el.scrollHeight;
  }, [autoFollow, session.meta.id, session.transcript]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el || !autoFollow) return;
    el.scrollTop = el.scrollHeight;
    lastScrollTopRef.current = el.scrollTop;
  }, [
    autoFollow,
    session.transcript.length,
    session.transcript[session.transcript.length - 1],
    session.pendingPermissions.length,
    session.pendingQuestions.length,
    session.turnActive,
  ]);

  const streamingReasoningSeq = findStreamingReasoningSeq(
    session.transcript,
    session.turnActive,
  );
  let turnCount = 0;

  return (
    <div className="relative flex min-h-0 flex-1 flex-col">
      <div
        ref={scrollRef}
        onScroll={handleScroll}
        onWheel={(e) => {
          if (e.deltaY < 0) setAutoFollow(false);
        }}
        className="flex-1 overflow-y-auto px-4 py-5 md:px-6"
      >
      <div className="transcript-stack mx-auto flex max-w-[780px] flex-col">
        {session.hasMoreHistory && (
          <div className="flex justify-center">
            <button
              type="button"
              disabled={session.loadingHistory}
              onClick={onLoadHistory}
              className="tap inline-flex h-6 items-center gap-1.5 rounded-sm border border-line2 bg-surface px-2.5 font-mono text-[11px] text-dim hover:border-faint hover:bg-hover hover:text-strong disabled:opacity-50"
            >
              <ArrowUp size={12} />
              {session.loadingHistory ? "Loading history…" : "Load older history"}
            </button>
          </div>
        )}

        {session.transcript.length === 0 && (
          session.syncing ? (
            <div className="my-12 flex items-center justify-center gap-2 font-mono text-[12px] text-dim">
              <PledBrailleSpinner size={12} className="shrink-0 text-dim" />
              <span>Loading session…</span>
            </div>
          ) : (
            <div className="my-12 rounded-md border border-line bg-surface px-6 py-10 text-center">
              <p className="m-0 text-[13.5px] font-semibold text-strong">Ready for your prompt</p>
              <p className="mt-1 font-mono text-[12px] break-words text-dim">{session.meta.cwd}</p>
            </div>
          )
        )}

        {session.transcript.map((item) => {
          if (item.kind === "user") turnCount += 1;
          return (
            <TranscriptRow
              key={`${item.agent}:${item.seq}`}
              item={item}
              turnNumber={turnCount}
              showThinking={showThinking}
              isStreamingReasoning={streamingReasoningSeq === item.seq}
              onBranchFrom={onBranchFrom}
              onBranchEdit={onBranchEdit}
              onOpenTasks={onOpenTasks}
            />
          );
        })}

        {session.pendingPermissions.map((perm) => (
          <PermissionCard
            key={perm.id}
            request={perm}
            explanation={session.explanations[perm.id]}
            onReply={onReplyPermission}
            onExplain={onExplainPermission}
          />
        ))}

        {session.pendingQuestions.map((q) => (
          <QuestionCard key={q.id} question={q} onAnswer={onAnswerQuestion} />
        ))}

        {session.providerWait && (
          <div className="min-w-0 rounded-md border border-line bg-surface px-3 py-2 font-mono text-[11.5px] break-words text-dim">
            Waiting on provider{session.providerWait.reason ? `: ${session.providerWait.reason}` : "…"}
          </div>
        )}

        {session.terminalError && (
          <div className="flex min-w-0 items-start gap-2 rounded-md border border-danger/40 bg-danger-soft px-3 py-2 text-[12px] text-danger">
            <WarningCircle size={15} className="mt-0.5 shrink-0" />
            <span className="min-w-0 flex-1 whitespace-pre-wrap break-words">{session.terminalError}</span>
          </div>
        )}

        {session.turnActive && streamingReasoningSeq === null && (
          <div className="flex items-center gap-2 px-1 font-mono text-[11.5px] text-dim">
            <PledBrailleSpinner size={12} className="shrink-0 text-dim" />
            <span>Working…</span>
          </div>
        )}
      </div>
      </div>
      {!autoFollow && session.transcript.length > 0 && (
        <button
          type="button"
          onClick={() => {
            setAutoFollow(true);
            const el = scrollRef.current;
            if (el) {
              el.scrollTop = el.scrollHeight;
              lastScrollTopRef.current = el.scrollTop;
            }
          }}
          className="absolute bottom-3 left-1/2 -translate-x-1/2 inline-flex h-7 items-center gap-1.5 whitespace-nowrap rounded-md bg-accent px-3 text-[11.5px] font-medium text-accent-ink hover:bg-strong"
        >
          <ArrowDown size={12} />
          <span>New output</span>
        </button>
      )}
    </div>
  );
}
