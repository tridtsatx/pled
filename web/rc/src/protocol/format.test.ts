import { describe, expect, it } from "vitest";
import { cwdBasename, describeUsage, formatRelativeAge, formatTokens, formatUsd } from "./format";
import type { UsageTotals } from "./types";

function usage(overrides: Partial<UsageTotals> = {}): UsageTotals {
  return {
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
    ...overrides,
  };
}

describe("formatTokens", () => {
  it("formats compact token counts and rounds 999.6K up to 1M", () => {
    expect(formatTokens(0)).toBe("0");
    expect(formatTokens(-5)).toBe("0");
    expect(formatTokens(Number.NaN)).toBe("0");
    expect(formatTokens(842)).toBe("842");
    expect(formatTokens(5400)).toBe("5.4K");
    expect(formatTokens(200_000)).toBe("200K");
    expect(formatTokens(999_600)).toBe("1M");
    expect(formatTokens(1_000_000)).toBe("1M");
    expect(formatTokens(12_300_000)).toBe("12M");
  });
});

describe("formatUsd", () => {
  it("formats small and normal USD values safely", () => {
    expect(formatUsd(0)).toBe("$0.00");
    expect(formatUsd(Number.POSITIVE_INFINITY)).toBe("$0.00");
    expect(formatUsd(0.0042)).toBe("$0.0042");
    expect(formatUsd(0.42)).toBe("$0.42");
  });
});

describe("describeUsage", () => {
  it("computes cache hit percent without double-counting input", () => {
    const res = describeUsage(
      usage({
        input: 100_000,
        cache_read: 97_000,
        cache_write: 3_000,
        context_tokens: 5_400,
        context_window: 1_000_000,
      }),
    );
    expect(res.cachePct).toBe(97);
    expect(res.contextLabel).toBe("5.4K / 1M");
    expect(res.pct).toBeCloseTo(0.54);
  });

  it("handles billed, estimated, mixed, unpriced, and non-finite costs", () => {
    expect(describeUsage(usage({ cost_usd: 0.42, turns: 1 }))).toMatchObject({
      costLabel: "$0.42",
      costTone: "billed",
    });
    expect(describeUsage(usage({ cost_usd: 0.42, unpriced_requests: 1, turns: 2 }))).toMatchObject({
      costLabel: "? + $0.42",
      costTone: "billed",
    });
    expect(
      describeUsage(usage({ cost_usd: 0.42, estimated_api_cost_usd: 0.18, turns: 2 })),
    ).toMatchObject({
      costLabel: "~$0.60 API",
      costTone: "estimated",
    });
    expect(
      describeUsage(
        usage({ cost_usd: 0.42, estimated_api_cost_usd: 0.18, unpriced_requests: 1, turns: 3 }),
      ),
    ).toMatchObject({
      costLabel: "? + ~$0.60 API",
      costTone: "estimated",
    });
    expect(describeUsage(usage({ unpriced_requests: 2, turns: 2 }))).toMatchObject({
      costLabel: "unpriced",
      costTone: "unpriced",
    });
    expect(describeUsage(usage({ cost_usd: Number.NaN, turns: 1 }))).toMatchObject({
      costLabel: "unpriced",
      costTone: "unpriced",
    });
    expect(describeUsage(usage({ cost_usd: 0 }))).toMatchObject({
      costLabel: "$0.00",
      costTone: "billed",
    });
  });
});

describe("formatRelativeAge", () => {
  const now = 1_700_000_000_000;
  it("guards zero and non-finite timestamps and formats relative units", () => {
    expect(formatRelativeAge(0, now)).toBe("");
    expect(formatRelativeAge(-10, now)).toBe("");
    expect(formatRelativeAge(Number.NaN, now)).toBe("");
    expect(formatRelativeAge(now - 3_000, now)).toBe("now");
    expect(formatRelativeAge(now - 25_000, now)).toBe("25s");
    expect(formatRelativeAge(now - 180_000, now)).toBe("3m");
    expect(formatRelativeAge(now - 7_200_000, now)).toBe("2h");
    expect(formatRelativeAge(now - 4 * 86_400_000, now)).toBe("4d");
  });
});

describe("cwdBasename", () => {
  it("handles POSIX and Windows paths with trailing slashes", () => {
    expect(cwdBasename("/home/user/codeapp/")).toBe("codeapp");
    expect(cwdBasename("C:\\work\\pled\\")).toBe("pled");
    expect(cwdBasename("/")).toBe("/");
  });
});
