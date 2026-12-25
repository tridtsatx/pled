import type {
  AgentInfo,
  DaemonEvent,
  ExplainLevel,
  PermissionRequest,
  Plan,
  Question,
  SessionMeta,
  SessionSnapshot,
  TaskInfo,
  TranscriptItem,
  UsageTotals,
} from "../protocol/types";

export interface PermissionExplanation {
  text: string;
  level?: ExplainLevel;
}

export interface SessionViewState {
  meta: SessionMeta;
  agents: AgentInfo[];
  plan: Plan;
  tasks: TaskInfo[];
  usage: UsageTotals;
  transcript: TranscriptItem[];
  hasMoreHistory: boolean;
  loadingHistory: boolean;
  syncing?: boolean;
  pendingPermissions: PermissionRequest[];
  pendingQuestions: Question[];
  explanations: Record<string, PermissionExplanation>;
  turnActive: boolean;
  terminalError?: string;
  providerWait?: { reason?: string; retry_in_ms?: number };
  lastSeq: number;
}

export function snapshotToSessionState(snapshot: SessionSnapshot): SessionViewState {
  return {
    meta: snapshot.meta,
    agents: snapshot.agents,
    plan: snapshot.plan,
    tasks: snapshot.tasks,
    usage: snapshot.usage,
    transcript: snapshot.transcript,
    hasMoreHistory: snapshot.has_more_history,
    loadingHistory: false,
    syncing: false,
    pendingPermissions: snapshot.pending_permissions,
    pendingQuestions: snapshot.pending_questions ?? [],
    explanations: {},
    turnActive: snapshot.turn_active,
    terminalError: snapshot.terminal_error,
    lastSeq: snapshot.seq,
  };
}

function upsertById<T extends { id: string }>(list: T[], item: T): T[] {
  const idx = list.findIndex((x) => x.id === item.id);
  if (idx === -1) return [...list, item];
  const next = list.slice();
  next[idx] = item;
  return next;
}

function upsertTranscriptItem(list: TranscriptItem[], item: TranscriptItem): TranscriptItem[] {
  const idx = list.findIndex((x) => x.agent === item.agent && x.seq === item.seq);
  if (idx === -1) {
    const next = [...list, item];
    next.sort((a, b) => a.seq - b.seq);
    return next;
  }
  const next = list.slice();
  next[idx] = item;
  return next;
}

export function reconcileSessionSnapshot(
  cached: SessionViewState | null,
  snapshot: SessionSnapshot,
): SessionViewState {
  const fresh = snapshotToSessionState(snapshot);
  if (!cached || cached.meta.id !== snapshot.meta.id || cached.transcript.length === 0) {
    return fresh;
  }
  if (snapshot.transcript.length === 0) {
    return fresh;
  }
  const cachedMin = cached.transcript[0].seq;
  const cachedMax = cached.transcript[cached.transcript.length - 1].seq;
  const snapMin = snapshot.transcript[0].seq;
  const snapMax = snapshot.transcript[snapshot.transcript.length - 1].seq;
  if (snapMax < cachedMin || snapMin > cachedMax || snapMin <= cachedMin) {
    return fresh;
  }
  const byKey = new Map<string, TranscriptItem>();
  for (const item of cached.transcript) {
    byKey.set(`${item.agent}:${item.seq}`, item);
  }
  for (const item of snapshot.transcript) {
    byKey.set(`${item.agent}:${item.seq}`, item);
  }
  const merged = Array.from(byKey.values()).sort((a, b) => a.seq - b.seq);
  return {
    ...fresh,
    transcript: merged,
    hasMoreHistory: cached.hasMoreHistory,
  };
}

export function prependHistoryItems(
  state: SessionViewState,
  older: TranscriptItem[],
  hasMore: boolean,
): SessionViewState {
  const byKey = new Map<string, TranscriptItem>();
  for (const item of older) {
    byKey.set(`${item.agent}:${item.seq}`, item);
  }
  for (const item of state.transcript) {
    byKey.set(`${item.agent}:${item.seq}`, item);
  }
  const merged = Array.from(byKey.values()).sort((a, b) => a.seq - b.seq);
  return {
    ...state,
    transcript: merged,
    hasMoreHistory: hasMore,
    loadingHistory: false,
  };
}

export function applySessionEvent(
  state: SessionViewState,
  seq: number,
  event: DaemonEvent,
): SessionViewState {
  // Ignore replayed/stale events already covered by the current snapshot.
  if (seq > 0 && seq <= state.lastSeq) {
    return state;
  }
  const nextSeq = seq > state.lastSeq ? seq : state.lastSeq;
  const mainAgentId = state.agents.find((a) => a.kind === "main")?.id ?? "main";

  switch (event.type) {
    case "session_updated": {
      const { type: _t, ...meta } = event;
      return { ...state, meta, lastSeq: nextSeq };
    }
    case "turn_started": {
      const isMain = event.agent === mainAgentId;
      return {
        ...state,
        turnActive: isMain ? true : state.turnActive,
        terminalError: isMain ? undefined : state.terminalError,
        lastSeq: nextSeq,
      };
    }
    case "turn_ended": {
      const isMain = event.agent === mainAgentId;
      return {
        ...state,
        turnActive: isMain ? false : state.turnActive,
        providerWait: isMain ? undefined : state.providerWait,
        terminalError:
          isMain && event.stop.kind === "failed" ? event.stop.message : state.terminalError,
        lastSeq: nextSeq,
      };
    }
    case "item_added":
    case "item_updated": {
      const { type: _t, ...item } = event;
      return {
        ...state,
        transcript: upsertTranscriptItem(state.transcript, item as TranscriptItem),
        lastSeq: nextSeq,
      };
    }
    case "text_delta": {
      const idx = state.transcript.findIndex(
        (x) => x.agent === event.agent && x.seq === event.item_seq,
      );
      if (idx === -1) {
        const created: TranscriptItem = {
          seq: event.item_seq,
          agent: event.agent,
          ts_ms: Date.now(),
          kind: "assistant",
          text: event.text,
          complete: false,
        };
        return {
          ...state,
          transcript: upsertTranscriptItem(state.transcript, created),
          lastSeq: nextSeq,
        };
      }
      const existing = state.transcript[idx];
      if (existing.kind !== "assistant") return { ...state, lastSeq: nextSeq };
      const next = state.transcript.slice();
      next[idx] = { ...existing, text: existing.text + event.text };
      return { ...state, transcript: next, lastSeq: nextSeq };
    }
    case "reasoning_delta": {
      const idx = state.transcript.findIndex(
        (x) => x.agent === event.agent && x.seq === event.item_seq,
      );
      if (idx === -1) {
        const created: TranscriptItem = {
          seq: event.item_seq,
          agent: event.agent,
          ts_ms: Date.now(),
          kind: "reasoning",
          text: event.text,
          complete: false,
        };
        return {
          ...state,
          transcript: upsertTranscriptItem(state.transcript, created),
          lastSeq: nextSeq,
        };
      }
      const existing = state.transcript[idx];
      if (existing.kind !== "reasoning") return { ...state, lastSeq: nextSeq };
      const next = state.transcript.slice();
      next[idx] = { ...existing, text: existing.text + event.text };
      return { ...state, transcript: next, lastSeq: nextSeq };
    }
    case "tool_output": {
      const idx = state.transcript.findIndex(
        (x) => x.agent === event.agent && x.seq === event.item_seq,
      );
      if (idx === -1) return { ...state, lastSeq: nextSeq };
      const existing = state.transcript[idx];
      if (existing.kind !== "tool_call") return { ...state, lastSeq: nextSeq };
      const next = state.transcript.slice();
      next[idx] = { ...existing, preview: existing.preview + event.text };
      return { ...state, transcript: next, lastSeq: nextSeq };
    }
    case "permission_requested": {
      const { type: _t, ...req } = event;
      return {
        ...state,
        pendingPermissions: upsertById(state.pendingPermissions, req),
        lastSeq: nextSeq,
      };
    }
    case "permission_resolved": {
      return {
        ...state,
        pendingPermissions: state.pendingPermissions.filter((p) => p.id !== event.permission),
        lastSeq: nextSeq,
      };
    }
    case "permission_explained": {
      return {
        ...state,
        explanations: {
          ...state.explanations,
          [event.permission]: { text: event.text, level: event.level },
        },
        lastSeq: nextSeq,
      };
    }
    case "question_asked": {
      const { type: _t, ...question } = event;
      return {
        ...state,
        pendingQuestions: upsertById(state.pendingQuestions, question),
        lastSeq: nextSeq,
      };
    }
    case "question_resolved": {
      const nextTranscript = state.transcript.map((item) =>
        item.kind === "question" && item.question.id === event.question
          ? { ...item, answer: event.answer }
          : item,
      );
      return {
        ...state,
        pendingQuestions: state.pendingQuestions.filter((q) => q.id !== event.question),
        transcript: nextTranscript,
        lastSeq: nextSeq,
      };
    }
    case "plan_updated": {
      const { type: _t, ...plan } = event;
      return { ...state, plan, lastSeq: nextSeq };
    }
    case "agent_added":
    case "agent_updated": {
      const { type: _t, ...agent } = event;
      return { ...state, agents: upsertById(state.agents, agent), lastSeq: nextSeq };
    }
    case "task_added":
    case "task_updated": {
      const { type: _t, ...task } = event;
      return { ...state, tasks: upsertById(state.tasks, task), lastSeq: nextSeq };
    }
    case "usage_updated": {
      const { type: _t, ...usage } = event;
      return { ...state, usage, lastSeq: nextSeq };
    }
    case "context_cleared": {
      return {
        ...state,
        transcript: [],
        plan: { version: 0, items: [] },
        agents: state.agents.filter((a) => a.kind === "main"),
        tasks: state.tasks.filter((t) => t.status === "running"),
        hasMoreHistory: false,
        pendingPermissions: [],
        pendingQuestions: [],
        lastSeq: nextSeq,
      };
    }
    case "provider_wait": {
      if (event.agent !== mainAgentId) return { ...state, lastSeq: nextSeq };
      return {
        ...state,
        providerWait: event.wait,
        lastSeq: nextSeq,
      };
    }
    default:
      return { ...state, lastSeq: nextSeq };
  }
}
