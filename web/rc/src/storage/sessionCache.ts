import type { SessionMeta, TranscriptItem } from "../protocol/types";

export const MAX_CACHED_SESSIONS = 20;
export const MAX_CACHED_ITEMS_PER_SESSION = 80;
const MAX_ITEM_TEXT_CHARS = 65_536;
const INDEX_KEY = "pled.rc.session_cache.v1.index";
const ENTRY_PREFIX = "pled.rc.session_cache.v1.entry:";

export interface CachedSessionEntry {
  hostId: string;
  sessionId: string;
  savedAtMs: number;
  hasMoreHistory: boolean;
  meta: SessionMeta;
  transcript: TranscriptItem[];
}

interface CacheIndexItem {
  key: string;
  hostId: string;
  sessionId: string;
  savedAtMs: number;
}

function entryKey(hostId: string, sessionId: string): string {
  return `${hostId}:${sessionId}`;
}

function storage(): Storage | null {
  try {
    return typeof localStorage !== "undefined" ? localStorage : null;
  } catch {
    return null;
  }
}

function readIndex(store: Storage): CacheIndexItem[] {
  try {
    const raw = store.getItem(INDEX_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? (parsed as CacheIndexItem[]) : [];
  } catch {
    return [];
  }
}

function writeIndex(store: Storage, index: CacheIndexItem[]): void {
  try {
    store.setItem(INDEX_KEY, JSON.stringify(index));
  } catch {
    // Ignore quota errors on index write; entries remain best-effort.
  }
}

function trimItem(item: TranscriptItem): TranscriptItem {
  if ("text" in item && typeof item.text === "string" && item.text.length > MAX_ITEM_TEXT_CHARS) {
    return { ...item, text: item.text.slice(0, MAX_ITEM_TEXT_CHARS) };
  }
  if (
    item.kind === "tool_call" &&
    typeof item.preview === "string" &&
    item.preview.length > MAX_ITEM_TEXT_CHARS
  ) {
    return { ...item, preview: item.preview.slice(0, MAX_ITEM_TEXT_CHARS) };
  }
  if (
    item.kind === "bash_command" &&
    typeof item.output === "string" &&
    item.output.length > MAX_ITEM_TEXT_CHARS
  ) {
    return { ...item, output: item.output.slice(0, MAX_ITEM_TEXT_CHARS), truncated: true };
  }
  return item;
}

export function loadCachedSession(hostId: string, sessionId: string): CachedSessionEntry | null {
  const store = storage();
  if (!store || !hostId || !sessionId) return null;
  const k = entryKey(hostId, sessionId);
  try {
    const raw = store.getItem(ENTRY_PREFIX + k);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as CachedSessionEntry;
    if (
      !parsed ||
      parsed.hostId !== hostId ||
      parsed.sessionId !== sessionId ||
      !Array.isArray(parsed.transcript) ||
      !parsed.meta
    ) {
      store.removeItem(ENTRY_PREFIX + k);
      return null;
    }
    return parsed;
  } catch {
    try {
      store.removeItem(ENTRY_PREFIX + k);
    } catch {
      // ignore
    }
    return null;
  }
}

export function saveCachedSession(entry: CachedSessionEntry): void {
  const store = storage();
  if (!store || !entry.hostId || !entry.sessionId) return;
  const sorted = [...entry.transcript].sort((a, b) => a.seq - b.seq);
  const trimmedCount = Math.max(0, sorted.length - MAX_CACHED_ITEMS_PER_SESSION);
  const tail = (trimmedCount > 0 ? sorted.slice(trimmedCount) : sorted).map(trimItem);
  const payload: CachedSessionEntry = {
    ...entry,
    hasMoreHistory: entry.hasMoreHistory || trimmedCount > 0,
    transcript: tail,
  };
  const serialized = JSON.stringify(payload);
  const k = entryKey(entry.hostId, entry.sessionId);

  let index = readIndex(store).filter((it) => it.key !== k);
  index.push({
    key: k,
    hostId: entry.hostId,
    sessionId: entry.sessionId,
    savedAtMs: entry.savedAtMs,
  });
  index.sort((a, b) => a.savedAtMs - b.savedAtMs);
  while (index.length > MAX_CACHED_SESSIONS) {
    const oldest = index.shift()!;
    try {
      store.removeItem(ENTRY_PREFIX + oldest.key);
    } catch {
      // ignore
    }
  }

  for (let attempt = 0; attempt < 4; attempt++) {
    try {
      store.setItem(ENTRY_PREFIX + k, serialized);
      writeIndex(store, index);
      return;
    } catch {
      if (index.length <= 1) return;
      const oldest = index.shift()!;
      if (oldest.key !== k) {
        try {
          store.removeItem(ENTRY_PREFIX + oldest.key);
        } catch {
          // ignore
        }
      }
    }
  }
}

export function removeCachedSession(hostId: string, sessionId: string): void {
  const store = storage();
  if (!store || !hostId || !sessionId) return;
  const k = entryKey(hostId, sessionId);
  try {
    store.removeItem(ENTRY_PREFIX + k);
  } catch {
    // ignore
  }
  const index = readIndex(store).filter((it) => it.key !== k);
  writeIndex(store, index);
}

export function clearCachedSessionsForHost(hostId: string): void {
  const store = storage();
  if (!store || !hostId) return;
  const index = readIndex(store);
  const keep: CacheIndexItem[] = [];
  for (const item of index) {
    if (item.hostId === hostId) {
      try {
        store.removeItem(ENTRY_PREFIX + item.key);
      } catch {
        // ignore
      }
    } else {
      keep.push(item);
    }
  }
  writeIndex(store, keep);
}
