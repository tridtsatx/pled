import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import {
  applyRevealSession,
  applySetAllSpoilers,
  applySpoilerSession,
  applyToggleSpoiler,
  DEFAULT_SESSION_SPOILER_STATE,
  isSessionSpoilered,
  parseSessionSpoilerState,
  summarizeSpoilers,
} from "./useSessionSpoilers";
import {
  forEachSpoilerParticle,
  MAX_SPOILER_PARTICLES,
  spoilerSeed,
  SpoilerText,
  spoilerWidthPx,
} from "../components/SpoilerText";

describe("useSessionSpoilers state helpers", () => {
  it("parses valid JSON and safely ignores malformed payloads", () => {
    expect(parseSessionSpoilerState(null)).toEqual(DEFAULT_SESSION_SPOILER_STATE);
    expect(parseSessionSpoilerState("{bad")).toEqual(DEFAULT_SESSION_SPOILER_STATE);
    expect(
      parseSessionSpoilerState(
        JSON.stringify({ all: true, ids: ["a", "a", ""], revealedIds: ["b"] }),
      ),
    ).toEqual({
      all: true,
      ids: ["a"],
      revealedIds: ["b"],
    });
  });

  it("handles individual spoiler/reveal and global hide-all overrides", () => {
    let state = DEFAULT_SESSION_SPOILER_STATE;
    expect(isSessionSpoilered(state, "s1")).toBe(false);

    state = applyToggleSpoiler(state, "s1");
    expect(isSessionSpoilered(state, "s1")).toBe(true);
    expect(isSessionSpoilered(state, "s2")).toBe(false);
    expect(summarizeSpoilers(state, ["s1", "s2"])).toEqual({
      anySpoilered: true,
      allSpoilered: false,
    });

    state = applySetAllSpoilers(true);
    expect(isSessionSpoilered(state, "s1")).toBe(true);
    expect(isSessionSpoilered(state, "s2")).toBe(true);

    state = applyRevealSession(state, "s1");
    expect(isSessionSpoilered(state, "s1")).toBe(false);
    expect(isSessionSpoilered(state, "s2")).toBe(true);
    expect(summarizeSpoilers(state, ["s1", "s2"])).toEqual({
      anySpoilered: true,
      allSpoilered: false,
    });

    state = applySpoilerSession(state, "s1");
    expect(isSessionSpoilered(state, "s1")).toBe(true);
    expect(summarizeSpoilers(state, ["s1", "s2"])).toEqual({
      anySpoilered: true,
      allSpoilered: true,
    });
  });
});

describe("SpoilerText deterministic particle math", () => {
  it("computes stable FNV-1a 64-bit seed and clamped width", () => {
    expect(spoilerSeed("")).toBe(0xcbf29ce484222325n);
    expect(spoilerSeed("abc")).toBe(0xe71fa2190541574bn);
    const seed = spoilerSeed("session-42");
    const wShort = spoilerWidthPx(2, seed);
    const wLong = spoilerWidthPx(80, seed);
    expect(wShort).toBeGreaterThanOrEqual(52);
    expect(wLong).toBeLessThanOrEqual(184);
    expect(wLong).toBeGreaterThan(wShort);
    expect(wLong).toBeCloseTo(26 * 6.8 + (Number(seed % 13n) - 6), 5);
  });

  it("emits bounded particles capped at MAX_SPOILER_PARTICLES", () => {
    const seed = spoilerSeed("session-alpha");
    const first: Array<{ x: number; y: number; alpha: number }> = [];
    const second: Array<{ x: number; y: number; alpha: number }> = [];
    forEachSpoilerParticle(seed, 160, 14, 0.25, 0, (p) => first.push(p));
    forEachSpoilerParticle(seed, 160, 14, 0.25, 0, (p) => second.push(p));
    expect(first.length).toBeGreaterThan(0);
    expect(first.length).toBeLessThanOrEqual(MAX_SPOILER_PARTICLES);
    expect(first).toEqual(second);

    const scattered: Array<{ x: number; y: number }> = [];
    forEachSpoilerParticle(seed, 160, 14, 0.25, 3, (p) => scattered.push(p));
    expect(scattered.length).toBe(first.length);
    expect(scattered[0].x).not.toBe(first[0].x);
  });

  it("hides spoilered titles from assistive tech and avoids inline opacity flicker", () => {
    const rowHtml = renderToStaticMarkup(
      createElement(SpoilerText, { id: "s-secret", text: "Top secret title", spoilered: true }),
    );
    expect(rowHtml).toContain('aria-hidden="true"');
    expect(rowHtml).toContain("Hidden session title");
    expect(rowHtml).toContain("opacity-0");
    expect(rowHtml).not.toContain('style="opacity:');

    const btnHtml = renderToStaticMarkup(
      createElement(SpoilerText, {
        id: "s-secret",
        text: "Top secret title",
        spoilered: true,
        interactive: true,
      }),
    );
    expect(btnHtml).toContain("<button");
    expect(btnHtml).toContain('aria-label="Hidden session title. Hover, focus, or click to reveal."');
    expect(btnHtml).toContain('aria-hidden="true"');
  });
});
