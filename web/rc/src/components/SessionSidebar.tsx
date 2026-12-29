import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  ArchiveIcon,
  CopyIcon,
  DotsThreeIcon,
  EyeIcon,
  EyeOffIcon,
  FolderIcon,
  GitBranchIcon,
  PauseAlertIcon,
  PencilIcon,
  PinIcon,
  PinOffIcon,
  PlusIcon,
  SearchIcon,
  SettingsIcon,
  TrashIcon,
  UnarchiveIcon,
  XIcon,
} from "./PledIcons";
import type { SessionSpoilersController } from "../state/useSessionSpoilers";
import { SpoilerText } from "./SpoilerText";
import type { ConnectionState } from "../net/noiseClient";
import { cwdBasename, formatRelativeAge } from "../protocol/format";
import {
  SESSION_SEARCH_MIN_CHARS,
  sessionTitle,
  SNIPPET_MATCH_END,
  SNIPPET_MATCH_START,
  type SessionMeta,
  type SessionSearchHit,
  type SessionStatusKind,
} from "../protocol/types";
import { formatFingerprint } from "../security/pairing";
import { hostDisplayName, type HostMetadata } from "../storage/vault";
import { PledBrailleSpinner } from "./PledBrailleSpinner";
import { PledMark } from "./PledMark";

interface SessionEntry {
  meta: SessionMeta;
  snippet?: string;
}

function SnippetText({ snippet }: { snippet: string }) {
  const parts: Array<{ text: string; hit: boolean }> = [];
  let rest = snippet;
  while (rest.length > 0) {
    const start = rest.indexOf(SNIPPET_MATCH_START);
    if (start === -1) {
      parts.push({ text: rest, hit: false });
      break;
    }
    if (start > 0) parts.push({ text: rest.slice(0, start), hit: false });
    const afterStart = rest.slice(start + 1);
    const end = afterStart.indexOf(SNIPPET_MATCH_END);
    if (end === -1) {
      parts.push({ text: afterStart, hit: true });
      break;
    }
    parts.push({ text: afterStart.slice(0, end), hit: true });
    rest = afterStart.slice(end + 1);
  }
  return (
    <span className="line-clamp-1 text-[11px] text-dim">
      {parts.map((p, i) =>
        p.hit ? (
          <mark key={i} className="rounded-xs bg-accent-soft px-0.5 text-strong">
            {p.text}
          </mark>
        ) : (
          <span key={i}>{p.text}</span>
        ),
      )}
    </span>
  );
}

function StatusGlyph({ status }: { status?: SessionStatusKind }) {
  if (status === "needs_input") {
    return <PauseAlertIcon size={13} className="shrink-0 text-warn" aria-label="Needs input" />;
  }
  if (status === "working") {
    return <PledBrailleSpinner size={11} className="shrink-0 text-accent-text" />;
  }
  if (status === "done") {
    return <span className="h-[5px] w-[5px] shrink-0 rounded-full bg-ok" aria-label="Done" />;
  }
  return <span className="h-[5px] w-[5px] shrink-0 rounded-full bg-line2" aria-hidden="true" />;
}

function groupByCwd(entries: SessionEntry[]): Array<{ cwd: string; label: string; items: SessionEntry[] }> {
  const map = new Map<string, SessionEntry[]>();
  for (const entry of entries) {
    const bucket = map.get(entry.meta.cwd);
    if (bucket) bucket.push(entry);
    else map.set(entry.meta.cwd, [entry]);
  }
  return Array.from(map.entries())
    .map(([cwd, items]) => ({
      cwd,
      label: cwdBasename(cwd),
      items: items.sort((a, b) => b.meta.updated_at_ms - a.meta.updated_at_ms),
    }))
    .sort((a, b) => b.items[0].meta.updated_at_ms - a.items[0].meta.updated_at_ms);
}

export function SessionSidebar({
  open,
  desktopOpen = true,
  onEnsureOpen,
  onClose,
  activeHost,
  connectionState,
  onOpenHostModal,
  onOpenSettings,
  sessions,
  sessionStatuses,
  activeSessionId,
  searchQuery,
  onSearchChange,
  searchHits,
  searchBusy,
  knownCwds,
  onOpenSession,
  onCreateSession,
  onPinSession,
  onRenameSession,
  onArchiveSession,
  onDeleteSession,
  onCloneSession,
  spoilers,
}: {
  open: boolean;
  desktopOpen?: boolean;
  onEnsureOpen?: () => void;
  onClose: () => void;
  activeHost: HostMetadata | null;
  connectionState: ConnectionState;
  onOpenHostModal: () => void;
  onOpenSettings: () => void;
  sessions: SessionMeta[];
  sessionStatuses: Record<string, SessionStatusKind>;
  activeSessionId: string | null;
  searchQuery: string;
  onSearchChange: (q: string) => void;
  searchHits: SessionSearchHit[] | null;
  searchBusy: boolean;
  knownCwds: string[];
  onOpenSession: (id: string) => void;
  onCreateSession: (cwd: string) => void;
  onPinSession: (id: string, pinned: boolean) => void;
  onRenameSession: (id: string, name: string) => void;
  onArchiveSession: (id: string, archived: boolean) => void;
  onDeleteSession: (id: string) => void;
  onCloneSession: (id: string) => void;
  spoilers: SessionSpoilersController;
}) {
  const [findOpen, setFindOpen] = useState(false);
  const [newOpen, setNewOpen] = useState(false);
  const [cwdInput, setCwdInput] = useState("");
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [menuId, setMenuId] = useState<string | null>(null);
  const [menuPos, setMenuPos] = useState<{ x: number; y: number } | null>(null);
  const [touchRevealedId, setTouchRevealedId] = useState<string | null>(null);
  const [focusedId, setFocusedId] = useState<string | null>(null);
  const menuRef = useRef<HTMLDivElement | null>(null);
  const searchInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    if (!open) {
      setTouchRevealedId(null);
      setFocusedId(null);
    }
  }, [open]);

  useLayoutEffect(() => {
    if (!menuId || !menuPos || !menuRef.current) return;
    const rect = menuRef.current.getBoundingClientRect();
    const maxX = Math.max(8, window.innerWidth - rect.width - 8);
    const maxY = Math.max(8, window.innerHeight - rect.height - 8);
    const clampedX = Math.min(Math.max(8, menuPos.x), maxX);
    const clampedY = Math.min(Math.max(8, menuPos.y), maxY);
    if (clampedX !== menuPos.x || clampedY !== menuPos.y) {
      setMenuPos({ x: clampedX, y: clampedY });
    }
  }, [menuId, menuPos]);

  useEffect(() => {
    if (!menuId) return;
    const onCaptureEscape = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        e.stopImmediatePropagation();
        setMenuId(null);
        setMenuPos(null);
      }
    };
    window.addEventListener("keydown", onCaptureEscape, true);
    return () => window.removeEventListener("keydown", onCaptureEscape, true);
  }, [menuId]);

  useEffect(() => {
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && (e.key.toLowerCase() === "k" || e.key.toLowerCase() === "p")) {
        e.preventDefault();
        onEnsureOpen?.();
        setFindOpen(true);
        requestAnimationFrame(() => searchInputRef.current?.focus());
      } else if (e.key === "Escape" && !e.defaultPrevented) {
        if (renamingId) {
          e.preventDefault();
          e.stopImmediatePropagation();
          setRenamingId(null);
        } else if (confirmDeleteId) {
          e.preventDefault();
          e.stopImmediatePropagation();
          setConfirmDeleteId(null);
        } else if (newOpen) {
          e.preventDefault();
          e.stopImmediatePropagation();
          setNewOpen(false);
        } else if (findOpen) {
          e.preventDefault();
          e.stopImmediatePropagation();
          if (searchQuery) onSearchChange("");
          else setFindOpen(false);
        } else if (open) {
          e.preventDefault();
          e.stopImmediatePropagation();
          onClose();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [confirmDeleteId, findOpen, newOpen, onClose, onEnsureOpen, onSearchChange, open, renamingId, searchQuery]);

  const trimmedQuery = searchQuery.trim().toLowerCase();
  const usingServerSearch = searchHits !== null && trimmedQuery.length >= SESSION_SEARCH_MIN_CHARS;
  const searching = findOpen && trimmedQuery.length > 0;

  const filteredSessions: SessionEntry[] = useMemo(() => {
    if (usingServerSearch) {
      return searchHits.map((h) => ({ meta: h.meta, snippet: h.snippet }));
    }
    return sessions
      .filter((s) =>
        trimmedQuery
          ? sessionTitle(s).toLowerCase().includes(trimmedQuery) ||
            s.cwd.toLowerCase().includes(trimmedQuery)
          : true,
      )
      .map((meta) => ({ meta }));
  }, [searchHits, sessions, trimmedQuery, usingServerSearch]);

  const statusRank = (status?: SessionStatusKind) =>
    status === "needs_input" ? 2 : status === "working" ? 1 : 0;

  const activeEntries = useMemo(
    () =>
      filteredSessions
        .filter((s) => statusRank(sessionStatuses[s.meta.id]) > 0)
        .sort((a, b) => {
          const diff =
            statusRank(sessionStatuses[b.meta.id]) - statusRank(sessionStatuses[a.meta.id]);
          return diff !== 0 ? diff : b.meta.updated_at_ms - a.meta.updated_at_ms;
        }),
    [filteredSessions, sessionStatuses],
  );
  const activeIds = useMemo(() => new Set(activeEntries.map((s) => s.meta.id)), [activeEntries]);
  const pinnedEntries = useMemo(
    () => filteredSessions.filter((s) => !activeIds.has(s.meta.id) && s.meta.pinned),
    [activeIds, filteredSessions],
  );
  const regularEntries = useMemo(
    () => filteredSessions.filter((s) => !activeIds.has(s.meta.id) && !s.meta.pinned),
    [activeIds, filteredSessions],
  );
  const activeGroups = useMemo(() => groupByCwd(activeEntries), [activeEntries]);
  const regularGroups = useMemo(() => groupByCwd(regularEntries), [regularEntries]);
  const listedIds = useMemo(() => new Set(sessions.map((s) => s.id)), [sessions]);

  const connColor =
    connectionState === "connected"
      ? "bg-ok"
      : connectionState === "reconnecting" || connectionState === "connecting"
        ? "bg-warn animate-pulse-dot"
        : "bg-faint";

  const openMenuAt = (id: string, x: number, y: number) => {
    const clampedX = Math.min(Math.max(8, x), Math.max(8, window.innerWidth - 180));
    const clampedY = Math.min(Math.max(8, y), Math.max(8, window.innerHeight - 300));
    setMenuId(id);
    setMenuPos({ x: clampedX, y: clampedY });
  };

  const menuTarget = menuId ? filteredSessions.find((e) => e.meta.id === menuId) : null;
  const menuIsArchived = menuTarget ? usingServerSearch && !listedIds.has(menuTarget.meta.id) : false;
  const menuIsSpoilered = menuTarget ? spoilers.isSpoilered(menuTarget.meta.id) : false;
  const spoilerSummary = spoilers.summaryFor(sessions.map((s) => s.id));

  const renderRow = (entry: SessionEntry, showFolderHint = false) => {
    const { meta, snippet } = entry;
    const isActive = meta.id === activeSessionId;
    const isArchivedHit = usingServerSearch && !listedIds.has(meta.id);
    const isSpoilered = spoilers.isSpoilered(meta.id);
    const status = sessionStatuses[meta.id];
    const titleText = sessionTitle(meta);
    const rightLabel =
      status === "needs_input" ? "needs you" : formatRelativeAge(meta.updated_at_ms);

    if (renamingId === meta.id) {
      return (
        <form
          key={meta.id}
          className="flex items-center gap-1 px-1.5 py-1"
          onSubmit={(e) => {
            e.preventDefault();
            onRenameSession(meta.id, renameDraft);
            setRenamingId(null);
          }}
        >
          <input
            autoFocus
            type="text"
            value={renameDraft}
            onChange={(e) => setRenameDraft(e.target.value)}
            aria-label="Session name"
            className="h-7 min-w-0 flex-1 rounded-sm border border-line2 bg-surface2 px-1.5 text-[16px] text-strong focus:border-focus focus:outline-none focus-visible:outline-none sm:text-[12.5px]"
          />
          <button
            type="submit"
            className="tap h-7 shrink-0 rounded-sm bg-accent px-2 text-[11px] font-semibold text-accent-ink"
          >
            Save
          </button>
          <button
            type="button"
            onClick={() => setRenamingId(null)}
            aria-label="Cancel rename"
            className="flex h-7 w-7 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
          >
            <XIcon size={12} />
          </button>
        </form>
      );
    }

    if (confirmDeleteId === meta.id) {
      return (
        <div
          key={meta.id}
          className="flex items-center gap-1.5 rounded-sm border border-danger/35 bg-danger-soft px-2 py-1"
        >
          <span className="mr-auto truncate text-[11.5px] text-danger">Delete?</span>
          <button
            type="button"
            onClick={() => setConfirmDeleteId(null)}
            className="tap h-6 rounded-sm border border-line2 bg-raised px-2 text-[11px] text-fg hover:bg-hover"
          >
            Cancel
          </button>
          <button
            type="button"
            onClick={() => {
              onDeleteSession(meta.id);
              setConfirmDeleteId(null);
            }}
            className="tap h-6 rounded-sm bg-danger px-2 text-[11px] font-semibold text-accent-ink"
          >
            Delete
          </button>
        </div>
      );
    }

    return (
      <div
        key={meta.id}
        data-menu-open={menuId === meta.id ? "true" : undefined}
        onContextMenu={(e) => {
          e.preventDefault();
          openMenuAt(meta.id, e.clientX, e.clientY);
        }}
        className={`group relative flex min-w-0 items-center rounded-sm transition-colors ${
          isActive ? "bg-sel text-strong" : "text-fg hover:bg-hover"
        }`}
      >
        <button
          type="button"
          onFocus={() => setFocusedId(meta.id)}
          onBlur={() => setFocusedId((prev) => (prev === meta.id ? null : prev))}
          onClick={() => {
            if (
              isSpoilered &&
              touchRevealedId !== meta.id &&
              typeof window !== "undefined" &&
              typeof window.matchMedia === "function" &&
              window.matchMedia("(hover: none)").matches
            ) {
              setTouchRevealedId(meta.id);
              return;
            }
            setTouchRevealedId(null);
            onOpenSession(meta.id);
            onClose();
          }}
          className={`flex min-w-0 flex-1 items-center gap-2 rounded-sm px-2 text-left ${
            snippet || showFolderHint ? "min-h-[38px] py-1" : "h-[38px] md:h-[28px]"
          }`}
        >
          <span className="flex w-[14px] shrink-0 items-center justify-center">
            <StatusGlyph status={status} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="flex items-center gap-1.5">
              <SpoilerText
                id={meta.id}
                text={titleText}
                spoilered={isSpoilered}
                revealedOverride={touchRevealedId === meta.id || focusedId === meta.id}
                cloudHeight={14}
                className={`truncate text-[13px] ${
                  isActive ? "font-medium text-strong" : "text-fg"
                } ${!isSpoilered && status === "working" ? "animate-pulse-title" : ""}`}
              />
              {meta.parent_session && (
                <GitBranchIcon size={11} className="shrink-0 text-dim" aria-label="Branched session" />
              )}
              {isArchivedHit && (
                <span className="shrink-0 rounded-xs border border-line px-1 font-mono text-[9.5px] text-dim">
                  archived
                </span>
              )}
            </span>
            {showFolderHint && (
              <span className="block truncate font-mono text-[10.5px] text-faint">
                {cwdBasename(meta.cwd)}
              </span>
            )}
            {snippet && <SnippetText snippet={snippet} />}
          </span>
          {rightLabel && (
            <span
              className={`row-age shrink-0 font-mono text-[11px] tabular-nums transition-opacity motion-reduce:transition-none ${
                status === "needs_input" ? "text-warn" : "text-faint"
              }`}
            >
              {rightLabel}
            </span>
          )}
        </button>

        <button
          type="button"
          data-open={menuId === meta.id ? "true" : undefined}
          aria-label={isSpoilered ? "Session actions for hidden title" : `Session actions for ${titleText}`}
          onClick={(e) => {
            e.stopPropagation();
            const r = e.currentTarget.getBoundingClientRect();
            openMenuAt(meta.id, r.right - 170, r.bottom + 4);
          }}
          className={`row-more tap mr-1 flex h-7 w-7 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-sel hover:text-strong md:absolute md:top-1/2 md:right-1 md:mr-0 md:h-6 md:w-6 md:-translate-y-1/2 ${
            isActive ? "md:bg-sel" : "md:bg-hover"
          }`}
        >
          <DotsThreeIcon size={16} />
        </button>
      </div>
    );
  };

  return (
    <>
      {open && (
        <div
          className="fixed inset-0 z-30 bg-[var(--scrim)] md:hidden"
          onClick={onClose}
          aria-hidden="true"
        />
      )}

      {menuTarget && menuPos && (
        <>
          <div
            className="fixed inset-0 z-50"
            onClick={() => {
              setMenuId(null);
              setMenuPos(null);
            }}
            aria-hidden="true"
          />
          <div
            ref={menuRef}
            role="menu"
            style={{ left: menuPos.x, top: menuPos.y }}
            className="popover-enter fixed z-50 max-h-[calc(100dvh-16px)] w-[172px] overflow-y-auto rounded-md border border-line2 bg-raised p-1 shadow-[var(--shadow-pop)]"
          >
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onPinSession(menuTarget.meta.id, !menuTarget.meta.pinned);
                setMenuId(null);
                setMenuPos(null);
              }}
              className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
            >
              {menuTarget.meta.pinned ? <PinOffIcon size={13} /> : <PinIcon size={13} />}
              <span>{menuTarget.meta.pinned ? "Unpin" : "Pin"}</span>
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setRenamingId(menuTarget.meta.id);
                setRenameDraft(menuTarget.meta.name ?? "");
                setMenuId(null);
                setMenuPos(null);
              }}
              className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
            >
              <PencilIcon size={13} />
              <span>Rename</span>
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onCloneSession(menuTarget.meta.id);
                setMenuId(null);
                setMenuPos(null);
              }}
              className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
            >
              <CopyIcon size={13} />
              <span>Clone</span>
            </button>
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                onArchiveSession(menuTarget.meta.id, !menuIsArchived);
                setMenuId(null);
                setMenuPos(null);
              }}
              className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
            >
              {menuIsArchived ? <UnarchiveIcon size={13} /> : <ArchiveIcon size={13} />}
              <span>{menuIsArchived ? "Unarchive" : "Archive"}</span>
            </button>
            <div className="my-1 border-t border-line" />
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                if (!menuIsSpoilered) {
                  setTouchRevealedId((prev) => (prev === menuTarget.meta.id ? null : prev));
                  setFocusedId((prev) => (prev === menuTarget.meta.id ? null : prev));
                }
                spoilers.toggleSpoiler(menuTarget.meta.id);
                setMenuId(null);
                setMenuPos(null);
              }}
              className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
            >
              {menuIsSpoilered ? <EyeIcon size={13} /> : <EyeOffIcon size={13} />}
              <span>{menuIsSpoilered ? "Reveal title" : "Hide title"}</span>
            </button>
            {!spoilerSummary.allSpoilered && (
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  setTouchRevealedId(null);
                  setFocusedId(null);
                  spoilers.spoilerAll();
                  setMenuId(null);
                  setMenuPos(null);
                }}
                className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
              >
                <EyeOffIcon size={13} />
                <span>Hide all titles</span>
              </button>
            )}
            {spoilerSummary.anySpoilered && (
              <button
                type="button"
                role="menuitem"
                onClick={() => {
                  spoilers.revealAll();
                  setMenuId(null);
                  setMenuPos(null);
                }}
                className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-fg hover:bg-hover hover:text-strong"
              >
                <EyeIcon size={13} />
                <span>Reveal all titles</span>
              </button>
            )}
            <div className="my-1 border-t border-line" />
            <button
              type="button"
              role="menuitem"
              onClick={() => {
                setConfirmDeleteId(menuTarget.meta.id);
                setMenuId(null);
                setMenuPos(null);
              }}
              className="flex h-8 w-full items-center gap-2 rounded-sm px-2 text-left text-[12px] text-danger hover:bg-danger-soft"
            >
              <TrashIcon size={13} />
              <span>Delete</span>
            </button>
          </div>
        </>
      )}

      <aside
        className={`drawer-slide fixed inset-y-0 left-0 z-40 flex w-[272px] max-w-[85vw] flex-col border-r border-line bg-side pt-[env(safe-area-inset-top)] pb-[env(safe-area-inset-bottom)] pl-[env(safe-area-inset-left)] md:static md:w-[240px] md:max-w-none md:translate-x-0 md:pt-0 md:pb-0 md:pl-0 ${
          open ? "translate-x-0" : "-translate-x-full"
        } ${desktopOpen ? "md:flex" : "md:hidden"}`}
      >
        {/* Mobile-only compact drawer header; Desktop opens straight on actions */}
        <div className="flex h-12 shrink-0 items-center gap-2 border-b border-line px-3 md:hidden">
          <PledMark size={20} />
          <div className="min-w-0 flex-1 truncate text-[13px] font-semibold text-strong">
            {activeHost ? hostDisplayName(activeHost) : "Pled Remote"}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
            aria-label="Close sidebar"
          >
            <XIcon size={16} />
          </button>
        </div>

        {/* Top actions matching Desktop shell/sidebar.rs */}
        <div className="space-y-0.5 p-2">
          <div className="flex items-center gap-1">
            <button
              type="button"
              disabled={connectionState !== "connected"}
              onClick={() => {
                const target =
                  sessions.find((s) => s.id === activeSessionId)?.cwd || knownCwds[0];
                if (target) {
                  onCreateSession(target);
                  onClose();
                } else {
                  setCwdInput("");
                  setNewOpen(true);
                }
              }}
              className="tap flex h-9 min-w-0 flex-1 items-center gap-2 rounded-sm px-2 text-left text-[13px] text-fg hover:bg-hover hover:text-strong disabled:opacity-45 md:h-7"
            >
              <PlusIcon size={14} className="shrink-0 text-dim" />
              <span className="truncate">New session</span>
            </button>
            <button
              type="button"
              disabled={connectionState !== "connected"}
              onClick={() => {
                setCwdInput((prev) => prev || knownCwds[0] || "");
                setNewOpen((v) => !v);
              }}
              title="New session in folder"
              aria-label="New session in folder"
              className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong disabled:opacity-45 md:h-7 md:w-7"
            >
              <FolderIcon size={14} />
            </button>
          </div>

          {findOpen ? (
            <div className="relative flex items-center">
              <SearchIcon
                size={13}
                className="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-faint"
              />
              <input
                ref={searchInputRef}
                autoFocus
                type="search"
                value={searchQuery}
                onChange={(e) => onSearchChange(e.target.value)}
                onKeyDown={(e) => {
                  if (e.key === "Escape") {
                    e.preventDefault();
                    e.stopPropagation();
                    if (searchQuery) onSearchChange("");
                    else setFindOpen(false);
                  }
                }}
                placeholder="Search sessions & archive…"
                className="h-9 w-full rounded-sm border border-line2 bg-surface2 pr-6 pl-6.5 text-[16px] text-strong placeholder:text-faint focus:border-focus focus:outline-none focus-visible:outline-none md:h-7 md:text-[11.5px]"
              />
              <button
                type="button"
                onClick={() => {
                  onSearchChange("");
                  setFindOpen(false);
                }}
                aria-label="Close search"
                className="absolute top-1/2 right-1 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded-sm text-faint hover:bg-hover hover:text-strong"
              >
                <XIcon size={12} />
              </button>
            </div>
          ) : (
            <button
              type="button"
              onClick={() => {
                setFindOpen(true);
                requestAnimationFrame(() => searchInputRef.current?.focus());
              }}
              className="tap flex h-9 w-full items-center gap-2 rounded-sm px-2 text-left text-[13px] text-fg hover:bg-hover hover:text-strong md:h-7"
            >
              <SearchIcon size={14} className="shrink-0 text-dim" />
              <span className="truncate">Find session</span>
              <span className="ml-auto hidden items-center gap-0.5 md:inline-flex" aria-hidden="true">
                <kbd className="rounded-xs border border-line bg-surface px-1 font-mono text-[9.5px] leading-4 text-faint">
                  Ctrl
                </kbd>
                <kbd className="rounded-xs border border-line bg-surface px-1 font-mono text-[9.5px] leading-4 text-faint">
                  P
                </kbd>
              </span>
            </button>
          )}
        </div>

        {newOpen && (
          <form
            className="mx-2 mb-2 rounded-md border border-line2 bg-surface p-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (cwdInput.trim()) {
                onCreateSession(cwdInput.trim());
                setNewOpen(false);
                onClose();
              }
            }}
          >
            <label className="block font-mono text-[10.5px] text-dim">
              Working directory on host
            </label>
            <input
              autoFocus
              type="text"
              value={cwdInput}
              onChange={(e) => setCwdInput(e.target.value)}
              placeholder="/path/to/project"
              className="mt-1 h-9 w-full rounded-sm border border-line2 bg-surface2 px-2 font-mono text-[16px] text-strong placeholder:text-faint focus:border-focus focus:outline-none focus-visible:outline-none md:h-7 md:text-[12px]"
            />
            {knownCwds.length > 0 && (
              <div className="mt-1.5 flex max-h-24 flex-wrap gap-1 overflow-y-auto">
                {knownCwds.map((cwd) => (
                  <button
                    key={cwd}
                    type="button"
                    onClick={() => setCwdInput(cwd)}
                    className="max-w-full truncate rounded-sm border border-line px-1.5 py-0.5 font-mono text-[10px] text-dim hover:border-line2 hover:bg-hover hover:text-strong"
                  >
                    {cwd}
                  </button>
                ))}
              </div>
            )}
            <div className="mt-2 flex justify-end gap-1.5">
              <button
                type="button"
                onClick={() => setNewOpen(false)}
                className="h-7 rounded-sm px-2 text-[11.5px] text-dim hover:bg-hover hover:text-strong"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={!cwdInput.trim()}
                className="h-7 rounded-sm bg-accent px-2.5 text-[11.5px] font-semibold text-accent-ink disabled:opacity-40"
              >
                Create
              </button>
            </div>
          </form>
        )}

        {/* Grouped session list */}
        <div className="min-h-0 flex-1 space-y-2 overflow-y-auto px-2 pb-3">
          {searchBusy && (
            <div className="px-2 py-1 font-mono text-[10.5px] text-dim">Searching host…</div>
          )}

          {searching ? (
            <div className="space-y-0.5">
              {filteredSessions.map((entry) => renderRow(entry, true))}
            </div>
          ) : (
            <>
              {activeGroups.map((group) => (
                <div key={`active-${group.cwd}`} className="space-y-0.5">
                  <div className="flex h-6 items-center gap-1.5 px-2 text-[11.5px] font-medium text-strong">
                    <FolderIcon size={13} className="shrink-0 text-accent-text" />
                    <span className="truncate">{group.label}</span>
                  </div>
                  {group.items.map((entry) => renderRow(entry))}
                </div>
              ))}

              {pinnedEntries.length > 0 && (
                <div className="space-y-0.5">
                  <div className="flex h-6 items-center gap-1.5 px-2 text-[11.5px] font-medium text-dim">
                    <PinIcon size={12} className="shrink-0 text-faint" />
                    <span>Pinned</span>
                  </div>
                  {pinnedEntries.map((entry) => renderRow(entry, true))}
                </div>
              )}

              {regularGroups.map((group) => (
                <div key={group.cwd} className="space-y-0.5">
                  <div className="flex h-6 items-center gap-1.5 px-2 text-[11.5px] font-medium text-dim">
                    <FolderIcon size={13} className="shrink-0 text-faint" />
                    <span className="truncate">{group.label}</span>
                  </div>
                  {group.items.map((entry) => renderRow(entry))}
                </div>
              ))}
            </>
          )}

          {filteredSessions.length === 0 && (
            <div className="px-2 py-6 text-center text-[12px] text-faint">
              {connectionState !== "connected"
                ? "Connect to a host to browse sessions."
                : trimmedQuery
                  ? "No matching sessions."
                  : "No sessions yet."}
            </div>
          )}
        </div>

        {/* Footer matching Desktop sidebar.rs:236 */}
        <div className="flex h-9 shrink-0 items-center gap-1 border-t border-line px-2">
          <button
            type="button"
            onClick={onOpenHostModal}
            className="tap flex h-7 min-w-0 flex-1 items-center gap-2 rounded-sm px-2 text-left hover:bg-hover"
          >
            <span className={`h-[7px] w-[7px] shrink-0 rounded-full ${connColor}`} />
            <span className="truncate font-mono text-[11px] text-dim">
              {activeHost
                ? `${hostDisplayName(activeHost)} · ${formatFingerprint(activeHost.roomId, 1)}`
                : "No host · pair"}
            </span>
          </button>
          <button
            type="button"
            onClick={() => {
              onOpenSettings();
              onClose();
            }}
            aria-label="Open settings"
            title="Settings"
            className="tap flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
          >
            <SettingsIcon size={14} />
          </button>
        </div>
      </aside>
    </>
  );
}
