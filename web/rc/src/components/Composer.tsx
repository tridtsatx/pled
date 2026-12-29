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
  ArrowElbowDownLeft,
  Check,
  Eye,
  File as FileIcon,
  Lightning,
  MagnifyingGlass,
  Paperclip,
  Stop,
  Warning,
  Wrench,
  X,
} from "@phosphor-icons/react";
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

const MODE_META: Record<
  Mode,
  { label: string; desc: string; danger?: boolean }
> = {
  build: { label: "Build", desc: "Ask before edits and shell commands" },
  auto: { label: "Auto", desc: "Auto-apply edits; ask on risky commands" },
  plan: { label: "Plan", desc: "Read-only exploration and planning" },
  bypass: {
    label: "Bypass",
    desc: "Auto-allow tool calls except catastrophic ops",
    danger: true,
  },
};

function ModeGlyph({ mode, size = 14 }: { mode: Mode; size?: number }) {
  switch (mode) {
    case "auto":
      return <Lightning size={size} />;
    case "plan":
      return <Eye size={size} />;
    case "bypass":
      return <Warning size={size} />;
    default:
      return <Wrench size={size} />;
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
  const [dragOver, setDragOver] = useState(false);
  const [modeMenuOpen, setModeMenuOpen] = useState(false);
  const [modelMenuOpen, setModelMenuOpen] = useState(false);
  const [modelQuery, setModelQuery] = useState("");
  const [modelProvider, setModelProvider] = useState<string | null>(null);

  useEffect(() => {
    const el = textareaRef.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight, 220)}px`;
  }, [value]);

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

  const providers = useMemo(
    () => Array.from(new Set(models.map((m) => m.route.provider))).sort(),
    [models],
  );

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
    activeModelInfo?.display_name ||
    currentModel?.model.split("/").pop() ||
    "Model";

  return (
    <div
      className="bg-bg px-3 pt-2 pb-3 md:px-6"
      onDragOver={(e) => {
        e.preventDefault();
        setDragOver(true);
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={handleDrop}
    >
      <div className="mx-auto max-w-[780px]">
        {uploads.length > 0 && (
          <div className="mb-2 flex flex-wrap gap-1.5">
            {uploads.map((u) => {
              const pct = u.size > 0 ? Math.min(100, Math.round((u.uploaded / u.size) * 100)) : 100;
              return (
                <div
                  key={u.id}
                  className={`inline-flex min-h-6 max-w-full min-w-0 items-center gap-1.5 rounded-sm border px-2 py-0.5 font-mono text-[11px] ${
                    u.status === "error"
                      ? "border-danger/40 bg-danger-soft text-danger"
                      : u.status === "done"
                        ? "border-accent-line bg-accent-soft text-accent-text"
                        : "border-line bg-surface text-fg"
                  }`}
                >
                  <FileIcon size={12} className="shrink-0" />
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
                    className="shrink-0 rounded-sm p-0.5 hover:bg-hover"
                  >
                    <X size={11} />
                  </button>
                </div>
              );
            })}
          </div>
        )}

        <div
          className={`rounded-md border bg-surface2 transition-colors ${
            dragOver ? "border-line2 bg-hover" : "border-line focus-within:border-focus"
          }`}
        >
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
                  : "Message Pled Harness…"
            }
            className="block max-h-[220px] min-h-[44px] w-full resize-none bg-transparent px-3 pt-2.5 pb-1.5 text-[14px] leading-[22px] text-strong placeholder:text-faint focus:outline-none disabled:opacity-50"
          />

          <div className="flex flex-wrap items-center gap-1.5 px-2 pb-2 pt-1">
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
            <button
              type="button"
              disabled={disabled}
              onClick={() => fileInputRef.current?.click()}
              title="Attach files or images (chunked UploadChunk)"
              className="tap flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong disabled:opacity-40"
              aria-label="Attach files"
            >
              <Paperclip size={15} />
            </button>

            {/* Square icon-only mode button matching desktop composer/footer.rs */}
            <div className="relative">
              <button
                type="button"
                disabled={disabled}
                onClick={() => {
                  setModeMenuOpen((v) => !v);
                  setModelMenuOpen(false);
                }}
                title={`${MODE_META[activeMode].label} — ${MODE_META[activeMode].desc}`}
                aria-label={`Permission mode: ${MODE_META[activeMode].label}`}
                className={`tap flex h-7 w-7 items-center justify-center rounded-sm border transition-colors disabled:opacity-40 ${
                  activeMode === "bypass"
                    ? "border-danger/45 bg-danger-soft text-danger hover:bg-danger-soft"
                    : "border-line2 bg-transparent text-dim hover:border-faint hover:bg-hover hover:text-strong"
                }`}
              >
                <ModeGlyph mode={activeMode} size={14} />
              </button>
              {modeMenuOpen && (
                <div className="absolute bottom-9 left-0 z-30 w-64 max-w-[calc(100vw-2rem)] rounded-md border border-line bg-raised p-1 shadow-lg">
                  {WEB_ALLOWED_MODES.map((m) => {
                    const meta = MODE_META[m];
                    const selected = activeMode === m;
                    return (
                      <button
                        key={m}
                        type="button"
                        onClick={() => {
                          onSetMode(m);
                          setModeMenuOpen(false);
                        }}
                        className={`flex w-full items-start gap-2.5 rounded-sm px-2.5 py-2 text-left transition-colors hover:bg-hover ${
                          selected ? "bg-sel" : ""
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
                          <Check
                            size={13}
                            className={`mt-0.5 shrink-0 ${meta.danger ? "text-danger" : "text-strong"}`}
                          />
                        )}
                      </button>
                    );
                  })}
                </div>
              )}
            </div>

            <div className="ml-auto flex min-w-0 items-center gap-1.5">
              {/* Model chip with provider brand icon + clean searchable popover */}
              <div className="relative min-w-0">
                <button
                  type="button"
                  disabled={disabled}
                  onClick={() => {
                    setModelMenuOpen((v) => !v);
                    setModeMenuOpen(false);
                  }}
                  aria-label="Model"
                  className="tap flex h-7 max-w-[200px] items-center gap-1.5 rounded-sm px-2 text-[12.5px] font-medium text-fg hover:bg-hover hover:text-strong disabled:opacity-40"
                >
                  <ProviderIcon provider={currentModel?.provider} size={14} className="shrink-0 text-dim" />
                  <span className="truncate">{modelLabel}</span>
                </button>
                {modelMenuOpen && (
                  <div className="absolute right-0 bottom-9 z-30 flex max-h-80 w-80 max-w-[calc(100vw-2rem)] flex-col rounded-md border border-line bg-raised p-2 shadow-lg">
                    <div className="relative mb-2">
                      <MagnifyingGlass
                        size={13}
                        className="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-faint"
                      />
                      <input
                        autoFocus
                        type="search"
                        value={modelQuery}
                        onChange={(e) => setModelQuery(e.target.value)}
                        placeholder="Search models…"
                        className="h-7 w-full rounded-sm border border-line2 bg-surface2 pr-2 pl-7 text-[12px] text-strong placeholder:text-faint"
                      />
                    </div>
                    {providers.length > 1 && (
                      <div className="mb-2 flex gap-1 overflow-x-auto pb-0.5">
                        <button
                          type="button"
                          onClick={() => setModelProvider(null)}
                          className={`shrink-0 rounded-sm border px-2 py-0.5 font-mono text-[10.5px] ${
                            modelProvider === null
                              ? "border-accent bg-accent text-accent-ink"
                              : "border-line bg-surface text-dim hover:text-strong"
                          }`}
                        >
                          All
                        </button>
                        {providers.map((p) => (
                          <button
                            key={p}
                            type="button"
                            onClick={() => setModelProvider((prev) => (prev === p ? null : p))}
                            className={`inline-flex shrink-0 items-center gap-1 rounded-sm border px-2 py-0.5 font-mono text-[10.5px] ${
                              modelProvider === p
                                ? "border-accent bg-accent text-accent-ink"
                                : "border-line bg-surface text-dim hover:text-strong"
                            }`}
                          >
                            <ProviderIcon
                              provider={p}
                              size={11}
                              className={modelProvider === p ? "text-accent-ink" : "text-dim"}
                            />
                            <span>{p}</span>
                          </button>
                        ))}
                      </div>
                    )}
                    <div className="min-h-0 flex-1 overflow-y-auto">
                      {filteredModels.length === 0 ? (
                        <div className="px-2 py-4 text-center text-[12px] text-faint">
                          No matching models.
                        </div>
                      ) : (
                        filteredModels.map((m) => {
                          const selected =
                            currentModel?.provider === m.route.provider &&
                            currentModel?.model === m.route.model;
                          return (
                            <button
                              key={`${m.route.provider}/${m.route.model}`}
                              type="button"
                              onClick={() => {
                                onSetModel(m.route);
                                setModelMenuOpen(false);
                              }}
                              className={`flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-left transition-colors hover:bg-hover ${
                                selected ? "bg-sel" : ""
                              }`}
                            >
                              <ProviderIcon
                                provider={m.route.provider}
                                size={15}
                                className={selected ? "shrink-0 text-strong" : "shrink-0 text-dim"}
                              />
                              <div className="min-w-0 flex-1">
                                <div className="truncate text-[12.5px] text-strong">
                                  {m.display_name || m.route.model}
                                </div>
                                <div className="truncate font-mono text-[10.5px] text-faint">
                                  {m.route.provider}/{m.route.model}
                                </div>
                              </div>
                              {selected && <Check size={13} className="shrink-0 text-strong" />}
                            </button>
                          );
                        })
                      )}
                    </div>
                  </div>
                )}
              </div>

              <select
                value={clampEffort(currentEffort ?? "medium", activeModelInfo?.supported_efforts)}
                disabled={disabled || !currentEffort}
                onChange={(e) => onSetEffort(e.target.value as Effort)}
                aria-label="Reasoning effort"
                className="h-7 rounded-sm bg-transparent px-1.5 font-mono text-[11.5px] text-dim hover:bg-hover hover:text-strong disabled:opacity-50"
              >
                {effortOptions.map((eff) => (
                  <option key={eff} value={eff}>
                    {eff}
                  </option>
                ))}
              </select>

              {turnActive && (
                <button
                  type="button"
                  onClick={onInterrupt}
                  className="tap flex h-7 w-7 items-center justify-center rounded-sm border border-danger/45 bg-danger-soft text-danger hover:bg-danger-soft"
                  aria-label="Stop"
                >
                  <Stop size={12} weight="fill" />
                </button>
              )}
              <button
                type="button"
                disabled={!canSend}
                onClick={() => onSend(value)}
                className="tap flex h-7 w-7 items-center justify-center rounded-sm bg-accent text-accent-ink hover:bg-strong disabled:opacity-40"
                aria-label="Send message"
              >
                <ArrowElbowDownLeft size={14} weight="bold" />
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
