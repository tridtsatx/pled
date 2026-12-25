import { beforeEach, describe, expect, it } from "vitest";
import type { SessionMeta, TranscriptItem } from "../protocol/types";
import {
  clearCachedSessionsForHost,
  loadCachedSession,
  MAX_CACHED_ITEMS_PER_SESSION,
  MAX_CACHED_SESSIONS,
  removeCachedSession,
  saveCachedSession,
} from "./sessionCache";

const sampleMeta = (id: string): SessionMeta => ({
  id,
  cwd: "/work/repo",
  created_at_ms: 1,
  updated_at_ms: 2,
  model: { provider: "openai", model: "gpt-5" },
  effort: "medium",
  mode: "build",
});

const item = (seq: number): TranscriptItem => ({
  seq,
  agent: "main",
  ts_ms: seq * 10,
  kind: "user",
  text: `msg-${seq}`,
});

describe("sessionCache", () => {
  beforeEach(() => {
    const map = new Map<string, string>();
    Object.defineProperty(globalThis, "localStorage", {
      configurable: true,
      value: {
        getItem: (k: string) => map.get(k) ?? null,
        setItem: (k: string, v: string) => {
          map.set(k, v);
        },
        removeItem: (k: string) => {
          map.delete(k);
        },
        clear: () => map.clear(),
      },
    });
  });

  it("caps cached items to the latest tail and preserves hasMoreHistory", () => {
    const many = Array.from({ length: MAX_CACHED_ITEMS_PER_SESSION + 15 }, (_, idx) => item(idx + 1));
    saveCachedSession({
      hostId: "h1",
      sessionId: "s1",
      savedAtMs: 100,
      hasMoreHistory: false,
      meta: sampleMeta("s1"),
      transcript: many,
    });
    const loaded = loadCachedSession("h1", "s1");
    expect(loaded).not.toBeNull();
    expect(loaded!.transcript).toHaveLength(MAX_CACHED_ITEMS_PER_SESSION);
    expect(loaded!.transcript[0].seq).toBe(16);
    expect(loaded!.hasMoreHistory).toBe(true);
  });

  it("evicts oldest entries past MAX_CACHED_SESSIONS and supports host clearing", () => {
    for (let i = 1; i <= MAX_CACHED_SESSIONS + 3; i++) {
      saveCachedSession({
        hostId: i % 2 === 0 ? "h2" : "h1",
        sessionId: `s_${i}`,
        savedAtMs: i,
        hasMoreHistory: false,
        meta: sampleMeta(`s_${i}`),
        transcript: [item(1)],
      });
    }
    expect(loadCachedSession("h1", "s_1")).toBeNull();
    expect(loadCachedSession("h2", `s_${MAX_CACHED_SESSIONS + 2}`)).not.toBeNull();

    removeCachedSession("h1", `s_${MAX_CACHED_SESSIONS + 3}`);
    expect(loadCachedSession("h1", `s_${MAX_CACHED_SESSIONS + 3}`)).toBeNull();

    clearCachedSessionsForHost("h2");
    expect(loadCachedSession("h2", `s_${MAX_CACHED_SESSIONS + 2}`)).toBeNull();
  });
});
