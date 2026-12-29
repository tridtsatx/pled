import { describe, expect, it } from "vitest";
import type { TranscriptItem } from "../protocol/types";
import { findStreamingReasoningSeq } from "./TranscriptView";

function reasoning(seq: number, complete: boolean, text = "thinking"): TranscriptItem {
  return { seq, agent: "main", ts_ms: seq, kind: "reasoning", text, complete };
}

function user(seq: number, text = "send now"): TranscriptItem {
  return { seq, agent: "main", ts_ms: seq, kind: "user", text };
}

function notice(seq: number, text = "info"): TranscriptItem {
  return { seq, agent: "main", ts_ms: seq, kind: "notice", level: "info", text };
}

function assistant(seq: number, complete = false): TranscriptItem {
  return { seq, agent: "main", ts_ms: seq, kind: "assistant", text: "hi", complete };
}

function toolCall(seq: number): TranscriptItem {
  return {
    seq,
    agent: "main",
    ts_ms: seq,
    kind: "tool_call",
    call_id: `call_${seq}`,
    name: "bash",
    title: "Bash",
    status: "running",
    preview: "",
  };
}

describe("findStreamingReasoningSeq", () => {
  it("returns the tail incomplete non-blank reasoning item while active", () => {
    expect(findStreamingReasoningSeq([reasoning(1, false)], true)).toBe(1);
    expect(findStreamingReasoningSeq([reasoning(1, false, "   ")], true)).toBeNull();
    expect(findStreamingReasoningSeq([reasoning(1, true)], true)).toBeNull();
  });

  it("keeps streaming reasoning active across trailing notices", () => {
    expect(findStreamingReasoningSeq([reasoning(1, false), notice(2)], true)).toBe(1);
  });

  it("returns null when superseded by user, assistant, or tool_call rows", () => {
    expect(findStreamingReasoningSeq([reasoning(1, false), user(2)], true)).toBeNull();
    expect(findStreamingReasoningSeq([reasoning(1, false), assistant(2)], true)).toBeNull();
    expect(findStreamingReasoningSeq([reasoning(1, false), toolCall(2)], true)).toBeNull();
  });

  it("returns null when the turn is inactive", () => {
    expect(findStreamingReasoningSeq([reasoning(1, false)], false)).toBeNull();
  });
});
