import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { WasmNoiseClient, type ConnectionStatusInfo } from "../net/noiseClient";
import {
  SESSION_SEARCH_MIN_CHARS,
  type DaemonEvent,
  type Effort,
  type FileAttachment,
  type ModelInfo,
  type ModelRoute,
  type PermissionDecision,
  type QuestionAnswer,
  type SessionMeta,
  type SessionSearchHit,
  type SessionStatusKind,
  type WebAllowedMode,
} from "../protocol/types";
import { consumePairDeepLink } from "../security/pairing";
import {
  clearCachedSessionsForHost,
  loadCachedSession,
  removeCachedSession,
  saveCachedSession,
} from "../storage/sessionCache";
import {
  HostVault,
  type HostMetadata,
  type VaultStorageInfo,
} from "../storage/vault";
import {
  applySessionEvent,
  prependHistoryItems,
  reconcileSessionSnapshot,
  snapshotToSessionState,
  type SessionViewState,
} from "./sessionReducer";
import { planUploadQueue, removeSentUploads } from "./uploadHelpers";
import { loadAppearanceSettings } from "./useAppearanceSettings";

const INITIAL_HISTORY_CHUNK = 40;
const OLDER_HISTORY_CHUNK = 40;

function emptyUsage() {
  return {
    input: 0,
    output: 0,
    reasoning: 0,
    cache_read: 0,
    cache_write: 0,
    turns: 0,
    warm_pings: 0,
    context_tokens: 0,
    started_at_ms: 0,
    last_activity_ms: 0,
  };
}

export interface ToastMessage {
  id: string;
  level: "info" | "success" | "warn" | "error";
  title: string;
  detail?: string;
}

export interface PendingUpload {
  id: string;
  name: string;
  size: number;
  uploaded: number;
  status: "uploading" | "done" | "error";
  error?: string;
  attachment?: Extract<FileAttachment, { kind: "upload" }>;
  controller: AbortController;
}

export function useRemoteApp() {
  const vaultRef = useRef<HostVault | null>(null);
  if (!vaultRef.current) {
    vaultRef.current = new HostVault();
  }
  const clientRef = useRef<WasmNoiseClient | null>(null);
  const activeSessionRef = useRef<string | null>(null);
  const activeHostIdRef = useRef<string | null>(null);
  const activeSessionStateRef = useRef<SessionViewState | null>(null);
  const sessionsRef = useRef<SessionMeta[]>([]);
  const cacheSaveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const toastTimersRef = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map());
  const toastMetaRef = useRef<Map<string, { remainingMs: number; startedAt: number }>>(new Map());

  const [hosts, setHosts] = useState<HostMetadata[]>([]);
  const [vaultInfo, setVaultInfo] = useState<VaultStorageInfo>({
    persistent: true,
    mode: "indexeddb-aes-gcm",
  });
  const [activeHostId, setActiveHostId] = useState<string | null>(null);
  const [connection, setConnection] = useState<ConnectionStatusInfo>({
    state: "disconnected",
    attempt: 0,
  });

  const [sessions, setSessions] = useState<SessionMeta[]>([]);
  const [sessionStatuses, setSessionStatuses] = useState<Record<string, SessionStatusKind>>({});
  const [searchQuery, setSearchQuery] = useState("");
  const [searchHits, setSearchHits] = useState<SessionSearchHit[] | null>(null);
  const [searchBusy, setSearchBusy] = useState(false);

  const [models, setModels] = useState<ModelInfo[]>([]);
  const [activeSession, setActiveSession] = useState<SessionViewState | null>(null);
  const [composerDraft, setComposerDraft] = useState("");
  const [uploads, setUploads] = useState<PendingUpload[]>([]);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);
  const [pendingDeepLinkCode, setPendingDeepLinkCode] = useState<string | null>(null);
  const [hostModalOpen, setHostModalOpen] = useState(false);
  const [hostError, setHostError] = useState<string | null>(null);
  const [taskOutputs, setTaskOutputs] = useState<
    Record<string, { lines: string[]; totalLines: number; loading: boolean }>
  >({});

  activeHostIdRef.current = activeHostId;
  activeSessionStateRef.current = activeSession;
  sessionsRef.current = sessions;

  const persistSessionState = useCallback(
    (hostId: string | null, state: SessionViewState | null) => {
      if (!hostId || !state || state.syncing) return;
      saveCachedSession({
        hostId,
        sessionId: state.meta.id,
        savedAtMs: Date.now(),
        hasMoreHistory: state.hasMoreHistory,
        meta: state.meta,
        transcript: state.transcript,
      });
    },
    [],
  );

  const flushCacheSave = useCallback(() => {
    if (cacheSaveTimerRef.current) {
      clearTimeout(cacheSaveTimerRef.current);
      cacheSaveTimerRef.current = null;
    }
    persistSessionState(activeHostIdRef.current, activeSessionStateRef.current);
  }, [persistSessionState]);

  const scheduleCacheSave = useCallback(() => {
    if (cacheSaveTimerRef.current) clearTimeout(cacheSaveTimerRef.current);
    cacheSaveTimerRef.current = setTimeout(() => {
      cacheSaveTimerRef.current = null;
      persistSessionState(activeHostIdRef.current, activeSessionStateRef.current);
    }, 1500);
  }, [persistSessionState]);

  const clearToastTimer = useCallback((id: string) => {
    const timer = toastTimersRef.current.get(id);
    if (timer) {
      clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
  }, []);

  const scheduleToastTimer = useCallback(
    (id: string, delayMs: number) => {
      clearToastTimer(id);
      toastMetaRef.current.set(id, { remainingMs: delayMs, startedAt: Date.now() });
      const timer = setTimeout(() => {
        toastTimersRef.current.delete(id);
        toastMetaRef.current.delete(id);
        setToasts((prev) => prev.filter((t) => t.id !== id));
      }, delayMs);
      toastTimersRef.current.set(id, timer);
    },
    [clearToastTimer],
  );

  const pushToast = useCallback(
    (level: ToastMessage["level"], title: string, detail?: string) => {
      const id = `t_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
      const ttl = level === "warn" || level === "error" ? 7000 : 3500;
      setToasts((prev) => {
        const dropped = prev.length >= 2 ? prev.slice(0, prev.length - 1) : [];
        for (const old of dropped) {
          clearToastTimer(old.id);
          toastMetaRef.current.delete(old.id);
        }
        return [...prev.slice(-1), { id, level, title, detail }];
      });
      scheduleToastTimer(id, ttl);
    },
    [clearToastTimer, scheduleToastTimer],
  );

  const dismissToast = useCallback(
    (id: string) => {
      clearToastTimer(id);
      toastMetaRef.current.delete(id);
      setToasts((prev) => prev.filter((t) => t.id !== id));
    },
    [clearToastTimer],
  );

  const pauseToast = useCallback(
    (id: string) => {
      const meta = toastMetaRef.current.get(id);
      if (!meta || !toastTimersRef.current.has(id)) return;
      const elapsed = Date.now() - meta.startedAt;
      toastMetaRef.current.set(id, {
        remainingMs: Math.max(0, meta.remainingMs - elapsed),
        startedAt: Date.now(),
      });
      clearToastTimer(id);
    },
    [clearToastTimer],
  );

  const resumeToast = useCallback(
    (id: string) => {
      const meta = toastMetaRef.current.get(id);
      if (!meta || toastTimersRef.current.has(id)) return;
      scheduleToastTimer(id, Math.max(1200, meta.remainingMs));
    },
    [scheduleToastTimer],
  );

  useEffect(() => {
    const timers = toastTimersRef.current;
    const metas = toastMetaRef.current;
    return () => {
      for (const timer of timers.values()) clearTimeout(timer);
      timers.clear();
      metas.clear();
    };
  }, []);

  const refreshHosts = useCallback(async () => {
    const vault = vaultRef.current!;
    const list = await vault.listHosts();
    setHosts(list);
    setVaultInfo(vault.storageInfo());
    return list;
  }, []);

  const makeListener = useCallback(
    () => ({
      onStatus: (info: ConnectionStatusInfo) => {
        setConnection(info);
      },
      onEvent: (seq: number, event: DaemonEvent) => {
        if (event.type === "models_updated") {
          setModels(event.models);
          return;
        }
        if (event.type === "session_status") {
          setSessionStatuses((prev) => ({ ...prev, [event.session]: event.status }));
          return;
        }
        if (event.type === "toast") {
          pushToast(event.level, event.title, event.detail);
          return;
        }
        if (event.type === "daemon_shutting_down") {
          pushToast("warn", "Host daemon is shutting down");
          return;
        }
        if (event.type === "session_updated") {
          const { type: _t, ...meta } = event;
          setSessions((prev) => {
            const idx = prev.findIndex((s) => s.id === meta.id);
            if (idx === -1) return [meta, ...prev];
            const next = prev.slice();
            next[idx] = { ...next[idx], ...meta };
            return next;
          });
        }
        setActiveSession((prev) => {
          if (!prev) return prev;
          const next = applySessionEvent(prev, seq, event);
          if (next !== prev) {
            scheduleCacheSave();
          }
          return next;
        });
      },
      onResync: (snapshot: Parameters<typeof snapshotToSessionState>[0] | null) => {
        if (snapshot) {
          const next = snapshotToSessionState(snapshot);
          setActiveSession(next);
          persistSessionState(activeHostIdRef.current, next);
          return;
        }
        const client = clientRef.current;
        if (client && activeSessionRef.current) {
          const targetId = activeSessionRef.current;
          void client
            .getSnapshot()
            .then((fresh) => {
              if (activeSessionRef.current !== targetId) return;
              const next = snapshotToSessionState(fresh);
              setActiveSession(next);
              persistSessionState(activeHostIdRef.current, next);
            })
            .catch(() => {
              // ignore; next reconnect will retry
            });
        }
      },
      onError: (message: string) => {
        pushToast("error", "Connection error", message);
      },
      onRevoked: (reason: string) => {
        pushToast("error", "Device access revoked", reason);
        setHostError(reason);
      },
    }),
    [persistSessionState, pushToast, scheduleCacheSave],
  );

  const loadSessionsAndModels = useCallback(
    async (client: WasmNoiseClient) => {
      try {
        const [sessReply, modelReply] = await Promise.all([
          client.request({ type: "list_sessions", limit: 100 }),
          client.request({ type: "list_models" }),
        ]);
        if (sessReply.type === "sessions") {
          setSessions(sessReply.sessions);
        } else if (sessReply.type === "error") {
          pushToast("error", "Failed to list sessions", sessReply.message);
        }
        if (modelReply.type === "models") {
          setModels(modelReply.models);
        }
      } catch (err) {
        pushToast("error", "Sync error", err instanceof Error ? err.message : String(err));
      }
    },
    [pushToast],
  );

  const attachClient = useCallback(
    async (client: WasmNoiseClient, hostId: string) => {
      flushCacheSave();
      clientRef.current?.disconnect();
      clientRef.current = client;
      activeSessionRef.current = null;
      activeHostIdRef.current = hostId;
      setActiveHostId(hostId);
      setActiveSession(null);
      setSessions([]);
      setSearchHits(null);
      setTaskOutputs({});
      setUploads((prev) => {
        for (const u of prev) u.controller.abort();
        return [];
      });
      setHostError(null);
      await vaultRef.current!.touchHost(hostId);
      const machineName = client.getHostName();
      if (machineName) {
        await vaultRef.current!.updateHostMachineName(hostId, machineName);
      }
      await refreshHosts();
      await loadSessionsAndModels(client);
    },
    [flushCacheSave, loadSessionsAndModels, refreshHosts],
  );

  const connectHost = useCallback(
    async (hostId: string) => {
      setHostError(null);
      const vault = vaultRef.current!;
      const identity = await vault.loadHostIdentity(hostId);
      if (!identity) {
        setHostError("Host identity could not be unlocked from the vault.");
        return;
      }
      clientRef.current?.disconnect();
      setActiveHostId(hostId);
      setConnection({ state: "connecting", attempt: 0 });
      try {
        const client = await WasmNoiseClient.connect(identity, makeListener());
        await attachClient(client, hostId);
      } catch (err) {
        const msg = err instanceof Error ? err.message : String(err);
        setHostError(msg);
        pushToast("error", "Could not connect to host", msg);
      }
    },
    [attachClient, makeListener, pushToast],
  );

  const pairHost = useCallback(
    async (options: {
      code: string;
      deviceName: string;
      label?: string;
      ephemeral: boolean;
    }) => {
      setHostError(null);
      const { identity, client } = await WasmNoiseClient.pair({
        ...options,
        listener: makeListener(),
      });
      await vaultRef.current!.saveHost(identity);
      await refreshHosts();
      await attachClient(client, identity.id);
      setPendingDeepLinkCode(null);
      setHostModalOpen(false);
      pushToast(
        "success",
        `Paired with ${identity.label}`,
        identity.ephemeral ? "Stored in memory for this session only." : "Key wrapped in encrypted vault.",
      );
    },
    [attachClient, makeListener, pushToast, refreshHosts],
  );

  const removeHost = useCallback(
    async (hostId: string) => {
      if (activeHostId === hostId) {
        if (cacheSaveTimerRef.current) {
          clearTimeout(cacheSaveTimerRef.current);
          cacheSaveTimerRef.current = null;
        }
        clientRef.current?.disconnect();
        clientRef.current = null;
        activeSessionRef.current = null;
        setActiveHostId(null);
        setActiveSession(null);
        setSessions([]);
        setUploads((prev) => {
          for (const u of prev) u.controller.abort();
          return [];
        });
      }
      clearCachedSessionsForHost(hostId);
      await vaultRef.current!.removeHost(hostId);
      await refreshHosts();
      pushToast("info", "Host removed");
    },
    [activeHostId, pushToast, refreshHosts],
  );

  const renameHost = useCallback(
    async (hostId: string, label: string) => {
      await vaultRef.current!.renameHost(hostId, label);
      await refreshHosts();
    },
    [refreshHosts],
  );

  // Initial load + deep link fragment capture (strictly hash `#pair=`, never query params).
  useEffect(() => {
    const deepLink = consumePairDeepLink();
    if (deepLink) {
      setPendingDeepLinkCode(deepLink);
      setHostModalOpen(true);
    }
    void refreshHosts().then((list) => {
      if (list.length === 0 && !deepLink) {
        setHostModalOpen(true);
      } else if (list.length > 0 && !deepLink) {
        if (loadAppearanceSettings().autoConnectLastHost) {
          void connectHost(list[0].id);
        } else {
          setHostModalOpen(true);
        }
      }
    });
    return () => {
      flushCacheSave();
      clientRef.current?.disconnect();
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  // Debounced server-side session search when query length >= SESSION_SEARCH_MIN_CHARS.
  useEffect(() => {
    const trimmed = searchQuery.trim();
    const client = clientRef.current;
    if (!client || connection.state !== "connected" || trimmed.length < SESSION_SEARCH_MIN_CHARS) {
      setSearchHits(null);
      setSearchBusy(false);
      return;
    }
    let cancelled = false;
    setSearchBusy(true);
    const timer = setTimeout(() => {
      void client
        .request({ type: "search_sessions", query: trimmed, limit: 50 })
        .then((reply) => {
          if (cancelled) return;
          setSearchBusy(false);
          if (reply.type === "session_search" && reply.query === trimmed) {
            if (reply.failed) {
              pushToast("warn", "Search incomplete", reply.failed);
            }
            setSearchHits(reply.hits);
          }
        })
        .catch(() => {
          if (!cancelled) setSearchBusy(false);
        });
    }, 240);
    return () => {
      cancelled = true;
      clearTimeout(timer);
    };
  }, [connection.state, pushToast, searchQuery]);

  const refreshSessions = useCallback(async () => {
    const client = clientRef.current;
    if (!client || connection.state !== "connected") return;
    const reply = await client.request({ type: "list_sessions", limit: 100 });
    if (reply.type === "sessions") {
      setSessions(reply.sessions);
    }
  }, [connection.state]);

  useEffect(() => {
    if (!activeSession) return;
    const id = activeSession.meta.id;
    const hasPrompt =
      activeSession.pendingPermissions.length > 0 || activeSession.pendingQuestions.length > 0;
    const derived: SessionStatusKind = hasPrompt
      ? "needs_input"
      : activeSession.turnActive
        ? "working"
        : "idle";
    setSessionStatuses((prev) => {
      const current = prev[id];
      if (derived === "idle" && current !== "working" && current !== "needs_input") {
        return current ? prev : { ...prev, [id]: "idle" };
      }
      if (current === derived) return prev;
      return { ...prev, [id]: derived };
    });
  }, [
    activeSession?.meta.id,
    activeSession?.turnActive,
    activeSession?.pendingPermissions.length,
    activeSession?.pendingQuestions.length,
  ]);

  const openSession = useCallback(
    async (sessionId: string) => {
      const client = clientRef.current;
      if (!client) return;
      const hostId = activeHostIdRef.current;
      if (activeSessionRef.current && activeSessionRef.current !== sessionId) {
        flushCacheSave();
      }
      activeSessionRef.current = sessionId;
      const cached = hostId ? loadCachedSession(hostId, sessionId) : null;
      const cachedState: SessionViewState | null = cached
        ? {
            meta: cached.meta,
            agents: [],
            plan: { version: 0, items: [] },
            tasks: [],
            usage: emptyUsage(),
            transcript: cached.transcript,
            hasMoreHistory: cached.hasMoreHistory,
            loadingHistory: false,
            syncing: true,
            pendingPermissions: [],
            pendingQuestions: [],
            explanations: {},
            turnActive: false,
            lastSeq: 0,
          }
        : null;
      if (cachedState) {
        setActiveSession(cachedState);
      } else {
        const listMeta = sessionsRef.current.find((s) => s.id === sessionId);
        if (listMeta) {
          setActiveSession({
            meta: listMeta,
            agents: [],
            plan: { version: 0, items: [] },
            tasks: [],
            usage: emptyUsage(),
            transcript: [],
            hasMoreHistory: false,
            loadingHistory: false,
            syncing: true,
            pendingPermissions: [],
            pendingQuestions: [],
            explanations: {},
            turnActive: false,
            lastSeq: 0,
          });
        }
      }
      setTaskOutputs({});
      const afterItemSeq =
        cachedState && cachedState.transcript.length > 0
          ? cachedState.transcript[cachedState.transcript.length - 1].seq
          : undefined;
      try {
        const snapshot = await client.attach(
          { kind: "resume", session: sessionId },
          undefined,
          { historyLimit: INITIAL_HISTORY_CHUNK, afterItemSeq },
        );
        if (activeSessionRef.current !== sessionId) return;
        activeSessionRef.current = snapshot.meta.id;
        const next = reconcileSessionSnapshot(cachedState, snapshot);
        setActiveSession(next);
        persistSessionState(hostId, next);
        const hasPrompt =
          snapshot.pending_permissions.length > 0 || snapshot.pending_questions.length > 0;
        setSessionStatuses((prev) => ({
          ...prev,
          [snapshot.meta.id]: hasPrompt
            ? "needs_input"
            : snapshot.turn_active
              ? "working"
              : "idle",
        }));
      } catch (err) {
        if (activeSessionRef.current === sessionId) {
          setActiveSession((prev) =>
            prev && prev.meta.id === sessionId ? { ...prev, syncing: false } : prev,
          );
          pushToast("error", "Failed to open session", err instanceof Error ? err.message : String(err));
        }
      }
    },
    [flushCacheSave, persistSessionState, pushToast],
  );

  const createSession = useCallback(
    async (cwd: string) => {
      const client = clientRef.current;
      const trimmed = cwd.trim();
      if (!client || !trimmed) return;
      try {
        const snapshot = await client.attach({ kind: "new", cwd: trimmed });
        activeSessionRef.current = snapshot.meta.id;
        const next = snapshotToSessionState(snapshot);
        setActiveSession(next);
        persistSessionState(activeHostIdRef.current, next);
        setSessions((prev) => [snapshot.meta, ...prev.filter((s) => s.id !== snapshot.meta.id)]);
        pushToast("success", "Session created");
      } catch (err) {
        pushToast("error", "Failed to create session", err instanceof Error ? err.message : String(err));
      }
    },
    [persistSessionState, pushToast],
  );

  const pinSession = useCallback(
    async (sessionId: string, pinned: boolean) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "pin_session", session: sessionId, pinned });
      if (reply.type === "session_pinned") {
        setSessions((prev) => prev.map((s) => (s.id === sessionId ? reply.meta : s)));
      } else if (reply.type === "error") {
        pushToast("error", "Pin failed", reply.message);
      }
    },
    [pushToast],
  );

  const renameSession = useCallback(
    async (sessionId: string, name: string) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({
        type: "rename_session",
        session: sessionId,
        name: name.trim() || undefined,
      });
      if (reply.type === "session_renamed") {
        setSessions((prev) => prev.map((s) => (s.id === sessionId ? reply.meta : s)));
        setActiveSession((prev) =>
          prev && prev.meta.id === sessionId ? { ...prev, meta: reply.meta } : prev,
        );
      } else if (reply.type === "error") {
        pushToast("error", "Rename failed", reply.message);
      }
    },
    [pushToast],
  );

  const archiveSession = useCallback(
    async (sessionId: string, archived: boolean) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "archive_session", session: sessionId, archived });
      if (reply.type === "session_archived") {
        await refreshSessions();
        if (archived && activeSessionRef.current === sessionId) {
          activeSessionRef.current = null;
          client.setAttachedSessionId(null);
          setActiveSession(null);
        }
        pushToast("info", archived ? "Session archived" : "Session restored");
      } else if (reply.type === "error") {
        pushToast("error", "Archive failed", reply.message);
      }
    },
    [pushToast, refreshSessions],
  );

  const deleteSession = useCallback(
    async (sessionId: string) => {
      const client = clientRef.current;
      if (!client) return;
      if (activeSessionRef.current === sessionId) {
        try {
          await client.request({ type: "detach" });
        } catch {
          // continue delete attempt
        }
        activeSessionRef.current = null;
        client.setAttachedSessionId(null);
        setActiveSession(null);
      }
      const reply = await client.request({ type: "delete_session", session: sessionId });
      if (reply.type === "session_deleted") {
        if (activeHostIdRef.current) {
          removeCachedSession(activeHostIdRef.current, sessionId);
        }
        setSessions((prev) => prev.filter((s) => s.id !== sessionId));
        pushToast("info", "Session deleted");
      } else if (reply.type === "error") {
        pushToast("error", "Delete failed", reply.message);
      }
    },
    [pushToast],
  );

  const cloneSession = useCallback(
    async (options: {
      sessionId: string;
      uptoItemSeq?: number | null;
      exclusive?: boolean;
      name?: string;
      prefillText?: string;
    }) => {
      const client = clientRef.current;
      if (!client) return;
      try {
        const reply = await client.request({
          type: "clone_session",
          session: options.sessionId,
          upto_item_seq: options.uptoItemSeq ?? null,
          exclusive: options.exclusive ?? false,
          ...(options.name ? { name: options.name } : {}),
        });
        if (reply.type === "error") {
          pushToast("error", "Clone failed", reply.message);
          return;
        }
        if (reply.type !== "session_cloned") return;
        setSessions((prev) => [reply.meta, ...prev.filter((s) => s.id !== reply.meta.id)]);
        await openSession(reply.meta.id);
        if (options.prefillText !== undefined) {
          setComposerDraft(options.prefillText);
        }
        pushToast(
          "success",
          options.uptoItemSeq != null ? "Branched session" : "Cloned session",
          reply.meta.name ?? reply.meta.id,
        );
      } catch (err) {
        pushToast("error", "Clone failed", err instanceof Error ? err.message : String(err));
      }
    },
    [openSession, pushToast],
  );

  const loadOlderHistory = useCallback(async () => {
    const client = clientRef.current;
    if (!client || !activeSession || activeSession.loadingHistory || activeSession.syncing) return;
    const targetSessionId = activeSession.meta.id;
    const mainAgent = activeSession.agents.find((a) => a.kind === "main")?.id ?? "main";
    const oldest = activeSession.transcript.find((i) => i.agent === mainAgent)?.seq;
    setActiveSession((prev) =>
      prev && prev.meta.id === targetSessionId ? { ...prev, loadingHistory: true } : prev,
    );
    try {
      const reply = await client.request({
        type: "get_history",
        agent: mainAgent,
        before_seq: oldest,
        limit: OLDER_HISTORY_CHUNK,
      });
      if (reply.type === "history") {
        setActiveSession((prev) => {
          if (!prev || prev.meta.id !== targetSessionId) return prev;
          const next = prependHistoryItems(prev, reply.items, reply.has_more);
          persistSessionState(activeHostIdRef.current, next);
          return next;
        });
      } else {
        setActiveSession((prev) =>
          prev && prev.meta.id === targetSessionId ? { ...prev, loadingHistory: false } : prev,
        );
        if (reply.type === "error") pushToast("error", "History failed", reply.message);
      }
    } catch (err) {
      setActiveSession((prev) =>
        prev && prev.meta.id === targetSessionId ? { ...prev, loadingHistory: false } : prev,
      );
      pushToast("error", "History failed", err instanceof Error ? err.message : String(err));
    }
  }, [activeSession, persistSessionState, pushToast]);

  const uploadsRef = useRef<PendingUpload[]>(uploads);
  uploadsRef.current = uploads;

  const queueFiles = useCallback(
    (files: File[]) => {
      const client = clientRef.current;
      if (!client || connection.state !== "connected") {
        pushToast("warn", "Connect to a host before uploading files");
        return;
      }
      const activeCount = uploadsRef.current.filter((u) => u.status !== "error").length;
      const { accepted, rejectedTooLarge, rejectedOverLimit } = planUploadQueue(activeCount, files);
      if (rejectedTooLarge.length > 0) {
        const names = rejectedTooLarge.map((f) => f.name || "attachment").join(", ");
        pushToast("error", "File exceeds 100 MB limit", names);
      }
      if (rejectedOverLimit.length > 0) {
        pushToast(
          "warn",
          "Attachment limit reached",
          `Up to 16 files per message; skipped ${rejectedOverLimit.length} file${rejectedOverLimit.length === 1 ? "" : "s"}.`,
        );
      }
      for (const file of accepted) {
        const id = `up_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`;
        const controller = new AbortController();
        setUploads((prev) => [
          ...prev,
          { id, name: file.name || "attachment", size: file.size, uploaded: 0, status: "uploading", controller },
        ]);
        void client
          .uploadFile(
            file,
            (uploaded) => {
              setUploads((prev) =>
                prev.map((u) => (u.id === id && u.status === "uploading" ? { ...u, uploaded } : u)),
              );
            },
            controller.signal,
          )
          .then((attachment) => {
            setUploads((prev) =>
              prev.map((u) =>
                u.id === id ? { ...u, uploaded: file.size, status: "done", attachment } : u,
              ),
            );
          })
          .catch((err) => {
            setUploads((prev) =>
              prev.map((u) =>
                u.id === id
                  ? { ...u, status: "error", error: err instanceof Error ? err.message : String(err) }
                  : u,
              ),
            );
          });
      }
    },
    [connection.state, pushToast],
  );

  const removeUpload = useCallback((id: string) => {
    setUploads((prev) => {
      const target = prev.find((u) => u.id === id);
      target?.controller.abort();
      return prev.filter((u) => u.id !== id);
    });
  }, []);

  const sendMessage = useCallback(
    async (text: string) => {
      const client = clientRef.current;
      if (!client || !activeSessionRef.current) return;
      const readyUploads = uploads.filter((u) => u.status === "done" && u.attachment);
      const readyFiles = readyUploads.map((u) => u.attachment!);
      const sentIds = new Set(readyUploads.map((u) => u.id));
      if (!text.trim() && readyFiles.length === 0) return;
      try {
        await client.sendUserMessage(text, readyFiles);
        setComposerDraft("");
        setUploads((prev) => removeSentUploads(prev, sentIds));
      } catch (err) {
        pushToast("error", "Send failed", err instanceof Error ? err.message : String(err));
      }
    },
    [pushToast, uploads],
  );

  const interrupt = useCallback(async () => {
    const client = clientRef.current;
    if (!client) return;
    try {
      await client.request({ type: "interrupt" });
    } catch (err) {
      pushToast("error", "Interrupt failed", err instanceof Error ? err.message : String(err));
    }
  }, [pushToast]);

  const setModel = useCallback(
    async (route: ModelRoute) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "set_model", ...route });
      if (reply.type === "error") pushToast("error", "Model switch failed", reply.message);
    },
    [pushToast],
  );

  const setEffort = useCallback(
    async (effort: Effort) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "set_effort", effort });
      if (reply.type === "error") pushToast("error", "Effort change failed", reply.message);
    },
    [pushToast],
  );

  const setMode = useCallback(
    async (mode: WebAllowedMode) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "set_mode", mode });
      if (reply.type === "error") pushToast("error", "Mode change failed", reply.message);
    },
    [pushToast],
  );

  const replyPermission = useCallback(
    async (permissionId: string, decision: PermissionDecision, reason?: string) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({
        type: "permission_reply",
        permission: permissionId,
        decision,
        ...(reason?.trim() ? { reason: reason.trim() } : {}),
      });
      if (reply.type === "error") pushToast("error", "Permission reply failed", reply.message);
    },
    [pushToast],
  );

  const explainPermission = useCallback(
    async (permissionId: string) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "explain_permission", permission: permissionId });
      if (reply.type === "error") pushToast("error", "Explain failed", reply.message);
    },
    [pushToast],
  );

  const answerQuestion = useCallback(
    async (questionId: string, answer: QuestionAnswer) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({
        type: "answer_question",
        question: questionId,
        answer,
      });
      if (reply.type === "error") pushToast("error", "Question reply failed", reply.message);
    },
    [pushToast],
  );

  const killTask = useCallback(
    async (taskId: string) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "kill_task", task: taskId });
      if (reply.type === "error") pushToast("error", "Kill task failed", reply.message);
    },
    [pushToast],
  );

  const ackTask = useCallback(
    async (taskId: string) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "ack_task", task: taskId });
      if (reply.type === "error") pushToast("error", "Ack task failed", reply.message);
    },
    [pushToast],
  );

  const fetchTaskOutput = useCallback(
    async (taskId: string, tailLines = 200) => {
      const client = clientRef.current;
      if (!client) return;
      setTaskOutputs((prev) => ({
        ...prev,
        [taskId]: {
          lines: prev[taskId]?.lines ?? [],
          totalLines: prev[taskId]?.totalLines ?? 0,
          loading: true,
        },
      }));
      try {
        const reply = await client.request({
          type: "get_task_output",
          task: taskId,
          tail_lines: tailLines,
        });
        if (reply.type === "task_output") {
          setTaskOutputs((prev) => ({
            ...prev,
            [taskId]: { lines: reply.lines, totalLines: reply.total_lines, loading: false },
          }));
        } else {
          setTaskOutputs((prev) => ({
            ...prev,
            [taskId]: { lines: [], totalLines: 0, loading: false },
          }));
        }
      } catch {
        setTaskOutputs((prev) => ({
          ...prev,
          [taskId]: { lines: [], totalLines: 0, loading: false },
        }));
      }
    },
    [],
  );

  const stopAgent = useCallback(
    async (agentId: string) => {
      const client = clientRef.current;
      if (!client) return;
      const reply = await client.request({ type: "stop_agent", agent: agentId });
      if (reply.type === "error") pushToast("error", "Stop agent failed", reply.message);
    },
    [pushToast],
  );

  const activeHost = useMemo(
    () => hosts.find((h) => h.id === activeHostId) ?? null,
    [activeHostId, hosts],
  );

  const knownCwds = useMemo(() => {
    const set = new Set<string>();
    for (const s of sessions) {
      if (s.cwd) set.add(s.cwd);
    }
    return Array.from(set).sort();
  }, [sessions]);

  return {
    hosts,
    vaultInfo,
    activeHost,
    connection,
    hostError,
    hostModalOpen,
    setHostModalOpen,
    pendingDeepLinkCode,
    clearDeepLinkCode: () => setPendingDeepLinkCode(null),
    pairHost,
    connectHost,
    removeHost,
    renameHost,
    sessions,
    sessionStatuses,
    searchQuery,
    setSearchQuery,
    searchHits,
    searchBusy,
    knownCwds,
    refreshSessions,
    openSession,
    createSession,
    pinSession,
    renameSession,
    archiveSession,
    deleteSession,
    cloneSession,
    models,
    activeSession,
    loadOlderHistory,
    composerDraft,
    setComposerDraft,
    uploads,
    queueFiles,
    removeUpload,
    sendMessage,
    interrupt,
    setModel,
    setEffort,
    setMode,
    replyPermission,
    explainPermission,
    answerQuestion,
    taskOutputs,
    fetchTaskOutput,
    killTask,
    ackTask,
    stopAgent,
    toasts,
    dismissToast,
    pauseToast,
    resumeToast,
  };
}
