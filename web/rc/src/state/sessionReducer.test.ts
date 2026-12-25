import { describe, expect, it } from "vitest";
import type { SessionSnapshot } from "../protocol/types";
import {
  applySessionEvent,
  prependHistoryItems,
  reconcileSessionSnapshot,
  snapshotToSessionState,
} from "./sessionReducer";

const baseSnapshot: SessionSnapshot = {
  meta: {
    id: "ses_1",
    cwd: "/work/repo",
    created_at_ms: 1,
    updated_at_ms: 1,
    model: { provider: "anthropic", model: "claude-opus" },
    effort: "medium",
    mode: "build",
  },
  agents: [
    {
      id: "main",
      name: "main",
      kind: "main",
      status: "idle",
      started_at_ms: 1,
      tokens_in: 0,
      tokens_out: 0,
      model: { provider: "anthropic", model: "claude-opus" },
      effort: "medium",
    },
  ],
  plan: { version: 0, items: [] },
  tasks: [],
  usage: {
    input: 0,
    output: 0,
    reasoning: 0,
    cache_read: 0,
    cache_write: 0,
    turns: 0,
    warm_pings: 0,
    context_tokens: 0,
    started_at_ms: 0,
    last_activity_ms: 0,
  },
  transcript: [],
  has_more_history: true,
  pending_permissions: [],
  pending_questions: [],
  turn_active: false,
  seq: 10,
};

describe("sessionReducer", () => {
  it("drops stale events at or below snapshot seq", () => {
    const state = snapshotToSessionState(baseSnapshot);
    const next = applySessionEvent(state, 10, {
      type: "turn_started",
      agent: "main",
      turn: "t_old",
    });
    expect(next.turnActive).toBe(false);
    expect(next.lastSeq).toBe(10);
  });

  it("accumulates streaming text_delta and reasoning_delta and resolves permissions", () => {
    let state = snapshotToSessionState(baseSnapshot);
    state = applySessionEvent(state, 11, {
      type: "text_delta",
      agent: "main",
      item_seq: 5,
      text: "Hello ",
    });
    state = applySessionEvent(state, 12, {
      type: "text_delta",
      agent: "main",
      item_seq: 5,
      text: "world",
    });
    expect(state.transcript[0]).toMatchObject({ kind: "assistant", text: "Hello world" });

    state = applySessionEvent(state, 13, {
      type: "permission_requested",
      id: "p_1",
      asking_agent: "main",
      agent_name: "main",
      call_id: "c_1",
      tool: "bash",
      title: "Bash: ls",
      detail: "ls -la",
      created_at_ms: 100,
    });
    expect(state.pendingPermissions).toHaveLength(1);

    state = applySessionEvent(state, 14, {
      type: "permission_resolved",
      permission: "p_1",
      decision: "allow_once",
    });
    expect(state.pendingPermissions).toHaveLength(0);
  });

  it("deduplicates prepended history items sorted by seq", () => {
    let state = snapshotToSessionState({
      ...baseSnapshot,
      transcript: [{ seq: 2, agent: "main", ts_ms: 2, kind: "user", text: "second" }],
    });
    state = prependHistoryItems(
      state,
      [
        { seq: 1, agent: "main", ts_ms: 1, kind: "user", text: "first" },
        { seq: 2, agent: "main", ts_ms: 2, kind: "user", text: "second" },
      ],
      false,
    );
    expect(state.transcript.map((i) => i.seq)).toEqual([1, 2]);
    expect(state.hasMoreHistory).toBe(false);
  });

  it("reconciles cached transcripts with contiguous deltas, supersets, gaps, and clears", () => {
    const cached = snapshotToSessionState({
      ...baseSnapshot,
      has_more_history: false,
      transcript: [
        { seq: 1, agent: "main", ts_ms: 1, kind: "user", text: "one" },
        { seq: 2, agent: "main", ts_ms: 2, kind: "assistant", text: "two", complete: true },
        { seq: 3, agent: "main", ts_ms: 3, kind: "assistant", text: "old3", complete: false },
      ],
    });

    // Contiguous overlapping delta merges cleanly and keeps cached hasMoreHistory=false.
    const delta = reconcileSessionSnapshot(cached, {
      ...baseSnapshot,
      has_more_history: true,
      transcript: [
        { seq: 3, agent: "main", ts_ms: 3, kind: "assistant", text: "new3", complete: true },
        { seq: 4, agent: "main", ts_ms: 4, kind: "assistant", text: "four", complete: true },
      ],
    });
    expect(delta.transcript.map((i) => i.seq)).toEqual([1, 2, 3, 4]);
    expect(delta.transcript[2]).toMatchObject({ text: "new3", complete: true });
    expect(delta.hasMoreHistory).toBe(false);
    expect(delta.syncing).toBe(false);

    // Gap beyond cachedMax replaces cache.
    const gap = reconcileSessionSnapshot(cached, {
      ...baseSnapshot,
      has_more_history: true,
      transcript: [{ seq: 20, agent: "main", ts_ms: 20, kind: "user", text: "later" }],
    });
    expect(gap.transcript.map((i) => i.seq)).toEqual([20]);
    expect(gap.hasMoreHistory).toBe(true);

    // Empty snapshot clears cache (/clear).
    const cleared = reconcileSessionSnapshot(cached, {
      ...baseSnapshot,
      has_more_history: false,
      transcript: [],
    });
    expect(cleared.transcript).toEqual([]);
    expect(cleared.hasMoreHistory).toBe(false);
  });
});
