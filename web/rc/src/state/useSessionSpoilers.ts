import { useCallback, useEffect, useState } from "react";

export const SESSION_SPOILERS_STORAGE_KEY = "pled.rc.sessionSpoilers.v1";

export interface SessionSpoilerState {
  all: boolean;
  ids: string[];
  revealedIds: string[];
}

export interface SpoilerSummary {
  anySpoilered: boolean;
  allSpoilered: boolean;
}

export const DEFAULT_SESSION_SPOILER_STATE: SessionSpoilerState = {
  all: false,
  ids: [],
  revealedIds: [],
};

function dedupeStrings(raw: unknown): string[] {
  if (!Array.isArray(raw)) return [];
  const seen = new Set<string>();
  const out: string[] = [];
  for (const item of raw) {
    if (typeof item === "string" && item.length > 0 && !seen.has(item)) {
      seen.add(item);
      out.push(item);
    }
  }
  return out;
}

export function parseSessionSpoilerState(raw: string | null): SessionSpoilerState {
  if (!raw) return DEFAULT_SESSION_SPOILER_STATE;
  try {
    const parsed = JSON.parse(raw) as Partial<SessionSpoilerState> | null;
    if (!parsed || typeof parsed !== "object") return DEFAULT_SESSION_SPOILER_STATE;
    return {
      all: Boolean(parsed.all),
      ids: dedupeStrings(parsed.ids),
      revealedIds: dedupeStrings(parsed.revealedIds),
    };
  } catch {
    return DEFAULT_SESSION_SPOILER_STATE;
  }
}

export function isSessionSpoilered(state: SessionSpoilerState, sessionId: string): boolean {
  if (state.revealedIds.includes(sessionId)) return false;
  return state.all || state.ids.includes(sessionId);
}

export function summarizeSpoilers(
  state: SessionSpoilerState,
  sessionIds: readonly string[],
): SpoilerSummary {
  const anySpoilered =
    state.all || sessionIds.some((id) => isSessionSpoilered(state, id));
  const allSpoilered =
    sessionIds.length === 0
      ? state.all
      : sessionIds.every((id) => isSessionSpoilered(state, id));
  return { anySpoilered, allSpoilered };
}

export function applyToggleSpoiler(
  state: SessionSpoilerState,
  sessionId: string,
): SessionSpoilerState {
  const currentlySpoilered = isSessionSpoilered(state, sessionId);
  return currentlySpoilered
    ? applyRevealSession(state, sessionId)
    : applySpoilerSession(state, sessionId);
}

export function applySpoilerSession(
  state: SessionSpoilerState,
  sessionId: string,
): SessionSpoilerState {
  const revealedIds = state.revealedIds.filter((id) => id !== sessionId);
  if (state.all) {
    return revealedIds.length === state.revealedIds.length ? state : { ...state, revealedIds };
  }
  const ids = state.ids.includes(sessionId) ? state.ids : [...state.ids, sessionId];
  return { all: false, ids, revealedIds };
}

export function applyRevealSession(
  state: SessionSpoilerState,
  sessionId: string,
): SessionSpoilerState {
  const ids = state.ids.filter((id) => id !== sessionId);
  if (!state.all) {
    return ids.length === state.ids.length ? state : { ...state, ids };
  }
  const revealedIds = state.revealedIds.includes(sessionId)
    ? state.revealedIds
    : [...state.revealedIds, sessionId];
  return { all: true, ids, revealedIds };
}

export function applySetAllSpoilers(all: boolean): SessionSpoilerState {
  return { all, ids: [], revealedIds: [] };
}

function readStoredState(): SessionSpoilerState {
  try {
    if (typeof localStorage === "undefined") return DEFAULT_SESSION_SPOILER_STATE;
    return parseSessionSpoilerState(localStorage.getItem(SESSION_SPOILERS_STORAGE_KEY));
  } catch {
    return DEFAULT_SESSION_SPOILER_STATE;
  }
}

export interface SessionSpoilersController {
  state: SessionSpoilerState;
  isSpoilered: (sessionId: string) => boolean;
  summaryFor: (sessionIds: readonly string[]) => SpoilerSummary;
  toggleSpoiler: (sessionId: string) => void;
  spoilerSession: (sessionId: string) => void;
  revealSession: (sessionId: string) => void;
  setAllSpoilers: (all: boolean) => void;
  spoilerAll: () => void;
  revealAll: () => void;
}

export function useSessionSpoilers(): SessionSpoilersController {
  const [state, setState] = useState<SessionSpoilerState>(readStoredState);

  useEffect(() => {
    try {
      localStorage.setItem(SESSION_SPOILERS_STORAGE_KEY, JSON.stringify(state));
    } catch {
      // Ignore storage quota or private-mode failures.
    }
  }, [state]);

  const isSpoilered = useCallback(
    (sessionId: string) => isSessionSpoilered(state, sessionId),
    [state],
  );
  const summaryFor = useCallback(
    (sessionIds: readonly string[]) => summarizeSpoilers(state, sessionIds),
    [state],
  );
  const toggleSpoiler = useCallback(
    (sessionId: string) => setState((prev) => applyToggleSpoiler(prev, sessionId)),
    [],
  );
  const spoilerSession = useCallback(
    (sessionId: string) => setState((prev) => applySpoilerSession(prev, sessionId)),
    [],
  );
  const revealSession = useCallback(
    (sessionId: string) => setState((prev) => applyRevealSession(prev, sessionId)),
    [],
  );
  const setAllSpoilers = useCallback((all: boolean) => {
    setState(applySetAllSpoilers(all));
  }, []);
  const spoilerAll = useCallback(() => setState(applySetAllSpoilers(true)), []);
  const revealAll = useCallback(() => setState(applySetAllSpoilers(false)), []);

  return {
    state,
    isSpoilered,
    summaryFor,
    toggleSpoiler,
    spoilerSession,
    revealSession,
    setAllSpoilers,
    spoilerAll,
    revealAll,
  };
}
