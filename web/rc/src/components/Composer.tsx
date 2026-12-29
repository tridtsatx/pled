import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ClipboardEvent,
  type DragEvent,
  type KeyboardEvent,
} from "react";
import {
  AlertTriangleIcon,
  BoltIcon,
  CheckIcon,
  EnterIcon,
  EyeIcon,
  FileTextIcon,
  PaperclipIcon,
  SearchIcon,
  StopIcon,
  ToolIcon,
  XIcon,
} from "./PledIcons";
import { formatTokens } from "../protocol/format";
import { formatBytes } from "../protocol/ndjson";
import {
  ALL_EFFORTS,
  clampEffort,
  WEB_ALLOWED_MODES,
  type Effort,
  type Mode,
  type ModelInfo,
  type ModelRoute,
  type WebAllowedMode,
} from "../protocol/types";
import type { PendingUpload } from "../state/useRemoteApp";
import { ProviderIcon } from "./ProviderIcon";

const MODE_META: Record<Mode, { label: string; desc: string; danger?: boolean }> = {
  build: { label: "Build", desc: "Ask before edits and shell commands" },
  auto: { label: "Auto", desc: "Auto-apply edits; ask on risky commands" },
  plan: { label: "Plan", desc: "Read-only exploration and planning" },
  bypass: {
    label: "Bypass",
    desc: "Auto-allow tool calls except catastrophic ops",
    danger: true,
  },
};

const EFFORT_META: Record<Effort, { label: string; desc: string }> = {
  low: { label: "Low", desc: "Fast responses with minimal thinking" },
  medium: { label: "Medium", desc: "Balanced reasoning and latency" },
  high: { label: "High", desc: "Deeper reasoning for multi-step work" },
  xhigh: { label: "xHigh", desc: "Extended reasoning for hard problems" },
  max: { label: "Max", desc: "Maximum reasoning budget" },
};

function ModeGlyph({ mode, size = 14 }: { mode: Mode; size?: number }) {
  switch (mode) {
    case "auto":
      return <BoltIcon size={size} />;
    case "plan":
      return <EyeIcon size={size} />;
    case "bypass":
      return <AlertTriangleIcon size={size} />;
    default:
      return <ToolIcon size={size} />;
  }
}

export function Composer({
  value,
  onChange,
  onSend,
  onInterrupt,
  turnActive,
  disabled,
  models,
  currentModel,
  currentEffort,
  currentMode,
  onSetModel,
  onSetEffort,
  onSetMode,
  uploads,
  onQueueFiles,
  onRemoveUpload,
}: {
  value: string;
  onChange: (next: string) => void;
  onSend: (text: string) => void;
  onInterrupt: () => void;
  turnActive: boolean;
  disabled: boolean;
  models: ModelInfo[];
  currentModel?: ModelRoute;
  currentEffort?: Effort;
  currentMode?: Mode;
  onSetModel: (route: ModelRoute) => void;
  onSetEffort: (effort: Effort) => void;
  onSetMode: (mode: WebAllowedMode) => void;
  uploads: PendingUpload[];
  onQueueFiles: (files: File[]) => void;
  onRemoveUpload: (id: string) => void;
}) {
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const modeListRef = useRef<HTMLDivElement | null>(null);
  const effortListRef = useRef<HTMLDivElement | null>(null);
  const modelListRef = useRef<HTMLDivElement | null>(null);
  const [dragOver, setDragOver] = useState(false);
  const [openMenu, setOpenMenu] = useState<null | "mode" | "model" | "effort">(null);
  const [activeIdx, setActiveIdx] = useState(0);
  const [modelQuery, setModelQuery] = useState("");
  const [modelProvider, setModelProvider] = useState<string | null>(null);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  }, [value]);

  useEffect(() => {
    if (!openMenu) return;
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        e.stopImmediatePropagation();
        setOpenMenu(null);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [openMenu]);

  const activeModelInfo = useMemo(
    () =>
      models.find(
        (m) =>
          currentModel &&
          m.route.provider === currentModel.provider &&
          m.route.model === currentModel.model,
      ),
    [currentModel, models],
  );

  const effortOptions: readonly Effort[] = useMemo(() => {
    if (activeModelInfo?.supported_efforts && activeModelInfo.supported_efforts.length > 0) {
      return activeModelInfo.supported_efforts;
    }
    return ALL_EFFORTS;
  }, [activeModelInfo]);

  const resolvedEffort = clampEffort(currentEffort ?? "medium", activeModelInfo?.supported_efforts);
  const uploadingCount = uploads.filter((u) => u.status === "uploading").length;
  const canSend =
    !disabled &&
    uploadingCount === 0 &&
    (value.trim().length > 0 || uploads.some((u) => u.status === "done"));

  const handleKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      if (canSend) onSend(value);
    }
  };

  const handlePaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    const items = Array.from(e.clipboardData?.files ?? []);
    if (items.length > 0) {
      e.preventDefault();
      onQueueFiles(items);
    }
  };

  const handleDrop = (e: DragEvent<HTMLDivElement>) => {
    e.preventDefault();
    setDragOver(false);
    const items = Array.from(e.dataTransfer?.files ?? []);
    if (items.length > 0) onQueueFiles(items);
  };

  const providerCounts = useMemo(() => {
    const map = new Map<string, number>();
    for (const m of models) {
      map.set(m.route.provider, (map.get(m.route.provider) ?? 0) + 1);
    }
    return Array.from(map.entries()).sort(([a], [b]) => a.localeCompare(b));
  }, [models]);

  const filteredModels = useMemo(() => {
    const q = modelQuery.trim().toLowerCase();
    return models.filter((m) => {
      if (modelProvider && m.route.provider !== modelProvider) return false;
      if (!q) return true;
      return (
        m.display_name.toLowerCase().includes(q) ||
        m.route.model.toLowerCase().includes(q) ||
        m.route.provider.toLowerCase().includes(q)
      );
    });
  }, [models, modelProvider, modelQuery]);

  const activeMode: Mode = currentMode ?? "build";
  const modelLabel =
    activeModelInfo?.display_name || currentModel?.model.split("/").pop() || "Model";

  const openPopover = (kind: "mode" | "model" | "effort") => {
    if (openMenu === kind) {
      setOpenMenu(null);
      return;
    }
    if (kind === "mode") {
      setActiveIdx(Math.max(0, WEB_ALLOWED_MODES.indexOf(activeMode)));
      requestAnimationFrame(() => modeListRef.current?.focus());
    } else if (kind === "effort") {
      setActiveIdx(Math.max(0, effortOptions.indexOf(resolvedEffort)));
      requestAnimationFrame(() => effortListRef.current?.focus());
    } else {
      const idx = filteredModels.findIndex(
        (m) =>
          currentModel?.provider === m.route.provider && currentModel?.model === m.route.model,
      );
      setActiveIdx(Math.max(0, idx));
    }
    setOpenMenu(kind);
  };

  useEffect(() => {
    if (openMenu !== "model") return;
    setActiveIdx((prev) => Math.min(prev, Math.max(0, filteredModels.length - 1)));
  }, [filteredModels.length, openMenu]);

  useEffect(() => {
    if (openMenu !== "model") return;
    const node = modelListRef.current?.querySelector<HTMLElement>(`[data-opt-idx="${activeIdx}"]`);
    node?.scrollIntoView({ block: "nearest" });
  }, [activeIdx, openMenu]);

  const handleListKeyDown = (
    e: KeyboardEvent<HTMLElement>,
    count: number,
    onChoose: (idx: number) => void,
  ) => {
    if (count === 0) return;
    if (e.key === "ArrowDown") {
      e.preventDefault();
      setActiveIdx((i) => (i + 1) % count);
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setActiveIdx((i) => (i - 1 + count) % count);
    } else if (e.key === "Home") {
      e.preventDefault();
      setActiveIdx(0);
    } else if (e.key === "End") {
      e.preventDefault();
      setActiveIdx(count - 1);
    } else if (e.key === "Enter") {
      e.preventDefault();
      onChoose(Math.min(activeIdx, count - 1));
    }
  };

  return (
    <div
      className="shrink-0 bg-bg pt-2 pr-[max(0.75rem,env(safe-area-inset-right))] pb-[max(0.75rem,env(safe-area-inset-bottom))] pl-[max(0.75rem,env(safe-area-inset-left))] md:pr-[max(1.5rem,env(safe-area-inset-right))] md:pl-[max(1.5rem,env(safe-area-inset-left))]"
      onDragOver={(e) => {
        e.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={handleDrop}
    >
      {openMenu && (
        <div
          aria-hidden="true"
          className="fixed inset-0 z-40 bg-[var(--scrim)] sm:z-20 sm:bg-transparent"
          onClick={() => setOpenMenu(null)}
        />
      )}

      <div className="mx-auto max-w-[760px] min-w-0">
        {uploads.length > 0 && (
          <div className="mb-2 flex flex-wrap gap-1.5">
            {uploads.map((u) => {
              const pct = u.size > 0 ? Math.min(100, Math.round((u.uploaded / u.size) * 100)) : 100;
              return (
                <div
                  key={u.id}
                  className={`inline-flex min-h-[26px] max-w-full min-w-0 items-center gap-1.5 rounded-sm border px-2 py-0.5 font-mono text-[11px] ${
                    u.status === "error"
                      ? "border-danger/40 bg-danger-soft text-danger"
                      : u.status === "done"
                        ? "border-accent-line bg-accent-soft text-accent-text"
                        : "border-line bg-surface text-fg"
                  }`}
                >
                  <FileTextIcon size={12} className="shrink-0" />
                  <span className="max-w-[160px] min-w-0 truncate">{u.name}</span>
                  <span
                    className={`min-w-0 text-faint ${
                      u.status === "error" ? "break-words text-danger/90" : "shrink-0"
                    }`}
                  >
                    {u.status === "uploading"
                      ? `${pct}%`
                      : u.status === "error"
                        ? u.error || "failed"
                        : formatBytes(u.size)}
                  </span>
                  <button
                    type="button"
                    onClick={() => onRemoveUpload(u.id)}
                    aria-label={`Remove ${u.name}`}
                    className="flex h-6 w-6 shrink-0 items-center justify-center rounded-sm hover:bg-hover sm:h-auto sm:w-auto sm:p-0.5"
                  >
                    <XIcon size={11} />
                  </button>
                </div>
              );
            })}
          </div>
        )}

        {/* Popovers anchor to the full-width composer container so they never overhang <main> */}
        <div
          className={`relative rounded-md border bg-surface2 transition-colors ${
            dragOver ? "border-line2 bg-hover" : "border-line focus-within:border-focus"
          }`}
        >
          {openMenu === "mode" && (
            <div
              ref={modeListRef}
              role="listbox"
              aria-label="Permission mode"
              tabIndex={-1}
              onKeyDown={(e) =>
                handleListKeyDown(e, WEB_ALLOWED_MODES.length, (idx) => {
                  onSetMode(WEB_ALLOWED_MODES[idx]);
                  setOpenMenu(null);
                })
              }
              className="popover-enter fixed inset-x-3 bottom-[calc(4.75rem+env(safe-area-inset-bottom))] z-50 max-h-[60dvh] overflow-y-auto rounded-md border border-line2 bg-raised p-1.5 shadow-[var(--shadow-pop)] focus:outline-none sm:absolute sm:inset-x-auto sm:bottom-full sm:left-0 sm:z-30 sm:mb-1.5 sm:max-h-80 sm:w-64 sm:max-w-full sm:p-1"
            >
              {WEB_ALLOWED_MODES.map((m, idx) => {
                const meta = MODE_META[m];
                const selected = activeMode === m;
                const focused = activeIdx === idx;
                return (
                  <button
                    key={m}
                    type="button"
                    role="option"
                    aria-selected={selected}
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={() => {
                      onSetMode(m);
                      setOpenMenu(null);
                    }}
                    className={`flex min-h-[40px] w-full items-start gap-2.5 rounded-sm px-2.5 py-2 text-left transition-colors sm:min-h-0 ${
                      selected ? "bg-sel" : focused ? "bg-hover" : "hover:bg-hover"
                    }`}
                  >
                    <span
                      className={`mt-0.5 shrink-0 ${
                        meta.danger ? "text-danger" : selected ? "text-strong" : "text-dim"
                      }`}
                    >
                      <ModeGlyph mode={m} size={14} />
                    </span>
                    <span className="min-w-0 flex-1">
                      <span
                        className={`block text-[12.5px] font-medium ${
                          meta.danger ? "text-danger" : "text-strong"
                        }`}
                      >
                        {meta.label}
                      </span>
                      <span className="block text-[11px] text-dim">{meta.desc}</span>
                    </span>
                    {selected && (
                      <CheckIcon
                        size={13}
                        className={`mt-0.5 shrink-0 ${
                          meta.danger ? "text-danger" : "text-strong"
                        }`}
                      />
                    )}
                  </button>
                );
              })}
            </div>
          )}

          {openMenu === "model" && (
            <div className="popover-enter fixed inset-x-3 bottom-[calc(4.75rem+env(safe-area-inset-bottom))] z-50 flex max-h-[68dvh] flex-col rounded-md border border-line2 bg-raised p-2.5 shadow-[var(--shadow-pop)] sm:absolute sm:inset-x-auto sm:right-0 sm:bottom-full sm:z-30 sm:mb-1.5 sm:max-h-[420px] sm:w-[min(420px,100%)] sm:p-2">
              <div className="relative mb-2">
                <SearchIcon
                  size={14}
                  className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-faint sm:left-2"
                />
                <input
                  autoFocus
                  type="search"
                  value={modelQuery}
                  onChange={(e) => setModelQuery(e.target.value)}
                  onKeyDown={(e) =>
                    handleListKeyDown(e, filteredModels.length, (idx) => {
                      const picked = filteredModels[idx];
                      if (picked) {
                        onSetModel(picked.route);
                        setOpenMenu(null);
                      }
                    })
                  }
                  placeholder="Search models, providers…"
                  className="h-9 w-full rounded-sm border border-line2 bg-surface2 pr-2 pl-8 text-[16px] text-strong placeholder:text-faint focus:border-focus focus:outline-none focus-visible:outline-none sm:h-7 sm:pl-7 sm:text-[13px]"
                />
              </div>
              {providerCounts.length > 0 && (
                <div className="mb-2 flex gap-1 overflow-x-auto pb-1 sm:pb-0.5">
                  <button
                    type="button"
                    onClick={() => setModelProvider(null)}
                    className={`inline-flex h-7 shrink-0 items-center gap-1 rounded-sm border px-2 font-mono text-[11px] whitespace-nowrap sm:h-6 sm:text-[10.5px] ${
                      modelProvider === null
                        ? "border-line2 bg-sel font-medium text-strong"
                        : "border-line bg-surface text-dim hover:text-strong"
                    }`}
                  >
                    <span>All ({models.length})</span>
                  </button>
                  {providerCounts.map(([provider, count]) => (
                    <button
                      key={provider}
                      type="button"
                      onClick={() =>
                        setModelProvider((prev) => (prev === provider ? null : provider))
                      }
                      className={`inline-flex h-7 shrink-0 items-center gap-1.5 rounded-sm border px-2 font-mono text-[11px] whitespace-nowrap sm:h-6 sm:text-[10.5px] ${
                        modelProvider === provider
                          ? "border-line2 bg-sel font-medium text-strong"
                          : "border-line bg-surface text-dim hover:text-strong"
                      }`}
                    >
                      <ProviderIcon
                        provider={provider}
                        size={12}
                        className={modelProvider === provider ? "text-strong" : "text-dim"}
                      />
                      <span>{provider}</span>
                      <span className="text-faint tabular-nums">{count}</span>
                    </button>
                  ))}
                </div>
              )}
              <div
                ref={modelListRef}
                role="listbox"
                aria-label="Models"
                className="min-h-0 flex-1 overflow-y-auto"
              >
                {filteredModels.length === 0 ? (
                  <div className="px-2 py-6 text-center text-[12px] text-faint">
                    No matching models.
                  </div>
                ) : (
                  filteredModels.map((m, idx) => {
                    const selected =
                      currentModel?.provider === m.route.provider &&
                      currentModel?.model === m.route.model;
                    const focused = activeIdx === idx;
                    return (
                      <button
                        key={`${m.route.provider}/${m.route.model}`}
                        type="button"
                        role="option"
                        data-opt-idx={idx}
                        aria-selected={selected}
                        onMouseEnter={() => setActiveIdx(idx)}
                        onClick={() => {
                          onSetModel(m.route);
                          setOpenMenu(null);
                        }}
                        className={`flex min-h-[42px] w-full items-center gap-2.5 rounded-sm px-2.5 py-1.5 text-left transition-colors sm:min-h-0 sm:px-2 ${
                          selected ? "bg-sel" : focused ? "bg-hover" : "hover:bg-hover"
                        }`}
                      >
                        <ProviderIcon
                          provider={m.route.provider}
                          size={15}
                          className={selected ? "shrink-0 text-strong" : "shrink-0 text-dim"}
                        />
                        <div className="min-w-0 flex-1">
                          <div className="flex items-center gap-2">
                            <span className="truncate text-[13px] font-medium text-strong">
                              {m.display_name || m.route.model}
                            </span>
                            {m.tier && (
                              <span className="shrink-0 rounded-xs border border-line px-1 font-mono text-[9.5px] leading-4 text-dim uppercase">
                                {m.tier}
                              </span>
                            )}
                          </div>
                          <div className="truncate font-mono text-[10.5px] text-faint">
                            {m.route.provider}/{m.route.model}
                          </div>
                        </div>
                        {m.context_window ? (
                          <span className="shrink-0 font-mono text-[11px] text-faint tabular-nums">
                            {formatTokens(m.context_window)}
                          </span>
                        ) : null}
                        {selected && <CheckIcon size={14} className="shrink-0 text-strong" />}
                      </button>
                    );
                  })
                )}
              </div>
            </div>
          )}

          {openMenu === "effort" && (
            <div
              ref={effortListRef}
              role="listbox"
              aria-label="Reasoning effort"
              tabIndex={-1}
              onKeyDown={(e) =>
                handleListKeyDown(e, effortOptions.length, (idx) => {
                  onSetEffort(effortOptions[idx]);
                  setOpenMenu(null);
                })
              }
              className="popover-enter fixed inset-x-3 bottom-[calc(4.75rem+env(safe-area-inset-bottom))] z-50 max-h-[60dvh] overflow-y-auto rounded-md border border-line2 bg-raised p-1.5 shadow-[var(--shadow-pop)] focus:outline-none sm:absolute sm:inset-x-auto sm:right-0 sm:bottom-full sm:z-30 sm:mb-1.5 sm:w-64 sm:max-w-full sm:p-1"
            >
              {effortOptions.map((eff, idx) => {
                const meta = EFFORT_META[eff];
                const selected = resolvedEffort === eff;
                const focused = activeIdx === idx;
                return (
                  <button
                    key={eff}
                    type="button"
                    role="option"
                    aria-selected={selected}
                    onMouseEnter={() => setActiveIdx(idx)}
                    onClick={() => {
                      onSetEffort(eff);
                      setOpenMenu(null);
                    }}
                    className={`flex min-h-[40px] w-full items-start gap-2 rounded-sm px-2.5 py-2 text-left transition-colors sm:min-h-0 ${
                      selected ? "bg-sel" : focused ? "bg-hover" : "hover:bg-hover"
                    }`}
                  >
                    <div className="min-w-0 flex-1">
                      <div className="text-[12.5px] font-medium text-strong">{meta.label}</div>
                      <div className="text-[11px] text-dim">{meta.desc}</div>
                    </div>
                    {selected && <CheckIcon size={13} className="mt-0.5 shrink-0 text-strong" />}
                  </button>
                );
              })}
            </div>
          )}

          <textarea
            ref={textareaRef}
            rows={1}
            value={value}
            disabled={disabled}
            onChange={(e) => onChange(e.target.value)}
            onKeyDown={handleKeyDown}
            onPaste={handlePaste}
            placeholder={
              disabled
                ? "Connect and select a session…"
                : turnActive
                  ? "Steer the active turn…"
                  : "Ask Pled Harness"
            }
            className="block max-h-[220px] min-h-[44px] w-full resize-none bg-transparent px-3.5 pt-3 pb-1.5 text-[16px] leading-[22px] text-strong placeholder:text-faint focus:outline-none focus-visible:outline-none disabled:opacity-50 sm:text-[13.5px] md:text-[14px]"
          />

          <div className="flex flex-wrap items-center gap-1 px-2 pt-1 pb-2 sm:flex-nowrap sm:gap-1.5">
            <input
              ref={fileInputRef}
              type="file"
              multiple
              className="hidden"
              onChange={(e) => {
                const picked = Array.from(e.target.files ?? []);
                if (picked.length > 0) onQueueFiles(picked);
                e.target.value = "";
              }}
            />

            {/* Square mode icon button matching Desktop composer/footer.rs */}
            <button
              type="button"
              disabled={disabled}
              onClick={() => openPopover("mode")}
              title={`${MODE_META[activeMode].label}: ${MODE_META[activeMode].desc}`}
              aria-label={`Permission mode: ${MODE_META[activeMode].label}`}
              aria-haspopup="listbox"
              aria-expanded={openMenu === "mode"}
              className={`tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm border transition-colors disabled:opacity-40 sm:h-7 sm:w-7 ${
                activeMode === "bypass"
                  ? "border-danger/45 bg-danger-soft text-danger"
                  : "border-line2 bg-transparent text-dim hover:border-faint hover:bg-hover hover:text-strong"
              }`}
            >
              <ModeGlyph mode={activeMode} size={15} />
            </button>

            <button
              type="button"
              disabled={disabled}
              onClick={() => fileInputRef.current?.click()}
              title="Attach files or images"
              className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong disabled:opacity-40 sm:h-7 sm:w-7"
              aria-label="Attach files"
            >
              <PaperclipIcon size={15} />
            </button>

            <div className="ml-auto flex min-w-0 flex-1 items-center justify-end gap-1 sm:flex-none sm:gap-1.5">
              {/* Plain-label Model button (no chevron) */}
              <button
                type="button"
                disabled={disabled}
                onClick={() => openPopover("model")}
                aria-label="Model"
                aria-haspopup="listbox"
                aria-expanded={openMenu === "model"}
                className="tap flex h-9 max-w-[165px] min-w-0 items-center gap-1.5 rounded-sm px-2 text-[13px] font-medium text-fg hover:bg-hover hover:text-strong disabled:opacity-40 sm:h-7 sm:max-w-[230px]"
              >
                <ProviderIcon
                  provider={currentModel?.provider}
                  size={14}
                  className="shrink-0 text-dim"
                />
                <span className="truncate">{modelLabel}</span>
              </button>

              {/* Plain-label custom Effort popover button (replaces native <select>) */}
              <button
                type="button"
                disabled={disabled || !currentEffort}
                onClick={() => openPopover("effort")}
                aria-label={`Reasoning effort: ${EFFORT_META[resolvedEffort].label}`}
                aria-haspopup="listbox"
                aria-expanded={openMenu === "effort"}
                className="tap flex h-9 shrink-0 items-center rounded-sm px-2 text-[13px] font-normal text-fg hover:bg-hover hover:text-strong disabled:opacity-40 sm:h-7"
              >
                {EFFORT_META[resolvedEffort].label}
              </button>

              {/* Exact Desktop action button states */}
              {turnActive && !canSend ? (
                <button
                  type="button"
                  onClick={onInterrupt}
                  className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm bg-strong text-bg hover:opacity-90 sm:h-7 sm:w-7"
                  aria-label="Stop"
                >
                  <StopIcon size={14} />
                </button>
              ) : (
                <>
                  {turnActive && (
                    <button
                      type="button"
                      onClick={onInterrupt}
                      className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm border border-line2 bg-surface text-fg hover:border-faint hover:bg-hover sm:h-7 sm:w-7"
                      aria-label="Stop"
                    >
                      <StopIcon size={14} />
                    </button>
                  )}
                  <button
                    type="button"
                    disabled={!canSend}
                    onClick={() => onSend(value)}
                    className={`tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm transition-colors sm:h-7 sm:w-7 ${
                      canSend
                        ? "bg-accent text-accent-ink hover:bg-strong"
                        : "cursor-default bg-sel text-faint"
                    }`}
                    aria-label="Send message"
                  >
                    <EnterIcon size={14} />
                  </button>
                </>
              )}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
