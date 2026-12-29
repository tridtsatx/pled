import { useState } from "react";
import {
  Check,
  CheckCircle,
  ListChecks,
  Robot,
  Stop,
  Terminal,
  WarningCircle,
  X,
} from "@phosphor-icons/react";
import { formatDuration } from "../protocol/ndjson";
import { isAgentActive, type AgentInfo, type Plan, type TaskInfo } from "../protocol/types";
import { PledBrailleSpinner } from "./PledBrailleSpinner";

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
  const now = Date.now();
  const elapsed = (task.ended_at_ms ?? now) - task.started_at_ms;
  const statusColor =
    task.status === "running"
      ? "text-accent-text"
      : task.status === "completed"
        ? "text-ok"
        : "text-danger";

  return (
    <div className="rounded-md border border-line bg-surface p-2.5">
      <div className="flex items-start gap-2">
        {task.status === "running" ? (
          <PledBrailleSpinner size={13} className="mt-0.5 shrink-0 text-dim" />
        ) : task.status === "completed" ? (
          <CheckCircle size={14} className="mt-0.5 shrink-0 text-ok" />
        ) : (
          <WarningCircle size={14} className="mt-0.5 shrink-0 text-danger" />
        )}
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <span className="truncate text-[12.5px] font-medium text-strong">{task.label}</span>
            <span className={`ml-auto font-mono text-[10px] uppercase ${statusColor}`}>
              {task.status}
            </span>
          </div>
          <div className="truncate font-mono text-[10.5px] text-dim">{task.command}</div>
          <div className="mt-1 flex flex-wrap items-center gap-2 font-mono text-[10.5px] text-faint">
            <span>{formatDuration(elapsed)}</span>
            {task.exit_code !== undefined && <span>exit {task.exit_code}</span>}
            {task.progress?.message && <span className="min-w-0 break-words">{task.progress.message}</span>}
          </div>
          {task.progress?.percent !== undefined && (
            <div className="mt-1.5 h-1 overflow-hidden rounded-xs bg-line2">
              <div
                className="h-full bg-accent"
                style={{ width: `${Math.min(100, Math.max(0, task.progress.percent))}%` }}
              />
            </div>
          )}
        </div>
      </div>

      <div className="mt-2 flex items-center gap-1.5">
        <button
          type="button"
          onClick={() => {
            const next = !expanded;
            setExpanded(next);
            if (next) onFetchOutput(task.id);
          }}
          className="h-6 rounded-sm border border-line2 px-2 text-[11px] text-fg hover:border-faint hover:bg-hover"
        >
          {expanded ? "Hide output" : "Output tail"}
        </button>
        {task.status === "running" && (
          <button
            type="button"
            onClick={() => onKill(task.id)}
            className="inline-flex h-6 items-center gap-1 rounded-sm border border-danger/40 bg-danger-soft px-2 text-[11px] text-danger"
          >
            <Stop size={10} weight="fill" />
            Kill
          </button>
        )}
        {task.status === "failed" && !task.acked && (
          <button
            type="button"
            onClick={() => onAck(task.id)}
            className="inline-flex h-6 items-center gap-1 rounded-sm border border-line2 px-2 text-[11px] text-fg hover:bg-hover"
          >
            <Check size={10} />
            Ack
          </button>
        )}
      </div>

      {expanded && (
        <div className="mt-2 overflow-hidden rounded-md border border-line bg-side">
          {output?.loading ? (
            <div className="p-2 font-mono text-[11px] text-dim">Loading output…</div>
          ) : output && output.lines.length > 0 ? (
            <pre className="m-0 max-h-56 overflow-auto p-2 font-mono text-[11px] leading-relaxed text-fg whitespace-pre-wrap break-words">
              {output.lines.join("\n")}
            </pre>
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
    <div className="rounded-md border border-line bg-surface p-2.5">
      <div className="flex items-center gap-2">
        <Robot size={14} className={active ? "text-cyan" : "text-dim"} />
        <span className="truncate text-[12.5px] font-medium text-strong">{agent.name}</span>
        <span className="ml-auto font-mono text-[10px] uppercase text-dim">{agent.status}</span>
      </div>
      {agent.activity && (
        <div className="mt-1 truncate font-mono text-[11px] text-fg">{agent.activity}</div>
      )}
      {agent.summary && (
        <div className="mt-1 line-clamp-2 break-words text-[11.5px] text-dim">{agent.summary}</div>
      )}
      <div className="mt-1.5 flex flex-wrap items-center gap-2 font-mono text-[10.5px] text-faint">
        <span>{formatDuration(elapsed)}</span>
        <span>
          {agent.tokens_in.toLocaleString()}↑ / {agent.tokens_out.toLocaleString()}↓
        </span>
        {active && agent.kind === "sub" && (
          <button
            type="button"
            onClick={() => onStop(agent.id)}
            className="ml-auto h-5 rounded-sm border border-danger/40 bg-danger-soft px-1.5 text-[10.5px] text-danger"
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
  taskOutputs: Record<string, { lines: string[]; totalLines: number; loading: boolean }>;
  onFetchTaskOutput: (taskId: string) => void;
  onKillTask: (taskId: string) => void;
  onAckTask: (taskId: string) => void;
  onStopAgent: (agentId: string) => void;
}) {
  if (!open) return null;
  const subagents = agents.filter((a) => a.kind === "sub");

  return (
    <>
      <div className="fixed inset-0 z-30 bg-[var(--scrim)] lg:hidden" onClick={onClose} aria-hidden="true" />
      <aside className="fixed inset-y-0 right-0 z-40 flex w-[340px] max-w-[92vw] flex-col border-l border-line bg-side lg:static">
        <div className="flex h-10 shrink-0 items-center justify-between border-b border-line px-3.5">
          <span className="text-[13px] font-semibold text-strong">Tasks &amp; Subagents</span>
          <button
            type="button"
            onClick={onClose}
            className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
            aria-label="Close drawer"
          >
            <X size={15} />
          </button>
        </div>

        <div className="flex-1 space-y-4 overflow-y-auto p-3">
          {plan.items.length > 0 && (
            <section className="space-y-1.5">
              <div className="flex items-center gap-1.5 text-[11px] font-medium text-dim">
                <ListChecks size={13} />
                <span>Plan ({plan.items.filter((i) => i.status === "done").length}/{plan.items.length})</span>
              </div>
              <div className="space-y-1 rounded-md border border-line bg-surface p-2">
                {plan.items.map((item) => (
                  <div key={item.id} className="flex items-start gap-2 text-[12px]">
                    <span
                      className={`mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full ${
                        item.status === "done"
                          ? "bg-ok"
                          : item.status === "active"
                            ? "bg-accent animate-pulse-dot"
                            : "bg-line2"
                      }`}
                    />
                    <span className={`min-w-0 break-words ${item.status === "done" ? "text-dim line-through" : "text-fg"}`}>
                      {item.content}
                    </span>
                  </div>
                ))}
              </div>
            </section>
          )}

          <section className="space-y-2">
            <div className="flex items-center gap-1.5 text-[11px] font-medium text-dim">
              <Terminal size={13} />
              <span>Background Tasks ({tasks.length})</span>
            </div>
            {tasks.length === 0 ? (
              <p className="m-0 text-[12px] text-dim">No background tasks.</p>
            ) : (
              tasks.map((t) => (
                <TaskRow
                  key={t.id}
                  task={t}
                  output={taskOutputs[t.id]}
                  onFetchOutput={onFetchTaskOutput}
                  onKill={onKillTask}
                  onAck={onAckTask}
                />
              ))
            )}
          </section>

          <section className="space-y-2">
            <div className="flex items-center gap-1.5 text-[11px] font-medium text-dim">
              <Robot size={13} />
              <span>Subagents ({subagents.length})</span>
            </div>
            {subagents.length === 0 ? (
              <p className="m-0 text-[12px] text-dim">No subagents spawned.</p>
            ) : (
              subagents.map((a) => <AgentRow key={a.id} agent={a} onStop={onStopAgent} />)
            )}
          </section>
        </div>
      </aside>
    </>
  );
}
