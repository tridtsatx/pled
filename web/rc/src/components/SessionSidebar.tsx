import { useState } from "react";
import {
  Archive,
  ArrowCounterClockwise,
  Copy,
  Folder,
  Gear,
  GitBranch,
  MagnifyingGlass,
  PencilSimple,
  Plus,
  PushPin,
  PushPinSlash,
  Trash,
  X,
} from "@phosphor-icons/react";
import type { ConnectionState } from "../net/noiseClient";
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

function StatusDot({ status }: { status?: SessionStatusKind }) {
  if (status === "needs_input") {
    return <span className="h-2 w-2 shrink-0 rounded-full bg-warn" title="Needs input" />;
  }
  if (status === "working") {
    return <PledBrailleSpinner size={11} className="shrink-0 text-accent-text" />;
  }
  if (status === "done") {
    return <span className="h-2 w-2 shrink-0 rounded-full bg-ok" title="Done" />;
  }
  return <span className="h-2 w-2 shrink-0 rounded-full bg-line2" />;
}

export function SessionSidebar({
  open,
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
}: {
  open: boolean;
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
}) {
  const [newOpen, setNewOpen] = useState(false);
  const [cwdInput, setCwdInput] = useState("");
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);
  const [showArchivedHint, setShowArchivedHint] = useState(false);

  const trimmedQuery = searchQuery.trim().toLowerCase();
  const usingServerSearch = searchHits !== null && trimmedQuery.length >= SESSION_SEARCH_MIN_CHARS;

  const filteredSessions = usingServerSearch
    ? searchHits.map((h) => ({ meta: h.meta, snippet: h.snippet }))
    : sessions
        .filter((s) =>
          trimmedQuery
            ? sessionTitle(s).toLowerCase().includes(trimmedQuery) ||
              s.cwd.toLowerCase().includes(trimmedQuery)
            : true,
        )
        .map((meta) => ({ meta, snippet: undefined }));

  const statusRank = (status?: SessionStatusKind) =>
    status === "needs_input" ? 2 : status === "working" ? 1 : 0;

  const active = filteredSessions
    .filter((s) => statusRank(sessionStatuses[s.meta.id]) > 0)
    .sort((a, b) => {
      const diff = statusRank(sessionStatuses[b.meta.id]) - statusRank(sessionStatuses[a.meta.id]);
      return diff !== 0 ? diff : b.meta.updated_at_ms - a.meta.updated_at_ms;
    });
  const activeIds = new Set(active.map((s) => s.meta.id));
  const pinned = filteredSessions.filter((s) => !activeIds.has(s.meta.id) && s.meta.pinned);
  const regular = filteredSessions.filter((s) => !activeIds.has(s.meta.id) && !s.meta.pinned);
  const listedIds = new Set(sessions.map((s) => s.id));

  const connColor =
    connectionState === "connected"
      ? "bg-ok"
      : connectionState === "reconnecting" || connectionState === "connecting"
        ? "bg-warn animate-pulse-dot"
        : "bg-danger";

  const renderRow = (entry: { meta: SessionMeta; snippet?: string }) => {
    const { meta, snippet } = entry;
    const isActive = meta.id === activeSessionId;
    const isArchivedHit = usingServerSearch && !listedIds.has(meta.id);

    return (
      <div
        key={meta.id}
        className={`group rounded-sm border px-2 py-1.5 transition-colors ${
          isActive
            ? "border-line2 bg-sel text-strong"
            : "border-transparent hover:bg-hover"
        }`}
      >
        {renamingId === meta.id ? (
          <form
            className="flex items-center gap-1"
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
              className="h-7 min-w-0 flex-1 rounded-sm border border-line2 bg-surface2 px-1.5 text-[12px] text-strong"
            />
            <button
              type="submit"
              className="h-7 rounded-md bg-accent px-2 text-[11px] font-semibold text-accent-ink"
            >
              Save
            </button>
            <button
              type="button"
              onClick={() => setRenamingId(null)}
              aria-label="Cancel rename"
              className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
            >
              <X size={12} />
            </button>
          </form>
        ) : (
          <>
            <button
              type="button"
              onClick={() => {
                onOpenSession(meta.id);
                onClose();
              }}
              className="flex w-full items-start gap-2 text-left"
            >
              <span className="mt-1.5">
                <StatusDot status={sessionStatuses[meta.id]} />
              </span>
              <div className="min-w-0 flex-1">
                <div className="flex items-center gap-1.5">
                  <span className="truncate text-[13px] font-medium text-strong">
                    {sessionTitle(meta)}
                  </span>
                  {sessionStatuses[meta.id] === "needs_input" && (
                    <span className="ml-auto shrink-0 font-mono text-[10px] text-warn">
                      needs you
                    </span>
                  )}
                  {meta.parent_session && (
                    <span
                      title={`Branched from ${meta.parent_session}${
                        meta.branched_from_seq != null ? ` @ #${meta.branched_from_seq}` : ""
                      }`}
                      className="inline-flex shrink-0 items-center gap-0.5 rounded-sm border border-accent-line bg-accent-soft px-1 font-mono text-[10px] text-accent-text"
                    >
                      <GitBranch size={9} />
                      branch
                    </span>
                  )}
                  {isArchivedHit && (
                    <span className="shrink-0 rounded-sm border border-line px-1 font-mono text-[10px] text-dim">
                      archived
                    </span>
                  )}
                </div>
                <div className="truncate font-mono text-[10.5px] text-faint">
                  {meta.cwd.split("/").slice(-2).join("/") || meta.cwd}
                </div>
                {snippet && <SnippetText snippet={snippet} />}
              </div>
            </button>

            {confirmDeleteId === meta.id ? (
              <div className="mt-2 flex items-center justify-end gap-1.5 border-t border-line pt-1.5">
                <span className="mr-auto text-[11px] text-danger">Delete forever?</span>
                <button
                  type="button"
                  onClick={() => setConfirmDeleteId(null)}
                  className="h-6 rounded-md border border-line2 px-2 text-[11px] text-fg hover:bg-hover"
                >
                  Cancel
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onDeleteSession(meta.id);
                    setConfirmDeleteId(null);
                  }}
                  className="h-6 rounded-md bg-danger px-2 text-[11px] font-semibold text-accent-ink"
                >
                  Delete
                </button>
              </div>
            ) : (
              <div className="mt-1 flex items-center gap-0.5 opacity-75 sm:opacity-0 sm:transition-opacity sm:group-hover:opacity-100 focus-within:opacity-100">
                <button
                  type="button"
                  title={meta.pinned ? "Unpin" : "Pin"}
                  aria-label={meta.pinned ? "Unpin session" : "Pin session"}
                  onClick={() => onPinSession(meta.id, !meta.pinned)}
                  className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
                >
                  {meta.pinned ? <PushPinSlash size={12} /> : <PushPin size={12} />}
                </button>
                <button
                  type="button"
                  title="Rename"
                  aria-label="Rename session"
                  onClick={() => {
                    setRenamingId(meta.id);
                    setRenameDraft(meta.name ?? "");
                  }}
                  className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
                >
                  <PencilSimple size={12} />
                </button>
                <button
                  type="button"
                  title="Clone session"
                  aria-label="Clone session"
                  onClick={() => onCloneSession(meta.id)}
                  className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
                >
                  <Copy size={12} />
                </button>
                <button
                  type="button"
                  title={isArchivedHit ? "Unarchive" : "Archive"}
                  aria-label={isArchivedHit ? "Unarchive session" : "Archive session"}
                  onClick={() => onArchiveSession(meta.id, !isArchivedHit)}
                  className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
                >
                  {isArchivedHit ? <ArrowCounterClockwise size={12} /> : <Archive size={12} />}
                </button>
                <button
                  type="button"
                  title="Delete"
                  aria-label="Delete session"
                  onClick={() => setConfirmDeleteId(meta.id)}
                  className="ml-auto flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-danger-soft hover:text-danger"
                >
                  <Trash size={12} />
                </button>
              </div>
            )}
          </>
        )}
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
      <aside
        className={`fixed inset-y-0 left-0 z-40 flex w-[272px] flex-col border-r border-line bg-side transition-transform md:static md:w-[240px] md:translate-x-0 ${
          open ? "translate-x-0" : "-translate-x-full"
        }`}
      >
        <div className="flex h-10 shrink-0 items-center gap-2 border-b border-line px-3">
          <PledMark size={20} />
          <div className="min-w-0 flex-1">
            <div className="truncate text-[13px] font-semibold leading-tight text-strong">Pled Remote</div>
          </div>
          <button
            type="button"
            onClick={onClose}
            className="flex h-6 w-6 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong md:hidden"
            aria-label="Close sidebar"
          >
            <X size={15} />
          </button>
        </div>

        <div className="border-b border-line p-2">
          <button
            type="button"
            onClick={onOpenHostModal}
            className="tap flex w-full items-center gap-2 rounded-md border border-line bg-surface px-2.5 py-1.5 text-left hover:border-line2 hover:bg-hover"
          >
            <span className={`h-2 w-2 shrink-0 rounded-full ${connColor}`} />
            <div className="min-w-0 flex-1">
              <div className="truncate text-[12.5px] font-medium text-strong">
                {activeHost ? hostDisplayName(activeHost) : "No host selected"}
              </div>
              <div className="truncate font-mono text-[10px] text-faint">
                {activeHost
                  ? `${formatFingerprint(activeHost.roomId, 2)}${activeHost.ephemeral ? " · ephemeral" : ""}`
                  : "Click to pair host"}
              </div>
            </div>
          </button>
        </div>

        <div className="flex items-center gap-1.5 px-2 pt-2">
          <div className="relative min-w-0 flex-1">
            <MagnifyingGlass
              size={13}
              className="pointer-events-none absolute top-1/2 left-2 -translate-y-1/2 text-faint"
            />
            <input
              type="search"
              value={searchQuery}
              onChange={(e) => onSearchChange(e.target.value)}
              placeholder="Search sessions…"
              className="h-7 w-full rounded-sm border border-line2 bg-surface2 pr-2 pl-7 text-[12px] text-strong placeholder:text-faint"
            />
          </div>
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
            title="New session"
            aria-label="New session"
            className="tap flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-line2 bg-transparent text-fg hover:border-faint hover:bg-hover hover:text-strong disabled:opacity-40"
          >
            <Plus size={14} />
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
            className="tap flex h-7 w-7 shrink-0 items-center justify-center rounded-md border border-line2 bg-transparent text-dim hover:border-faint hover:bg-hover hover:text-strong disabled:opacity-40"
          >
            <Folder size={13} />
          </button>
        </div>

        {newOpen && (
          <form
            className="mx-2 mt-2 rounded-md border border-line2 bg-surface p-2"
            onSubmit={(e) => {
              e.preventDefault();
              if (cwdInput.trim()) {
                onCreateSession(cwdInput.trim());
                setNewOpen(false);
                onClose();
              }
            }}
          >
            <label className="block font-mono text-[10.5px] text-dim">Working directory on host</label>
            <input
              autoFocus
              type="text"
              value={cwdInput}
              onChange={(e) => setCwdInput(e.target.value)}
              placeholder="/path/to/project"
              className="mt-1 h-7 w-full rounded-sm border border-line2 bg-surface2 px-2 font-mono text-[11.5px] text-strong placeholder:text-faint"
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
                className="h-6 rounded-md px-2 text-[11px] text-dim hover:bg-hover hover:text-strong"
              >
                Cancel
              </button>
              <button
                type="submit"
                disabled={!cwdInput.trim()}
                className="h-6 rounded-md bg-accent px-2.5 text-[11px] font-semibold text-accent-ink disabled:opacity-40"
              >
                Create
              </button>
            </div>
          </form>
        )}

        <div className="mt-2 flex-1 space-y-3 overflow-y-auto px-2 pb-3">
          {searchBusy && (
            <div className="px-2 font-mono text-[10.5px] text-dim">Searching host…</div>
          )}

          {active.length > 0 && (
            <div className="space-y-0.5">
              <div className="flex items-center gap-1.5 px-1.5 pb-0.5 text-[11px] font-medium text-strong">
                <span className="h-1.5 w-1.5 rounded-full bg-accent-text" />
                <span>Active · {active.length}</span>
              </div>
              {active.map(renderRow)}
            </div>
          )}

          {pinned.length > 0 && (
            <div className="space-y-0.5">
              <div className="px-1.5 pb-0.5 text-[11px] font-medium text-faint">
                Pinned
              </div>
              {pinned.map(renderRow)}
            </div>
          )}

          <div className="space-y-0.5">
            {regular.length > 0 && (
              <div className="px-1.5 pb-0.5 text-[11px] font-medium text-faint">
                {usingServerSearch ? `Search results (${filteredSessions.length})` : "Sessions"}
              </div>
            )}
            {regular.map(renderRow)}
          </div>

          {filteredSessions.length === 0 && (
            <div className="px-2 py-6 text-center text-[12px] text-dim">
              {connectionState !== "connected"
                ? "Connect to a host to browse sessions."
                : searchQuery.trim()
                  ? "No matching sessions."
                  : "No active sessions yet."}
            </div>
          )}
        </div>

        <div className="space-y-1.5 border-t border-line px-3 py-2">
          <button
            type="button"
            onClick={() => {
              onOpenSettings();
              onClose();
            }}
            className="flex w-full items-center gap-1.5 rounded-sm py-0.5 text-[11.5px] text-dim hover:text-strong"
          >
            <Gear size={13} />
            <span>Settings</span>
          </button>
          <button
            type="button"
            onClick={() => setShowArchivedHint((v) => !v)}
            className="flex w-full items-center justify-between text-[11px] text-dim hover:text-fg"
          >
            <span className="inline-flex items-center gap-1.5">
              <Archive size={12} />
              Archived sessions
            </span>
            <span>{showArchivedHint ? "hide" : "how?"}</span>
          </button>
          {showArchivedHint && (
            <p className="mt-1.5 text-[11px] leading-relaxed text-dim">
              Search 3+ characters above to find archived sessions on the host and restore them.
            </p>
          )}
        </div>
      </aside>
    </>
  );
}
