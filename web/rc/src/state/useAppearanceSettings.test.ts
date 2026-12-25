import { describe, expect, it } from "vitest";
import {
  APPEARANCE_STORAGE_KEY,
  applyAppearanceToDocument,
  clampCodeFontSize,
  clampFontSize,
  clampStep,
  clampUiScale,
  DEFAULT_APPEARANCE_SETTINGS,
  getAppearanceCssVars,
  isAppearanceDefault,
  loadAppearanceSettings,
  normalizeAppearanceSettings,
  saveAppearanceSettings,
  type AppearanceSettings,
  type AppearanceTargetElement,
} from "./useAppearanceSettings";

function createMemoryStorage(initial?: Record<string, string>) {
  const map = new Map<string, string>(Object.entries(initial ?? {}));
  return {
    getItem: (key: string) => map.get(key) ?? null,
    setItem: (key: string, value: string) => {
      map.set(key, value);
    },
    dump: () => map,
  };
}

describe("useAppearanceSettings helpers", () => {
  it("clamps and snaps numeric values to step bounds", () => {
    expect(clampStep(Number.NaN, 80, 130, 5, 100)).toBe(100);
    expect(clampStep(Number.POSITIVE_INFINITY, 80, 130, 5, 100)).toBe(100);
    expect(clampUiScale(50)).toBe(80);
    expect(clampUiScale(190)).toBe(130);
    expect(clampUiScale(103)).toBe(105);
    expect(clampUiScale(102)).toBe(100);

    expect(clampFontSize(8)).toBe(12);
    expect(clampFontSize(22)).toBe(18);
    expect(clampFontSize(15.4)).toBe(15);

    expect(clampCodeFontSize(6)).toBe(10);
    expect(clampCodeFontSize(20)).toBe(16);
    expect(clampCodeFontSize(13.6)).toBe(14);
  });

  it("normalizes untrusted or partial payloads safely", () => {
    expect(normalizeAppearanceSettings(null)).toEqual(DEFAULT_APPEARANCE_SETTINGS);
    expect(normalizeAppearanceSettings("bad")).toEqual(DEFAULT_APPEARANCE_SETTINGS);
    expect(normalizeAppearanceSettings([])).toEqual(DEFAULT_APPEARANCE_SETTINGS);

    const parsed = normalizeAppearanceSettings({
      theme: "light",
      uiScale: 117,
      fontSize: 99,
      codeFontSize: 5,
      density: "compact",
      showThinking: true,
      wrapCode: "yes",
    });
    expect(parsed).toEqual({
      theme: "light",
      uiScale: 115,
      fontSize: 18,
      codeFontSize: 10,
      density: "compact",
      showThinking: true,
      wrapCode: false,
      autoConnectLastHost: true,
    });
  });

  it("detects default vs modified settings accurately", () => {
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS })).toBe(true);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, theme: "light" })).toBe(false);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, uiScale: 105 })).toBe(false);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, fontSize: 15 })).toBe(false);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, codeFontSize: 13 })).toBe(false);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, density: "comfortable" })).toBe(
      false,
    );
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, showThinking: true })).toBe(false);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, wrapCode: true })).toBe(false);
    expect(isAppearanceDefault({ ...DEFAULT_APPEARANCE_SETTINGS, autoConnectLastHost: false })).toBe(false);
  });

  it("persists and recovers cleanly from storage errors and corrupt JSON", () => {
    const storage = createMemoryStorage();
    const custom: AppearanceSettings = {
      theme: "light",
      uiScale: 110,
      fontSize: 16,
      codeFontSize: 14,
      density: "comfortable",
      showThinking: true,
      wrapCode: true,
      autoConnectLastHost: false,
    };

    saveAppearanceSettings(custom, storage);
    expect(storage.dump().has(APPEARANCE_STORAGE_KEY)).toBe(true);
    expect(loadAppearanceSettings(storage)).toEqual(custom);

    const corrupt = createMemoryStorage({ [APPEARANCE_STORAGE_KEY]: "{not-json" });
    expect(loadAppearanceSettings(corrupt)).toEqual(DEFAULT_APPEARANCE_SETTINGS);

    const throwingStorage = {
      getItem: () => {
        throw new Error("blocked");
      },
      setItem: () => {
        throw new Error("quota");
      },
    };
    expect(loadAppearanceSettings(throwingStorage)).toEqual(DEFAULT_APPEARANCE_SETTINGS);
    expect(() => saveAppearanceSettings(custom, throwingStorage)).not.toThrow();
  });

  it("applies data attributes, theme class, and CSS variables to root element", () => {
    const attrs = new Map<string, string>();
    const classes = new Set<string>(["dark"]);
    const props = new Map<string, string>();
    const target: AppearanceTargetElement = {
      setAttribute: (k, v) => {
        attrs.set(k, v);
      },
      classList: {
        toggle: (token, force) => {
          const next = force ?? !classes.has(token);
          if (next) classes.add(token);
          else classes.delete(token);
          return next;
        },
      },
      style: {
        setProperty: (k, v) => {
          props.set(k, v);
        },
      },
    };

    const settings: AppearanceSettings = {
      theme: "light",
      uiScale: 115,
      fontSize: 15,
      codeFontSize: 13,
      density: "compact",
      showThinking: false,
      wrapCode: true,
      autoConnectLastHost: true,
    };

    applyAppearanceToDocument(settings, target);

    expect(attrs.get("data-theme")).toBe("light");
    expect(attrs.get("data-density")).toBe("compact");
    expect(attrs.get("data-wrap-code")).toBe("true");
    expect(classes.has("dark")).toBe(false);

    const expectedVars = getAppearanceCssVars(settings);
    expect(props.get("--ui-scale")).toBe("115");
    expect(props.get("--font-size-body")).toBe("15px");
    expect(props.get("--font-size-code")).toBe("13px");
    expect(props.get("--density-gap")).toBe(expectedVars["--density-gap"]);
    expect(props.get("--density-pad")).toBe(expectedVars["--density-pad"]);
    expect(props.get("--density-row-h")).toBe(expectedVars["--density-row-h"]);
  });
});
