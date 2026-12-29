import { useEffect, useState } from "react";
import {
  AlertTriangleIcon,
  CheckIcon,
  GitBranchIcon,
  InfoIcon,
  PlusIcon,
  SettingsIcon,
  SidebarLeftIcon,
  SidebarRightIcon,
  XIcon,
} from "./components/PledIcons";
import { SpoilerText } from "./components/SpoilerText";
import { ActivityDrawer } from "./components/ActivityDrawer";
import { AppSettingsModal } from "./components/AppSettingsModal";
import { Composer } from "./components/Composer";
import { HostModal } from "./components/HostModal";
import { PledBrailleSpinner } from "./components/PledBrailleSpinner";
import { PledMark } from "./components/PledMark";
import { SessionSidebar } from "./components/SessionSidebar";
import { TranscriptView } from "./components/TranscriptView";
import { cwdBasename, describeUsage, formatTokens } from "./protocol/format";
import { isAgentActive, sessionTitle } from "./protocol/types";
import { useAppearanceSettings } from "./state/useAppearanceSettings";
import { useRemoteApp } from "./state/useRemoteApp";
import { useSessionSpoilers } from "./state/useSessionSpoilers";

export function App() {
  const app = useRemoteApp();
  const appearance = useAppearanceSettings();
  const spoilers = useSessionSpoilers();
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [desktopSidebarOpen, setDesktopSidebarOpen] = useState(true);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [contextPopoverOpen, setContextPopoverOpen] = useState(false);

  const activeSessionId = app.activeSession?.meta.id ?? null;

  useEffect(() => {
    setContextPopoverOpen(false);
  }, [activeSessionId]);

  useEffect(() => {
    if (!contextPopoverOpen) return;
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        e.stopImmediatePropagation();
        setContextPopoverOpen(false);
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [contextPopoverOpen]);

  const activeTasksCount = app.activeSession
    ? app.activeSession.tasks.filter((t) => t.status === "running").length
    : 0;
  const activeSubagentsCount = app.activeSession
    ? app.activeSession.agents.filter((a) => a.kind === "sub" && isAgentActive(a.status)).length
    : 0;
  const badgeCount = activeTasksCount + activeSubagentsCount;

  const connLabel =
    app.connection.state === "connected"
      ? "Connected"
      : app.connection.state === "reconnecting"
        ? `Reconnecting (${app.connection.attempt})`
        : app.connection.state === "connecting"
          ? "Connecting…"
          : "Disconnected";

  const connDotClass =
    app.connection.state === "connected"
      ? "bg-ok"
      : app.connection.state === "reconnecting" || app.connection.state === "connecting"
        ? "bg-warn animate-pulse-dot"
        : "bg-faint";

  const usageSummary = app.activeSession ? describeUsage(app.activeSession.usage) : null;
  const barColor =
    usageSummary && usageSummary.pct >= 90
      ? "bg-danger"
      : usageSummary && usageSummary.pct >= 75
        ? "bg-warn"
        : "bg-strong/65";

  const handleToggleSidebar = () => {
    if (typeof window !== "undefined" && window.innerWidth >= 768) {
      setDesktopSidebarOpen((v) => !v);
    } else {
      setSidebarOpen((v) => !v);
    }
  };

  return (
    <div className="flex h-[100dvh] w-full max-w-full overflow-hidden bg-bg text-fg">
      <SessionSidebar
        open={sidebarOpen}
        desktopOpen={desktopSidebarOpen}
        onEnsureOpen={() => {
          if (typeof window !== "undefined" && window.innerWidth >= 768) {
            setDesktopSidebarOpen(true);
          } else {
            setSidebarOpen(true);
          }
        }}
        onClose={() => setSidebarOpen(false)}
        activeHost={app.activeHost}
        connectionState={app.connection.state}
        onOpenHostModal={() => app.setHostModalOpen(true)}
        onOpenSettings={() => setSettingsOpen(true)}
        sessions={app.sessions}
        sessionStatuses={app.sessionStatuses}
        activeSessionId={app.activeSession?.meta.id ?? null}
        searchQuery={app.searchQuery}
        onSearchChange={app.setSearchQuery}
        searchHits={app.searchHits}
        searchBusy={app.searchBusy}
        knownCwds={app.knownCwds}
        onOpenSession={(id) => void app.openSession(id)}
        onCreateSession={(cwd) => void app.createSession(cwd)}
        onPinSession={(id, pinned) => void app.pinSession(id, pinned)}
        onRenameSession={(id, name) => void app.renameSession(id, name)}
        onArchiveSession={(id, archived) => void app.archiveSession(id, archived)}
        onDeleteSession={(id) => void app.deleteSession(id)}
        onCloneSession={(id) => void app.cloneSession({ sessionId: id, uptoItemSeq: null })}
        spoilers={spoilers}
      />

      <main className="flex min-w-0 flex-1 flex-col bg-bg">
        {/* Seamless 40px desktop / 48px mobile topbar matching Desktop shell/topbar.rs */}
        <header className="relative flex min-h-[calc(3rem+env(safe-area-inset-top))] shrink-0 items-center gap-1.5 border-b border-line bg-bg pt-[env(safe-area-inset-top)] pr-[max(0.5rem,env(safe-area-inset-right))] pl-[max(0.5rem,env(safe-area-inset-left))] sm:gap-2 md:min-h-[calc(2.5rem+env(safe-area-inset-top))] md:pr-[max(0.75rem,env(safe-area-inset-right))] md:pl-[max(0.75rem,env(safe-area-inset-left))]">
          <button
            type="button"
            onClick={handleToggleSidebar}
            className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong md:h-7 md:w-7"
            aria-label="Toggle sessions sidebar"
            title="Toggle sidebar"
          >
            <SidebarLeftIcon size={16} />
          </button>

          {/* Breadcrumb: project / Session title */}
          <div className="flex min-w-0 flex-1 items-center gap-1.5">
            {app.activeSession ? (
              <h1 className="m-0 flex min-w-0 items-center gap-1.5 text-[13px]">
                <span className="hidden shrink-0 truncate font-normal text-dim sm:inline sm:max-w-[160px]">
                  {cwdBasename(app.activeSession.meta.cwd)}
                </span>
                <span className="hidden shrink-0 text-faint sm:inline" aria-hidden="true">
                  /
                </span>
                <SpoilerText
                  key={app.activeSession.meta.id}
                  id={app.activeSession.meta.id}
                  text={sessionTitle(app.activeSession.meta)}
                  spoilered={spoilers.isSpoilered(app.activeSession.meta.id)}
                  cloudHeight={15}
                  fillWidth={false}
                  interactive
                  className="truncate font-semibold text-strong"
                />
              </h1>
            ) : (
              <h1 className="m-0 truncate text-[13px] font-semibold text-strong">Pled Remote</h1>
            )}

            {app.activeSession?.meta.parent_session && (
              <span
                className="hidden h-5 shrink-0 items-center gap-1 rounded-sm border border-accent-line bg-accent-soft px-1.5 font-mono text-[10.5px] text-accent-text xl:inline-flex"
                title={
                  app.activeSession.meta.branched_from_seq != null
                    ? `Branched at #${app.activeSession.meta.branched_from_seq}`
                    : "Branched session"
                }
              >
                <GitBranchIcon size={11} />
                branch
              </span>
            )}

            {app.activeSession?.syncing && (
              <span className="inline-flex h-5 shrink-0 items-center gap-1.5 rounded-sm px-1.5 font-mono text-[11px] text-dim">
                <PledBrailleSpinner size={11} className="shrink-0 text-dim" />
                <span className="hidden sm:inline">Syncing…</span>
              </span>
            )}
          </div>

          {/* Git branch chip: amber when dirty, neutral when clean */}
          {app.activeSession?.meta.git_branch && (
            <span
              className={`hidden h-5 max-w-[160px] shrink-0 items-center gap-1 rounded-sm border px-1.5 font-mono text-[11px] md:inline-flex ${
                app.activeSession.meta.git_dirty
                  ? "border-warn/35 bg-warn-soft text-warn"
                  : "border-line bg-surface text-dim"
              }`}
              title={
                app.activeSession.meta.git_dirty
                  ? `${app.activeSession.meta.git_branch} (uncommitted changes)`
                  : app.activeSession.meta.git_branch
              }
            >
              <GitBranchIcon size={11} className="shrink-0" />
              <span className="truncate">
                {app.activeSession.meta.git_branch}
                {app.activeSession.meta.git_dirty ? " *" : ""}
              </span>
            </span>
          )}

          {/* Desktop Context & Usage Meter + clickable Context Popover */}
          {app.activeSession && usageSummary && (
            <div className="relative hidden shrink-0 sm:block">
              <button
                type="button"
                onClick={() => setContextPopoverOpen((v) => !v)}
                aria-expanded={contextPopoverOpen}
                aria-label="Context and usage details"
                className="tap flex h-7 items-center gap-2 rounded-sm px-2 font-mono text-[12px] text-dim hover:bg-hover hover:text-fg"
              >
                <span className="block h-[6px] w-[44px] overflow-hidden rounded-xs bg-line2">
                  <span
                    className={`block h-full transition-[width] duration-200 motion-reduce:transition-none ${barColor}`}
                    style={{ width: `${usageSummary.pct}%` }}
                  />
                </span>
                <span className="text-fg tabular-nums">{usageSummary.contextLabel}</span>
                {usageSummary.cachePct !== null && (
                  <>
                    <span className="text-line2" aria-hidden="true">
                      |
                    </span>
                    <span className="tabular-nums">{usageSummary.cachePct}%</span>
                  </>
                )}
                {usageSummary.costLabel && (
                  <>
                    <span className="text-line2" aria-hidden="true">
                      |
                    </span>
                    <span
                      className={`tabular-nums ${
                        usageSummary.costTone === "billed"
                          ? "text-fg"
                          : usageSummary.costTone === "estimated"
                            ? "text-dim"
                            : "text-faint"
                      }`}
                    >
                      {usageSummary.costLabel}
                    </span>
                  </>
                )}
              </button>

              {contextPopoverOpen && (
                <>
                  <div
                    className="fixed inset-0 z-40"
                    onClick={() => setContextPopoverOpen(false)}
                    aria-hidden="true"
                  />
                  <div
                    role="dialog"
                    aria-label="Context and usage breakdown"
                    className="popover-enter absolute top-9 right-0 z-50 w-[264px] rounded-md border border-line2 bg-raised p-3 shadow-[var(--shadow-pop)]"
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-[12px] font-semibold text-strong">Context</span>
                      <span className="font-mono text-[11px] text-dim tabular-nums">
                        {usageSummary.contextLabel}
                      </span>
                    </div>
                    <div className="mt-2 h-[6px] w-full overflow-hidden rounded-xs bg-line2">
                      <div className={`h-full ${barColor}`} style={{ width: `${usageSummary.pct}%` }} />
                    </div>
                    <dl className="mt-3 grid grid-cols-[1fr_auto] gap-y-1.5 font-mono text-[11.5px] tabular-nums">
                      <dt className="text-dim">Input</dt>
                      <dd className="m-0 text-right text-strong">
                        {formatTokens(app.activeSession.usage.input)}
                      </dd>
                      <dt className="text-dim">Output</dt>
                      <dd className="m-0 text-right text-strong">
                        {formatTokens(app.activeSession.usage.output)}
                      </dd>
                      <dt className="text-dim">Reasoning</dt>
                      <dd className="m-0 text-right text-fg">
                        {formatTokens(app.activeSession.usage.reasoning)}
                      </dd>
                      <dt className="text-dim">Cache read</dt>
                      <dd className="m-0 text-right text-fg">
                        {formatTokens(app.activeSession.usage.cache_read)}
                        {usageSummary.cachePct !== null ? ` (${usageSummary.cachePct}%)` : ""}
                      </dd>
                      <dt className="text-dim">Cache write</dt>
                      <dd className="m-0 text-right text-fg">
                        {formatTokens(app.activeSession.usage.cache_write)}
                      </dd>
                      <dt className="text-dim">Turns</dt>
                      <dd className="m-0 text-right text-fg">{app.activeSession.usage.turns}</dd>
                      {usageSummary.costLabel && (
                        <>
                          <dt className="border-t border-line pt-1.5 text-dim">Cost</dt>
                          <dd
                            className={`m-0 border-t border-line pt-1.5 text-right ${
                              usageSummary.costTone === "billed"
                                ? "text-strong"
                                : usageSummary.costTone === "estimated"
                                  ? "text-dim"
                                  : "text-faint"
                            }`}
                          >
                            {usageSummary.costLabel}
                          </dd>
                        </>
                      )}
                    </dl>
                  </div>
                </>
              )}
            </div>
          )}

          {/* Disconnected / reconnecting pill only when not connected (Connected lives in Sidebar footer) */}
          {app.connection.state !== "connected" && (
            <button
              type="button"
              onClick={() => app.setHostModalOpen(true)}
              aria-label={`Host status: ${connLabel}. Manage hosts`}
              className={`tap hidden h-6 shrink-0 items-center gap-1.5 rounded-sm border px-2 font-mono text-[11px] whitespace-nowrap md:inline-flex ${
                app.connection.state === "reconnecting" || app.connection.state === "connecting"
                  ? "border-warn/35 bg-warn-soft text-warn"
                  : "border-line2 bg-surface text-dim hover:text-strong"
              }`}
            >
              <span className={`h-1.5 w-1.5 shrink-0 rounded-full ${connDotClass}`} />
              <span>{connLabel}</span>
            </button>
          )}

          {/* Mobile subtle connection status dot button */}
          <button
            type="button"
            onClick={() => app.setHostModalOpen(true)}
            aria-label={`Host connection: ${connLabel}. Manage hosts`}
            className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm hover:bg-hover md:hidden"
          >
            <span className={`h-2 w-2 rounded-full ${connDotClass}`} />
          </button>

          <button
            type="button"
            onClick={() => setSettingsOpen(true)}
            className="tap flex h-9 w-9 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong md:h-7 md:w-7"
            aria-label="Open settings"
            title="Settings"
          >
            <SettingsIcon size={16} />
          </button>

          <button
            type="button"
            disabled={!app.activeSession}
            onClick={() => setDrawerOpen((v) => !v)}
            className={`tap relative flex h-9 w-9 shrink-0 items-center justify-center rounded-sm disabled:cursor-default disabled:opacity-35 md:h-7 md:w-7 ${
              drawerOpen && app.activeSession
                ? "bg-sel text-strong"
                : "text-dim hover:bg-hover hover:text-strong"
            }`}
            aria-label="Toggle activity panel"
            title="Activity"
          >
            <SidebarRightIcon size={16} />
            {badgeCount > 0 && (
              <span className="absolute top-0.5 right-0.5 rounded-xs bg-accent px-1 font-mono text-[9.5px] font-semibold leading-tight text-accent-ink md:-top-0.5 md:-right-0.5">
                {badgeCount}
              </span>
            )}
          </button>
        </header>

        {app.activeSession ? (
          <>
            <TranscriptView
              session={app.activeSession}
              showThinking={appearance.settings.showThinking}
              onLoadHistory={() => void app.loadOlderHistory()}
              onBranchFrom={(seq) => {
                if (!app.activeSession) return;
                void app.cloneSession({
                  sessionId: app.activeSession.meta.id,
                  uptoItemSeq: seq,
                  exclusive: false,
                });
              }}
              onBranchEdit={(seq, text) => {
                if (!app.activeSession) return;
                void app.cloneSession({
                  sessionId: app.activeSession.meta.id,
                  uptoItemSeq: seq,
                  exclusive: true,
                  prefillText: text,
                });
              }}
              onReplyPermission={(id, decision, reason) =>
                void app.replyPermission(id, decision, reason)
              }
              onExplainPermission={(id) => void app.explainPermission(id)}
              onAnswerQuestion={(id, answer) => void app.answerQuestion(id, answer)}
              onOpenTasks={() => setDrawerOpen(true)}
            />

            <Composer
              value={app.composerDraft}
              onChange={app.setComposerDraft}
              onSend={(text) => void app.sendMessage(text)}
              onInterrupt={() => void app.interrupt()}
              turnActive={Boolean(app.activeSession.turnActive)}
              disabled={app.connection.state !== "connected"}
              models={app.models}
              currentModel={app.activeSession.meta.model}
              currentEffort={app.activeSession.meta.effort}
              currentMode={app.activeSession.meta.mode}
              onSetModel={(route) => void app.setModel(route)}
              onSetEffort={(effort) => void app.setEffort(effort)}
              onSetMode={(mode) => void app.setMode(mode)}
              uploads={app.uploads}
              onQueueFiles={app.queueFiles}
              onRemoveUpload={app.removeUpload}
            />
          </>
        ) : (
          <div className="flex min-h-0 flex-1 flex-col items-center justify-center overflow-y-auto bg-bg px-6 py-10 text-center">
            <PledMark size={44} className="mb-4 shrink-0" />
            <h2 className="m-0 text-[15px] font-semibold text-strong">
              {app.hosts.length === 0
                ? "Connect to a Pled Harness host"
                : app.connection.state === "connected"
                  ? "Select or start a session"
                  : "Connecting securely via Noise"}
            </h2>
            <p className="mt-2 max-w-[44ch] text-[13px] leading-relaxed text-dim">
              {app.hosts.length === 0
                ? "Pair with a one-time pled://pair/1/… code or QR from your host daemon. Traffic stays end-to-end encrypted with Noise in WebAssembly."
                : app.connection.state === "connected"
                  ? "Choose a session in the sidebar or start a new one in a host directory."
                  : "Keys are unlocked locally in your browser and never leave this device."}
            </p>
            <div className="mt-5 flex flex-wrap justify-center gap-2">
              {app.hosts.length === 0 && (
                <button
                  type="button"
                  onClick={() => app.setHostModalOpen(true)}
                  className="tap inline-flex h-10 items-center gap-1.5 rounded-sm bg-accent px-4 text-[13px] font-semibold text-accent-ink hover:bg-strong md:h-8 md:px-3.5 md:text-[12.5px]"
                >
                  <PlusIcon size={15} />
                  <span>Pair a host</span>
                </button>
              )}
              {app.hosts.length > 0 && app.connection.state !== "connected" && (
                <button
                  type="button"
                  onClick={() => app.setHostModalOpen(true)}
                  className="tap h-10 rounded-sm border border-line2 bg-transparent px-4 text-[13px] text-fg hover:border-faint hover:bg-hover hover:text-strong md:h-8 md:px-3.5 md:text-[12.5px]"
                >
                  Manage hosts
                </button>
              )}
            </div>
          </div>
        )}
      </main>

      {app.activeSession && (
        <ActivityDrawer
          open={drawerOpen}
          onClose={() => setDrawerOpen(false)}
          tasks={app.activeSession.tasks}
          agents={app.activeSession.agents}
          plan={app.activeSession.plan}
          usage={app.activeSession.usage}
          turnActive={app.activeSession.turnActive}
          taskOutputs={app.taskOutputs}
          onFetchTaskOutput={(id) => void app.fetchTaskOutput(id)}
          onKillTask={(id) => void app.killTask(id)}
          onAckTask={(id) => void app.ackTask(id)}
          onStopAgent={(id) => void app.stopAgent(id)}
        />
      )}

      <HostModal
        open={app.hostModalOpen}
        onClose={() => app.setHostModalOpen(false)}
        hosts={app.hosts}
        vaultInfo={app.vaultInfo}
        activeHostId={app.activeHost?.id ?? null}
        connectionState={app.connection.state}
        hostError={app.hostError}
        initialPairingCode={app.pendingDeepLinkCode}
        onClearInitialCode={app.clearDeepLinkCode}
        onConnectHost={(id) => void app.connectHost(id)}
        onPairHost={app.pairHost}
        onRemoveHost={(id) => void app.removeHost(id)}
      />

      <AppSettingsModal
        open={settingsOpen}
        onClose={() => setSettingsOpen(false)}
        appearance={appearance}
        spoilers={spoilers}
      />

      {app.toasts.length > 0 && (
        <div
          role="region"
          aria-label="Notifications"
          className="pointer-events-none fixed inset-x-3 top-[calc(3.5rem+env(safe-area-inset-top))] z-50 flex flex-col items-center gap-2 pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)] sm:left-auto sm:right-3 sm:items-end md:top-12"
        >
          {app.toasts.map((t) => {
            const isUrgent = t.level === "error" || t.level === "warn";
            const badgeCls =
              t.level === "error"
                ? "bg-danger-soft text-danger"
                : t.level === "warn"
                  ? "bg-warn-soft text-warn"
                  : t.level === "success"
                    ? "bg-ok-soft text-ok"
                    : "bg-cyan-soft text-cyan";
            const Icon =
              t.level === "error" || t.level === "warn"
                ? AlertTriangleIcon
                : t.level === "success"
                  ? CheckIcon
                  : InfoIcon;
            return (
              <div
                key={t.id}
                role={isUrgent ? "alert" : "status"}
                aria-live={isUrgent ? "assertive" : "polite"}
                onMouseEnter={() => app.pauseToast(t.id)}
                onMouseLeave={() => app.resumeToast(t.id)}
                className="toast-enter pointer-events-auto flex w-full max-w-[min(360px,100%)] items-start gap-2.5 rounded-md border border-line2 bg-raised px-3 py-2 text-[12px] shadow-[var(--shadow-pop)] sm:w-auto sm:min-w-[220px]"
              >
                <span
                  className={`mt-0.5 flex h-5 w-5 shrink-0 items-center justify-center rounded-sm ${badgeCls}`}
                >
                  <Icon size={12} />
                </span>
                <div className="flex min-w-0 flex-1 flex-col gap-0.5 self-center">
                  <span className="truncate font-medium text-strong">{t.title}</span>
                  {t.detail && (
                    <span className="break-words text-[11px] leading-snug text-dim">
                      {t.detail}
                    </span>
                  )}
                </div>
                <button
                  type="button"
                  onClick={() => app.dismissToast(t.id)}
                  aria-label="Dismiss notification"
                  className="tap mt-0.5 flex h-6 w-6 shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
                >
                  <XIcon size={13} />
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
