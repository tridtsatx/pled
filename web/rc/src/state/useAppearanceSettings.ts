import { useCallback, useEffect, useMemo, useState } from "react";

export type ThemeMode = "dark" | "light";
export type DensityMode = "compact" | "default" | "comfortable";

export interface AppearanceSettings {
  theme: ThemeMode;
  uiScale: number;
  fontSize: number;
  codeFontSize: number;
  density: DensityMode;
  showThinking: boolean;
  wrapCode: boolean;
  autoConnectLastHost: boolean;
}

export const APPEARANCE_STORAGE_KEY = "pled.rc.appearance.v1";

export const UI_SCALE_BOUNDS = { min: 80, max: 130, step: 5, default: 100 } as const;
export const FONT_SIZE_BOUNDS = { min: 12, max: 18, step: 1, default: 14 } as const;
export const CODE_FONT_SIZE_BOUNDS = { min: 10, max: 16, step: 1, default: 12 } as const;

export const DEFAULT_APPEARANCE_SETTINGS: Readonly<AppearanceSettings> = {
  theme: "dark",
  uiScale: UI_SCALE_BOUNDS.default,
  fontSize: FONT_SIZE_BOUNDS.default,
  codeFontSize: CODE_FONT_SIZE_BOUNDS.default,
  density: "default",
  showThinking: false,
  wrapCode: false,
  autoConnectLastHost: true,
};

export const DENSITY_METRICS: Readonly<
  Record<DensityMode, { gap: string; pad: string; rowHeight: string }>
> = {
  compact: { gap: "0.5rem", pad: "0.5rem 0.75rem", rowHeight: "1.5rem" },
  default: { gap: "0.75rem", pad: "0.75rem 1rem", rowHeight: "1.75rem" },
  comfortable: { gap: "1rem", pad: "0.9375rem 1.125rem", rowHeight: "2rem" },
};

/** Clamps `value` to `[min, max]` and snaps it to `step` increments anchored at `min`. */
export function clampStep(
  value: number,
  min: number,
  max: number,
  step: number,
  fallback: number,
): number {
  if (typeof value !== "number" || !Number.isFinite(value) || step <= 0) {
    return fallback;
  }
  const clamped = Math.min(max, Math.max(min, value));
  const snapped = min + Math.round((clamped - min) / step) * step;
  return Math.min(max, Math.max(min, snapped));
}

export function clampUiScale(value: number): number {
  return clampStep(
    value,
    UI_SCALE_BOUNDS.min,
    UI_SCALE_BOUNDS.max,
    UI_SCALE_BOUNDS.step,
    UI_SCALE_BOUNDS.default,
  );
}

export function clampFontSize(value: number): number {
  return clampStep(
    value,
    FONT_SIZE_BOUNDS.min,
    FONT_SIZE_BOUNDS.max,
    FONT_SIZE_BOUNDS.step,
    FONT_SIZE_BOUNDS.default,
  );
}

export function clampCodeFontSize(value: number): number {
  return clampStep(
    value,
    CODE_FONT_SIZE_BOUNDS.min,
    CODE_FONT_SIZE_BOUNDS.max,
    CODE_FONT_SIZE_BOUNDS.step,
    CODE_FONT_SIZE_BOUNDS.default,
  );
}

function isThemeMode(value: unknown): value is ThemeMode {
  return value === "dark" || value === "light";
}

function isDensityMode(value: unknown): value is DensityMode {
  return value === "compact" || value === "default" || value === "comfortable";
}

/** Validates and normalizes untrusted persisted settings into a safe object. */
export function normalizeAppearanceSettings(raw: unknown): AppearanceSettings {
  if (typeof raw !== "object" || raw === null || Array.isArray(raw)) {
    return { ...DEFAULT_APPEARANCE_SETTINGS };
  }
  const obj = raw as Record<string, unknown>;
  return {
    theme: isThemeMode(obj.theme) ? obj.theme : DEFAULT_APPEARANCE_SETTINGS.theme,
    uiScale:
      typeof obj.uiScale === "number"
        ? clampUiScale(obj.uiScale)
        : DEFAULT_APPEARANCE_SETTINGS.uiScale,
    fontSize:
      typeof obj.fontSize === "number"
        ? clampFontSize(obj.fontSize)
        : DEFAULT_APPEARANCE_SETTINGS.fontSize,
    codeFontSize:
      typeof obj.codeFontSize === "number"
        ? clampCodeFontSize(obj.codeFontSize)
        : DEFAULT_APPEARANCE_SETTINGS.codeFontSize,
    density: isDensityMode(obj.density) ? obj.density : DEFAULT_APPEARANCE_SETTINGS.density,
    showThinking:
      typeof obj.showThinking === "boolean"
        ? obj.showThinking
        : DEFAULT_APPEARANCE_SETTINGS.showThinking,
    wrapCode:
      typeof obj.wrapCode === "boolean" ? obj.wrapCode : DEFAULT_APPEARANCE_SETTINGS.wrapCode,
    autoConnectLastHost:
      typeof obj.autoConnectLastHost === "boolean"
        ? obj.autoConnectLastHost
        : DEFAULT_APPEARANCE_SETTINGS.autoConnectLastHost,
  };
}

export function isAppearanceDefault(settings: AppearanceSettings): boolean {
  return (
    settings.theme === DEFAULT_APPEARANCE_SETTINGS.theme &&
    settings.uiScale === DEFAULT_APPEARANCE_SETTINGS.uiScale &&
    settings.fontSize === DEFAULT_APPEARANCE_SETTINGS.fontSize &&
    settings.codeFontSize === DEFAULT_APPEARANCE_SETTINGS.codeFontSize &&
    settings.density === DEFAULT_APPEARANCE_SETTINGS.density &&
    settings.showThinking === DEFAULT_APPEARANCE_SETTINGS.showThinking &&
    settings.wrapCode === DEFAULT_APPEARANCE_SETTINGS.wrapCode &&
    settings.autoConnectLastHost === DEFAULT_APPEARANCE_SETTINGS.autoConnectLastHost
  );
}

export function getAppearanceCssVars(settings: AppearanceSettings): Record<string, string> {
  const metrics = DENSITY_METRICS[settings.density];
  return {
    "--ui-scale": String(settings.uiScale),
    "--font-size-body": `${settings.fontSize}px`,
    "--font-size-code": `${settings.codeFontSize}px`,
    "--density-gap": metrics.gap,
    "--density-pad": metrics.pad,
    "--density-row-h": metrics.rowHeight,
  };
}

type StorageReader = Pick<Storage, "getItem">;
type StorageWriter = Pick<Storage, "setItem">;

function getDefaultStorage(): Storage | null {
  try {
    return typeof globalThis.localStorage !== "undefined" ? globalThis.localStorage : null;
  } catch {
    return null;
  }
}

export function loadAppearanceSettings(
  storage: StorageReader | null = getDefaultStorage(),
): AppearanceSettings {
  if (!storage) return { ...DEFAULT_APPEARANCE_SETTINGS };
  try {
    const raw = storage.getItem(APPEARANCE_STORAGE_KEY);
    if (!raw) return { ...DEFAULT_APPEARANCE_SETTINGS };
    return normalizeAppearanceSettings(JSON.parse(raw));
  } catch {
    return { ...DEFAULT_APPEARANCE_SETTINGS };
  }
}

export function saveAppearanceSettings(
  settings: AppearanceSettings,
  storage: StorageWriter | null = getDefaultStorage(),
): void {
  if (!storage) return;
  try {
    storage.setItem(APPEARANCE_STORAGE_KEY, JSON.stringify(settings));
  } catch {
    // Ignore storage quota or restricted-mode errors so UI stays responsive.
  }
}

export interface AppearanceTargetElement {
  setAttribute(name: string, value: string): void;
  classList: { toggle(token: string, force?: boolean): boolean };
  style: { setProperty(property: string, value: string): void };
}

export function applyAppearanceToDocument(
  settings: AppearanceSettings,
  root: AppearanceTargetElement | null = typeof document !== "undefined"
    ? document.documentElement
    : null,
): void {
  if (!root) return;
  root.setAttribute("data-theme", settings.theme);
  root.classList.toggle("dark", settings.theme === "dark");
  root.setAttribute("data-density", settings.density);
  root.setAttribute("data-wrap-code", String(settings.wrapCode));
  const vars = getAppearanceCssVars(settings);
  for (const [key, value] of Object.entries(vars)) {
    root.style.setProperty(key, value);
  }
}

export interface AppearanceSettingsController {
  settings: AppearanceSettings;
  isDefault: boolean;
  isModified: <K extends keyof AppearanceSettings>(key: K) => boolean;
  setTheme: (theme: ThemeMode) => void;
  toggleTheme: () => void;
  setUiScale: (scale: number) => void;
  setFontSize: (size: number) => void;
  setCodeFontSize: (size: number) => void;
  setDensity: (density: DensityMode) => void;
  setShowThinking: (show: boolean) => void;
  setWrapCode: (wrap: boolean) => void;
  setAutoConnectLastHost: (enabled: boolean) => void;
  resetSetting: <K extends keyof AppearanceSettings>(key: K) => void;
  resetAll: () => void;
}

export function useAppearanceSettings(): AppearanceSettingsController {
  const [settings, setSettings] = useState<AppearanceSettings>(() => loadAppearanceSettings());

  useEffect(() => {
    applyAppearanceToDocument(settings);
    saveAppearanceSettings(settings);
  }, [settings]);

  const setTheme = useCallback((theme: ThemeMode) => {
    setSettings((prev) => ({ ...prev, theme }));
  }, []);

  const toggleTheme = useCallback(() => {
    setSettings((prev) => ({ ...prev, theme: prev.theme === "dark" ? "light" : "dark" }));
  }, []);

  const setUiScale = useCallback((scale: number) => {
    setSettings((prev) => ({ ...prev, uiScale: clampUiScale(scale) }));
  }, []);

  const setFontSize = useCallback((size: number) => {
    setSettings((prev) => ({ ...prev, fontSize: clampFontSize(size) }));
  }, []);

  const setCodeFontSize = useCallback((size: number) => {
    setSettings((prev) => ({ ...prev, codeFontSize: clampCodeFontSize(size) }));
  }, []);

  const setDensity = useCallback((density: DensityMode) => {
    setSettings((prev) => ({ ...prev, density }));
  }, []);

  const setShowThinking = useCallback((show: boolean) => {
    setSettings((prev) => ({ ...prev, showThinking: show }));
  }, []);

  const setWrapCode = useCallback((wrap: boolean) => {
    setSettings((prev) => ({ ...prev, wrapCode: wrap }));
  }, []);

  const setAutoConnectLastHost = useCallback((enabled: boolean) => {
    setSettings((prev) => ({ ...prev, autoConnectLastHost: enabled }));
  }, []);

  const resetSetting = useCallback(<K extends keyof AppearanceSettings>(key: K) => {
    setSettings((prev) => ({ ...prev, [key]: DEFAULT_APPEARANCE_SETTINGS[key] }));
  }, []);

  const resetAll = useCallback(() => {
    setSettings({ ...DEFAULT_APPEARANCE_SETTINGS });
  }, []);

  const isDefault = useMemo(() => isAppearanceDefault(settings), [settings]);

  const isModified = useCallback(
    <K extends keyof AppearanceSettings>(key: K) =>
      settings[key] !== DEFAULT_APPEARANCE_SETTINGS[key],
    [settings],
  );

  return {
    settings,
    isDefault,
    isModified,
    setTheme,
    toggleTheme,
    setUiScale,
    setFontSize,
    setCodeFontSize,
    setDensity,
    setShowThinking,
    setWrapCode,
    setAutoConnectLastHost,
    resetSetting,
    resetAll,
  };
}
