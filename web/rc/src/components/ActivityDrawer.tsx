import { useEffect, useState, type ReactNode } from "react";
import {
  AlertTriangleIcon,
  CheckCircleIcon,
  CheckIcon,
  ChevronIcon,
  CircleIcon,
  StopIcon,
  XIcon,
} from "./PledIcons";
import { DiffView, looksLikeUnifiedDiff } from "./DiffView";
import { describeUsage, formatTokens } from "../protocol/format";
import { formatDuration } from "../protocol/ndjson";
import {
  isAgentActive,
  type AgentInfo,
  type Plan,
  type TaskInfo,
  type UsageTotals,
} from "../protocol/types";
import { PledBrailleSpinner } from "./PledBrailleSpinner";

function Card({
  title,
  count,
  defaultOpen = true,
  children,
}: {
  title: string;
  count?: string;
  defaultOpen?: boolean;
  children: ReactNode;
}) {
  const [open, setOpen] = useState(defaultOpen);
  return (
    <section className="overflow-hidden rounded-md border border-line bg-surface">
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        className="flex h-8 w-full items-center gap-1.5 px-2.5 text-left hover:bg-hover"
      >
        <ChevronIcon open={open} size={11} className="shrink-0 text-faint" />
        <span className="text-[12px] font-medium text-strong">{title}</span>
        {count && (
          <span className="ml-auto font-mono text-[11px] text-faint tabular-nums">{count}</span>
        )}
      </button>
      {open && <div className="border-t border-line p-2.5">{children}</div>}
    </section>
  );
}

function TaskRow({
  task,
  output,
  onFetchOutput,
  onKill,
  onAck,
}: {
  task: TaskInfo;
  output?: { lines: string[]; totalLines: number; loading: boolean };
  onFetchOutput: (id: string) => void;
  onKill: (id: string) => void;
  onAck: (id: string) => void;
}) {
  const [expanded, setExpanded] = useState(false);
  const elapsed = (task.ended_at_ms ?? Date.now()) - task.started_at_ms;
  const statusColor =
    task.status === "running"
      ? "text-accent-text"
      : task.status === "completed"
        ? "text-ok"
        : "text-danger";

  return (
    <div className="space-y-1.5 border-b border-line py-2 first:pt-0 last:border-b-0 last:pb-0">
      <div className="flex items-start gap-2">
        {task.status === "running" ? (
          <PledBrailleSpinner size={12} className="mt-0.5 shrink-0 text-dim" />
        ) : task.status === "completed" ? (
          <CheckCircleIcon size={13} className="mt-0.5 shrink-0 text-ok" />
        ) : (
          <AlertTriangleIcon size={13} className="mt-0.5 shrink-0 text-danger" />
        )}
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-[12px] font-medium text-strong">{task.label}</span>
            <span className={`ml-auto font-mono text-[10px] uppercase ${statusColor}`}>
              {task.status}
            </span>
          </div>
          <div className="truncate font-mono text-[10.5px] text-dim">{task.command}</div>
          <div className="mt-0.5 flex flex-wrap items-center gap-2 font-mono text-[10.5px] text-faint tabular-nums">
            <span>{formatDuration(elapsed)}</span>
            {task.exit_code !== undefined && <span>exit {task.exit_code}</span>}
            {task.progress?.message && (
              <span className="min-w-0 break-words">{task.progress.message}</span>
            )}
          </div>
          {task.progress?.percent !== undefined && (
            <div className="mt-1 h-1 overflow-hidden rounded-xs bg-line2">
              <div
                className="h-full bg-strong/65"
                style={{ width: `${Math.min(100, Math.max(0, task.progress.percent))}%` }}
              />
            </div>
          )}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-1.5 pl-5">
        <button
          type="button"
          onClick={() => {
            const next = !expanded;
            setExpanded(next);
            if (next) onFetchOutput(task.id);
          }}
          className="tap h-6 rounded-sm border border-line2 px-2 text-[11px] text-fg hover:border-faint hover:bg-hover"
        >
          {expanded ? "Hide" : "Output"}
        </button>
        {task.status === "running" && (
          <button
            type="button"
            onClick={() => onKill(task.id)}
            className="tap inline-flex h-6 items-center gap-1 rounded-sm border border-danger/40 bg-danger-soft px-2 text-[11px] text-danger"
          >
            <StopIcon size={10} />
            Kill
          </button>
        )}
        {task.status === "failed" && !task.acked && (
          <button
            type="button"
            onClick={() => onAck(task.id)}
            className="tap inline-flex h-6 items-center gap-1 rounded-sm border border-line2 px-2 text-[11px] text-fg hover:bg-hover"
          >
            <CheckIcon size={10} />
            Ack
          </button>
        )}
      </div>

      {expanded && (
        <div className="mt-1 max-w-full overflow-hidden rounded-sm border border-line bg-side">
          {output?.loading ? (
            <div className="p-2 font-mono text-[11px] text-dim">Loading output…</div>
          ) : output && output.lines.length > 0 ? (
            (() => {
              const joined = output.lines.join("\n");
              return looksLikeUnifiedDiff(joined) ? (
                <div className="max-h-48 max-w-full overflow-y-auto">
                  <DiffView text={joined} />
                </div>
              ) : (
                <pre className="m-0 max-h-48 max-w-full overflow-auto p-2 font-mono text-[10.5px] leading-relaxed text-fg whitespace-pre-wrap break-words">
                  {joined}
                </pre>
              );
            })()
          ) : (
            <div className="p-2 font-mono text-[11px] text-dim">No output yet.</div>
          )}
        </div>
      )}
    </div>
  );
}

function AgentRow({ agent, onStop }: { agent: AgentInfo; onStop: (id: string) => void }) {
  const active = isAgentActive(agent.status);
  const elapsed = (agent.finished_at_ms ?? Date.now()) - agent.started_at_ms;
  return (
    <div className="space-y-1 border-b border-line py-2 first:pt-0 last:border-b-0 last:pb-0">
      <div className="flex items-center gap-2">
        {active ? (
          <PledBrailleSpinner size={11} className="shrink-0 text-accent-text" />
        ) : (
          <CircleIcon size={11} className="shrink-0 text-faint" />
        )}
        <span className="truncate text-[12px] font-medium text-strong">{agent.name}</span>
        <span className="ml-auto font-mono text-[10px] uppercase text-faint">{agent.status}</span>
      </div>
      {agent.activity && (
        <div className="truncate pl-5 font-mono text-[10.5px] text-fg">{agent.activity}</div>
      )}
      {agent.summary && (
        <div className="line-clamp-2 pl-5 break-words text-[11px] text-dim">{agent.summary}</div>
      )}
      <div className="flex flex-wrap items-center gap-2 pl-5 font-mono text-[10.5px] text-faint tabular-nums">
        <span>{formatDuration(elapsed)}</span>
        <span>
          {formatTokens(agent.tokens_in)}↑ / {formatTokens(agent.tokens_out)}↓
        </span>
        {active && agent.kind === "sub" && (
          <button
            type="button"
            onClick={() => onStop(agent.id)}
            className="tap ml-auto h-5 rounded-sm border border-danger/40 bg-danger-soft px-1.5 text-[10px] text-danger"
          >
            Stop
          </button>
        )}
      </div>
    </div>
  );
}

export function ActivityDrawer({
  open,
  onClose,
  tasks,
  agents,
  plan,
  usage,
  turnActive,
  taskOutputs,
  onFetchTaskOutput,
  onKillTask,
  onAckTask,
  onStopAgent,
}: {
  open: boolean;
  onClose: () => void;
  tasks: TaskInfo[];
  agents: AgentInfo[];
  plan: Plan;
  usage: UsageTotals;
  turnActive: boolean;
  taskOutputs: Record<string, { lines: string[]; totalLines: number; loading: boolean }>;
  onFetchTaskOutput: (taskId: string) => void;
  onKillTask: (taskId: string) => void;
  onAckTask: (taskId: string) => void;
  onStopAgent: (agentId: string) => void;
}) {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        e.stopImmediatePropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [open, onClose]);

  if (!open) return null;

  const subagents = agents.filter((a) => a.kind === "sub");
  const summary = describeUsage(usage);
  const hasContext = usage.context_tokens > 0 || usage.turns > 0 || turnActive;
  const hasPlan = plan.items.length > 0;
  const hasAgents = subagents.length > 0;
  const hasTasks = tasks.length > 0;
  const allEmpty = !hasContext && !hasPlan && !hasAgents && !hasTasks;
  const barColor =
    summary.pct >= 90 ? "bg-danger" : summary.pct >= 75 ? "bg-warn" : "bg-strong/65";

  return (
    <>
      <div
        className="fixed inset-0 z-30 bg-[var(--scrim)] lg:hidden"
        onClick={onClose}
        aria-hidden="true"
      />
      <aside className="drawer-slide fixed inset-y-0 right-0 z-40 flex w-[300px] max-w-[88vw] flex-col border-l border-line bg-side pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pb-[env(safe-area-inset-bottom)] lg:static lg:w-[280px] lg:max-w-none lg:pt-0 lg:pr-0 lg:pb-0">
        <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3">
          <span className="text-[12px] font-semibold text-strong">Activity</span>
          <button
            type="button"
            onClick={onClose}
            className="tap flex h-7 w-7 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong lg:hidden"
            aria-label="Close activity panel"
          >
            <XIcon size={15} />
          </button>
        </div>

        <div className="flex-1 space-y-2.5 overflow-y-auto p-2.5">
          {allEmpty ? (
            <p className="m-0 px-1 py-4 text-center text-[12px] text-faint">
              No active context, plan, agents, or tasks.
            </p>
          ) : (
            <>
              {hasContext && (
                <Card title="Context" count={summary.contextLabel}>
                  <div className="h-[6px] w-full overflow-hidden rounded-xs bg-line2">
                    <div
                      className={`h-full transition-[width] duration-200 motion-reduce:transition-none ${barColor}`}
                      style={{ width: `${summary.pct}%` }}
                    />
                  </div>
                  <div className="mt-2 flex items-center justify-between font-mono text-[11px] tabular-nums">
                    <span className="text-dim">
                      {summary.cachePct !== null ? `cache ${summary.cachePct}%` : "no cache yet"}
                    </span>
                    {summary.costLabel && (
                      <span
                        className={
                          summary.costTone === "billed"
                            ? "text-fg"
                            : summary.costTone === "estimated"
                              ? "text-dim"
                              : "text-faint"
                        }
                      >
                        {summary.costLabel}
                      </span>
                    )}
                  </div>
                </Card>
              )}

              {hasPlan && (
                <Card
                  title="Plan"
                  count={`${plan.items.filter((i) => i.status === "done").length}/${plan.items.length}`}
                >
                  <div className="space-y-1.5">
                    {plan.items.map((item) => (
                      <div key={item.id} className="flex items-start gap-2 text-[12px]">
                        {item.status === "done" ? (
                          <CheckIcon size={13} className="mt-0.5 shrink-0 text-ok" />
                        ) : item.status === "cancelled" ? (
                          <XIcon size={13} className="mt-0.5 shrink-0 text-faint" />
                        ) : (
                          <CircleIcon
                            size={12}
                            strokePx={item.status === "active" ? 2 : 1.4}
                            className={`mt-0.5 shrink-0 ${
                              item.status === "active" ? "text-strong" : "text-faint"
                            }`}
                          />
                        )}
                        <span
                          className={`min-w-0 flex-1 break-words ${
                            item.status === "done" || item.status === "cancelled"
                              ? "text-dim"
                              : "text-fg"
                          }`}
                        >
                          {item.content}
                        </span>
                        {item.progress !== undefined && item.status === "active" && (
                          <span className="shrink-0 font-mono text-[10.5px] text-faint tabular-nums">
                            {Math.round(Math.min(100, Math.max(0, item.progress)))}%
                          </span>
                        )}
                      </div>
                    ))}
                  </div>
                </Card>
              )}

              {hasAgents && (
                <Card title="Agents" count={String(subagents.length)}>
                  {subagents.map((a) => (
                    <AgentRow key={a.id} agent={a} onStop={onStopAgent} />
                  ))}
                </Card>
              )}

              {hasTasks && (
                <Card title="Background" count={String(tasks.length)}>
                  {tasks.map((t) => (
                    <TaskRow
                      key={t.id}
                      task={t}
                      output={taskOutputs[t.id]}
                      onFetchOutput={onFetchTaskOutput}
                      onKill={onKillTask}
                      onAck={onAckTask}
                    />
                  ))}
                </Card>
              )}
            </>
          )}
        </div>
      </aside>
    </>
  );
}
