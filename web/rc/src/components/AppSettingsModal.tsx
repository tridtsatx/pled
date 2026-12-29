import { useEffect, type CSSProperties, type KeyboardEvent, type ReactNode } from "react";
import { CheckIcon, MinusIcon, PlusIcon, TerminalIcon, XIcon } from "./PledIcons";
import type { SessionSpoilersController } from "../state/useSessionSpoilers";
import {
  CODE_FONT_SIZE_BOUNDS,
  DEFAULT_APPEARANCE_SETTINGS,
  FONT_SIZE_BOUNDS,
  getAppearanceCssVars,
  UI_SCALE_BOUNDS,
  type AppearanceSettings,
  type AppearanceSettingsController,
  type DensityMode,
  type ThemeMode,
} from "../state/useAppearanceSettings";

function SectionHeading({ children }: { children: ReactNode }) {
  return <h3 className="m-0 pb-1 text-[11px] font-semibold text-dim">{children}</h3>;
}

function ModifiedDot() {
  return (
    <span
      className="h-[6px] w-[6px] shrink-0 rounded-full bg-warn"
      title="Modified from default"
      aria-label="Modified"
    />
  );
}

function ResetButton({ onClick, label }: { onClick: () => void; label: string }) {
  return (
    <button
      type="button"
      onClick={onClick}
      aria-label={`Reset ${label}`}
      className="tap h-10 shrink-0 rounded-sm px-3 text-[12px] text-dim hover:bg-hover hover:text-strong sm:h-6 sm:px-2 sm:text-[11.5px]"
    >
      Reset
    </button>
  );
}

function SettingRow({
  label,
  description,
  settingKey,
  defaultLabel,
  modified,
  onReset,
  children,
}: {
  label: string;
  description: string;
  settingKey: string;
  defaultLabel: string;
  modified: boolean;
  onReset: () => void;
  children: ReactNode;
}) {
  return (
    <div className="flex flex-col gap-1 border-b border-line py-3 last:border-b-0">
      <div className="flex flex-wrap items-center gap-x-6 gap-y-2 sm:flex-nowrap">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <div className="flex items-center gap-1.5 text-[13px] text-strong">
            <span className="truncate">{label}</span>
            {modified && <ModifiedDot />}
          </div>
          <div className="text-[12px] text-dim">{description}</div>
          <div className="flex flex-wrap items-center gap-x-1 font-mono text-[11px] text-faint">
            <span>{settingKey}</span>
            {modified && <span>· default: {defaultLabel}</span>}
          </div>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {children}
          {modified && <ResetButton onClick={onReset} label={label} />}
        </div>
      </div>
    </div>
  );
}

function SegmentedControl<T extends string>({
  ariaLabel,
  options,
  value,
  onChange,
}: {
  ariaLabel: string;
  options: ReadonlyArray<{ value: T; label: string }>;
  value: T;
  onChange: (next: T) => void;
}) {
  const handleKeyDown = (e: KeyboardEvent<HTMLDivElement>) => {
    const idx = options.findIndex((o) => o.value === value);
    if (idx === -1 || options.length === 0) return;
    let nextIdx = idx;
    if (e.key === "ArrowLeft") nextIdx = (idx - 1 + options.length) % options.length;
    else if (e.key === "ArrowRight") nextIdx = (idx + 1) % options.length;
    else if (e.key === "Home") nextIdx = 0;
    else if (e.key === "End") nextIdx = options.length - 1;
    else return;
    e.preventDefault();
    if (nextIdx !== idx) onChange(options[nextIdx].value);
  };

  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      onKeyDown={handleKeyDown}
      className="inline-flex max-w-full shrink-0 items-center gap-px overflow-x-auto rounded-md border border-line bg-surface p-[2px]"
    >
      {options.map((opt) => {
        const selected = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="radio"
            aria-checked={selected}
            tabIndex={selected ? 0 : -1}
            onClick={() => {
              if (!selected) onChange(opt.value);
            }}
            className={`h-10 cursor-pointer whitespace-nowrap rounded-sm border px-3 text-[12.5px] transition-colors motion-reduce:transition-none sm:h-6 sm:px-2.5 sm:text-[12px] ${
              selected
                ? "border-line bg-raised font-semibold text-strong"
                : "border-transparent bg-transparent font-normal text-dim hover:text-fg"
            }`}
          >
            {opt.label}
          </button>
        );
      })}
    </div>
  );
}

function StepperControl({
  label,
  value,
  unit,
  min,
  max,
  step,
  onChange,
}: {
  label: string;
  value: number;
  unit: string;
  min: number;
  max: number;
  step: number;
  onChange: (next: number) => void;
}) {
  return (
    <div className="inline-flex shrink-0 items-center gap-px rounded-md border border-line bg-surface p-[2px]">
      <button
        type="button"
        disabled={value <= min}
        onClick={() => onChange(value - step)}
        aria-label={`Decrease ${label}`}
        className="flex h-10 w-10 items-center justify-center rounded-sm text-fg transition-colors hover:bg-hover hover:text-strong disabled:cursor-default disabled:opacity-35 disabled:hover:bg-transparent motion-reduce:transition-none sm:h-6 sm:w-6"
      >
        <MinusIcon size={14} />
      </button>
      <span
        className="min-w-[54px] px-1.5 text-center font-mono text-[12.5px] text-strong tabular-nums sm:min-w-[50px] sm:text-[12px]"
        aria-live="polite"
      >
        {value}
        {unit}
      </span>
      <button
        type="button"
        disabled={value >= max}
        onClick={() => onChange(value + step)}
        aria-label={`Increase ${label}`}
        className="flex h-10 w-10 items-center justify-center rounded-sm text-fg transition-colors hover:bg-hover hover:text-strong disabled:cursor-default disabled:opacity-35 disabled:hover:bg-transparent motion-reduce:transition-none sm:h-6 sm:w-6"
      >
        <PlusIcon size={14} />
      </button>
    </div>
  );
}

function PledSwitch({
  label,
  checked,
  onChange,
}: {
  label: string;
  checked: boolean;
  onChange: (next: boolean) => void;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={label}
      onClick={() => onChange(!checked)}
      className="inline-flex h-10 min-w-[44px] shrink-0 cursor-pointer items-center justify-center rounded-md sm:h-auto sm:min-w-0"
    >
      <span
        aria-hidden="true"
        className={`flex h-[20px] w-[36px] items-center rounded-md border p-[2px] transition-colors motion-reduce:transition-none sm:h-[17px] sm:w-[30px] ${
          checked ? "border-accent bg-accent" : "border-line2 bg-line2"
        }`}
      >
        <span
          className={`h-[14px] w-[14px] rounded-xs transition-transform duration-150 ease-out motion-reduce:transition-none sm:h-[11px] sm:w-[11px] ${
            checked ? "translate-x-[16px] bg-accent-ink sm:translate-x-[13px]" : "translate-x-0 bg-dim"
          }`}
        />
      </span>
    </button>
  );
}

function LivePreviewCard({ settings }: { settings: AppearanceSettings }) {
  const vars = getAppearanceCssVars(settings) as CSSProperties;
  const bodySize = `calc(${settings.fontSize}px * ${settings.uiScale} / 100)`;
  const codeSize = `calc(${settings.codeFontSize}px * ${settings.uiScale} / 100)`;

  return (
    <section aria-label="Appearance preview" className="space-y-1.5">
      <SectionHeading>Preview</SectionHeading>
      <div
        data-density={settings.density}
        data-wrap-code={String(settings.wrapCode)}
        style={vars}
        className="max-w-full min-w-0 overflow-hidden rounded-md border border-line bg-bg p-3"
      >
        <div className="transcript-stack flex flex-col">
          <div className="transcript-user-block rounded-md bg-surface">
            <div style={{ fontSize: bodySize }} className="leading-[1.5] text-strong">
              Run the unit suite and report any failures.
            </div>
          </div>

          <div style={{ fontSize: bodySize }} className="leading-[1.5] text-fg">
            All checks passed cleanly.
          </div>

          <div className="transcript-tool-row flex items-center gap-2 rounded-sm px-1">
            <TerminalIcon size={13} className="shrink-0 text-dim" />
            <span className="shrink-0 text-[12px] font-medium text-fg">Bash</span>
            <span
              style={{ fontSize: codeSize }}
              className="min-w-0 truncate font-mono text-dim"
            >
              $ npm test
            </span>
            <span className="ml-auto flex shrink-0 items-center gap-2">
              <span className="font-mono text-[11px] text-faint tabular-nums">1.2s</span>
              <CheckIcon size={13} className="shrink-0 text-ok" />
            </span>
          </div>

          <div className="overflow-hidden rounded-md border border-line bg-side">
            <pre
              style={{ fontSize: codeSize }}
              className={`m-0 px-3 py-2 font-mono leading-[1.55] text-strong ${
                settings.wrapCode
                  ? "whitespace-pre-wrap [overflow-wrap:anywhere]"
                  : "overflow-x-auto whitespace-pre"
              }`}
            >
              <code>{`const result = runSuite({ mode: "strict", retries: 2, timeoutMs: 30000 });\nreturn { passed: result.passed, failed: result.failed, elapsedMs: result.elapsedMs };`}</code>
            </pre>
          </div>
        </div>
      </div>
    </section>
  );
}

const THEME_OPTIONS: ReadonlyArray<{ value: ThemeMode; label: string }> = [
  { value: "dark", label: "Dark" },
  { value: "light", label: "Light" },
];

const DENSITY_OPTIONS: ReadonlyArray<{ value: DensityMode; label: string }> = [
  { value: "compact", label: "Compact" },
  { value: "default", label: "Default" },
  { value: "comfortable", label: "Comfortable" },
];

const DENSITY_LABELS: Record<DensityMode, string> = {
  compact: "Compact",
  default: "Default",
  comfortable: "Comfortable",
};

export function AppSettingsModal({
  open,
  onClose,
  appearance,
  spoilers,
}: {
  open: boolean;
  onClose: () => void;
  appearance: AppearanceSettingsController;
  spoilers?: SessionSpoilersController;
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
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, onClose]);

  if (!open) return null;

  const { settings, isDefault, isModified, resetSetting, resetAll } = appearance;

  return (
    <div
      className="fixed inset-0 z-50 flex items-end justify-center bg-[var(--scrim)] sm:items-center sm:p-4"
      onClick={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="app-settings-title"
        className="flex max-h-[92dvh] w-full max-w-[600px] flex-col overflow-hidden rounded-t-lg border border-line2 bg-raised pb-[env(safe-area-inset-bottom)] shadow-[var(--shadow-modal)] sm:max-h-[90dvh] sm:rounded-lg sm:pb-0"
      >
        <div className="flex items-center justify-between gap-2 border-b border-line px-4 py-3">
          <div className="min-w-0">
            <h2 id="app-settings-title" className="m-0 text-[14px] font-semibold text-strong">
              Settings
            </h2>
            <p className="mt-0.5 text-[11.5px] text-dim">
              Local display preferences for this browser.
            </p>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="tap flex h-10 w-10 shrink-0 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong sm:h-7 sm:w-7"
            aria-label="Close settings dialog"
          >
            <XIcon size={16} />
          </button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto p-4">
          <LivePreviewCard settings={settings} />

          <section>
            <SectionHeading>Appearance</SectionHeading>
            <div className="flex flex-col">
              <SettingRow
                label="Theme"
                description="Switch between Dark and Light color surfaces."
                settingKey="rc.theme"
                defaultLabel="Dark"
                modified={isModified("theme")}
                onReset={() => resetSetting("theme")}
              >
                <SegmentedControl
                  ariaLabel="Theme"
                  options={THEME_OPTIONS}
                  value={settings.theme}
                  onChange={appearance.setTheme}
                />
              </SettingRow>

              <SettingRow
                label="UI scale"
                description="Scale controls, spacing, and typography from 80% to 130% in 5% steps."
                settingKey="rc.ui_scale"
                defaultLabel={`${DEFAULT_APPEARANCE_SETTINGS.uiScale}%`}
                modified={isModified("uiScale")}
                onReset={() => resetSetting("uiScale")}
              >
                <StepperControl
                  label="UI scale"
                  value={settings.uiScale}
                  unit="%"
                  min={UI_SCALE_BOUNDS.min}
                  max={UI_SCALE_BOUNDS.max}
                  step={UI_SCALE_BOUNDS.step}
                  onChange={appearance.setUiScale}
                />
              </SettingRow>

              <SettingRow
                label="Font size"
                description="Base size for message prose in the transcript (12px to 18px)."
                settingKey="rc.font_size"
                defaultLabel={`${DEFAULT_APPEARANCE_SETTINGS.fontSize}px`}
                modified={isModified("fontSize")}
                onReset={() => resetSetting("fontSize")}
              >
                <StepperControl
                  label="Font size"
                  value={settings.fontSize}
                  unit="px"
                  min={FONT_SIZE_BOUNDS.min}
                  max={FONT_SIZE_BOUNDS.max}
                  step={FONT_SIZE_BOUNDS.step}
                  onChange={appearance.setFontSize}
                />
              </SettingRow>

              <SettingRow
                label="Code font size"
                description="Monospace size for code blocks, command rows, and tool previews (10px to 16px)."
                settingKey="rc.code_font_size"
                defaultLabel={`${DEFAULT_APPEARANCE_SETTINGS.codeFontSize}px`}
                modified={isModified("codeFontSize")}
                onReset={() => resetSetting("codeFontSize")}
              >
                <StepperControl
                  label="Code font size"
                  value={settings.codeFontSize}
                  unit="px"
                  min={CODE_FONT_SIZE_BOUNDS.min}
                  max={CODE_FONT_SIZE_BOUNDS.max}
                  step={CODE_FONT_SIZE_BOUNDS.step}
                  onChange={appearance.setCodeFontSize}
                />
              </SettingRow>

              <SettingRow
                label="Density"
                description="Adjust vertical spacing and block padding across the transcript."
                settingKey="rc.density"
                defaultLabel={DENSITY_LABELS[DEFAULT_APPEARANCE_SETTINGS.density]}
                modified={isModified("density")}
                onReset={() => resetSetting("density")}
              >
                <SegmentedControl
                  ariaLabel="Density"
                  options={DENSITY_OPTIONS}
                  value={settings.density}
                  onChange={appearance.setDensity}
                />
              </SettingRow>
            </div>
          </section>

          <section>
            <SectionHeading>Connection</SectionHeading>
            <div className="flex flex-col">
              <SettingRow
                label="Auto-connect to last host"
                description="Automatically reconnect to the most recently used host on startup."
                settingKey="rc.auto_connect"
                defaultLabel="On"
                modified={isModified("autoConnectLastHost")}
                onReset={() => resetSetting("autoConnectLastHost")}
              >
                <PledSwitch
                  label="Auto-connect to last host"
                  checked={settings.autoConnectLastHost}
                  onChange={appearance.setAutoConnectLastHost}
                />
              </SettingRow>
            </div>
          </section>

          <section>
            <SectionHeading>Transcript</SectionHeading>
            <div className="flex flex-col">
              <SettingRow
                label="Show thinking expanded"
                description="Keep completed reasoning blocks open by default."
                settingKey="rc.show_thinking"
                defaultLabel="Off"
                modified={isModified("showThinking")}
                onReset={() => resetSetting("showThinking")}
              >
                <PledSwitch
                  label="Show thinking expanded"
                  checked={settings.showThinking}
                  onChange={appearance.setShowThinking}
                />
              </SettingRow>

              <SettingRow
                label="Wrap long code lines"
                description="Wrap overflowing lines inside code blocks and tool output instead of scrolling horizontally."
                settingKey="rc.wrap_code"
                defaultLabel="Off"
                modified={isModified("wrapCode")}
                onReset={() => resetSetting("wrapCode")}
              >
                <PledSwitch
                  label="Wrap long code lines"
                  checked={settings.wrapCode}
                  onChange={appearance.setWrapCode}
                />
              </SettingRow>
            </div>
          </section>

          {spoilers && (
            <section>
              <SectionHeading>Privacy</SectionHeading>
              <div className="flex flex-col">
                <SettingRow
                  label="Hide all session titles (Spoiler)"
                  description="Mask session titles with animated spoiler dots until hovered, focused, or tapped."
                  settingKey="rc.spoiler_all_sessions"
                  defaultLabel="Off"
                  modified={spoilers.state.all}
                  onReset={() => spoilers.setAllSpoilers(false)}
                >
                  <PledSwitch
                    label="Hide all session titles (Spoiler)"
                    checked={spoilers.state.all}
                    onChange={spoilers.setAllSpoilers}
                  />
                </SettingRow>
              </div>
            </section>
          )}
        </div>

        <div className="flex flex-wrap items-center justify-between gap-2 border-t border-line px-4 py-2.5">
          {!isDefault ? (
            <button
              type="button"
              onClick={resetAll}
              className="tap h-11 rounded-md border border-line2 bg-transparent px-3 text-[12.5px] text-fg hover:border-faint hover:bg-hover hover:text-strong sm:h-7 sm:px-2.5 sm:text-[12px]"
            >
              Reset appearance to defaults
            </button>
          ) : (
            <span className="text-[11.5px] text-faint">All appearance settings at default.</span>
          )}
          <button
            type="button"
            onClick={onClose}
            className="tap ml-auto h-11 rounded-md bg-accent px-4 text-[13px] font-semibold text-accent-ink hover:bg-strong sm:h-7 sm:px-3 sm:text-[12px]"
          >
            Done
          </button>
        </div>
      </div>
    </div>
  );
}
