import { useState } from "react";
import {
  Check,
  Gear,
  GitBranch,
  Info,
  List,
  Moon,
  Plus,
  SidebarSimple,
  Sun,
  Warning,
  WarningCircle,
  X,
} from "@phosphor-icons/react";
import { ActivityDrawer } from "./components/ActivityDrawer";
import { AppSettingsModal } from "./components/AppSettingsModal";
import { Composer } from "./components/Composer";
import { HostModal } from "./components/HostModal";
import { PledBrailleSpinner } from "./components/PledBrailleSpinner";
import { PledMark } from "./components/PledMark";
import { SessionSidebar } from "./components/SessionSidebar";
import { TranscriptView } from "./components/TranscriptView";
import { isAgentActive, sessionTitle } from "./protocol/types";
import { formatFingerprint } from "./security/pairing";
import { useAppearanceSettings } from "./state/useAppearanceSettings";
import { useRemoteApp } from "./state/useRemoteApp";

export function App() {
  const app = useRemoteApp();
  const appearance = useAppearanceSettings();
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [drawerOpen, setDrawerOpen] = useState(false);
  const [settingsOpen, setSettingsOpen] = useState(false);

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

  const connPillClass =
    app.connection.state === "connected"
      ? "border-ok/35 bg-ok-soft text-ok"
      : app.connection.state === "reconnecting" || app.connection.state === "connecting"
        ? "border-warn/40 bg-warn-soft text-warn"
        : "border-line2 bg-surface text-dim";

  return (
    <div className="flex h-full w-full overflow-hidden bg-bg text-fg">
      <SessionSidebar
        open={sidebarOpen}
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
      />

      <main className="flex min-w-0 flex-1 flex-col bg-bg">
        <header className="flex h-10 shrink-0 items-center gap-2 border-b border-line bg-side px-3 md:px-4">
          <button
            type="button"
            onClick={() => setSidebarOpen(true)}
            className="flex h-7 w-7 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong md:hidden"
            aria-label="Open sessions sidebar"
          >
            <List size={16} />
          </button>

          <div className="flex min-w-0 flex-1 items-center gap-2">
            <h1 className="m-0 truncate text-[13px] font-semibold text-strong">
              {app.activeSession ? sessionTitle(app.activeSession.meta) : "Pled Remote"}
            </h1>
            {app.activeSession?.meta.parent_session && (
              <span className="hidden h-5 items-center gap-1 rounded-sm border border-accent-line bg-accent-soft px-[7px] font-mono text-[11px] text-accent-text sm:inline-flex">
                <GitBranch size={11} />
                branch
                {app.activeSession.meta.branched_from_seq != null
                  ? ` #${app.activeSession.meta.branched_from_seq}`
                  : ""}
              </span>
            )}
            {app.activeSession?.meta.git_branch && (
              <span className="hidden h-5 truncate rounded-sm border border-line bg-surface px-[7px] font-mono text-[11px] leading-[18px] text-dim lg:inline">
                {app.activeSession.meta.git_branch}
                {app.activeSession.meta.git_dirty ? "*" : ""}
              </span>
            )}
            {app.activeSession?.syncing && (
              <span className="inline-flex h-5 shrink-0 items-center gap-1.5 rounded-sm border border-line bg-surface px-[7px] font-mono text-[11px] text-dim">
                <PledBrailleSpinner size={11} className="shrink-0 text-dim" />
                <span>Syncing…</span>
              </span>
            )}
          </div>

          <button
            type="button"
            onClick={() => app.setHostModalOpen(true)}
            className={`tap inline-flex h-6 shrink-0 items-center gap-1.5 rounded-sm border px-2 font-mono text-[11px] ${connPillClass}`}
          >
            <span>{connLabel}</span>
            {app.activeHost && (
              <span className="hidden opacity-75 sm:inline">
                {formatFingerprint(app.activeHost.roomId, 1)}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => setDrawerOpen((v) => !v)}
            className={`tap relative flex h-7 w-7 items-center justify-center rounded-md border ${
              drawerOpen
                ? "border-line2 bg-sel text-strong"
                : "border-line2 bg-transparent text-dim hover:border-faint hover:bg-hover hover:text-strong"
            }`}
            aria-label="Toggle tasks and subagents drawer"
            title="Tasks & Subagents"
          >
            <SidebarSimple size={15} />
            {badgeCount > 0 && (
              <span className="absolute -top-1 -right-1 rounded-xs bg-accent px-1 font-mono text-[9.5px] font-semibold leading-tight text-accent-ink">
                {badgeCount}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={appearance.toggleTheme}
            className="flex h-7 w-7 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong"
            aria-label="Toggle color theme"
            title="Toggle theme"
          >
            {appearance.settings.theme === "dark" ? <Sun size={15} /> : <Moon size={15} />}
          </button>

          <button
            type="button"
            onClick={() => setSettingsOpen(true)}
            className="flex h-7 w-7 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong"
            aria-label="Open settings"
            title="Settings"
          >
            <Gear size={15} />
          </button>
        </header>

        {app.activeSession ? (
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
        ) : (
          <div className="flex flex-1 flex-col items-center justify-center bg-bg p-6 text-center">
            <PledMark size={48} className="mb-4" />
            <h2 className="m-0 text-[16px] font-semibold text-strong">
              {app.hosts.length === 0
                ? "Connect to a Pled Harness host"
                : app.connection.state === "connected"
                  ? "Select or start a session"
                  : "Connecting securely via Noise"}
            </h2>
            <p className="mt-2 max-w-md text-[13px] leading-relaxed text-dim">
              {app.hosts.length === 0
                ? "Pair using a one-time pled://pair/1/… code or QR from your host daemon. Traffic stays end-to-end encrypted with Noise in WebAssembly."
                : app.connection.state === "connected"
                  ? "Pick an existing session in the sidebar or create a new one in a host directory."
                  : "Keys are unlocked locally in your browser and never leave this device."}
            </p>
            <div className="mt-5 flex flex-wrap justify-center gap-2">
              {app.hosts.length === 0 && (
                <button
                  type="button"
                  onClick={() => app.setHostModalOpen(true)}
                  className="tap inline-flex h-7 items-center gap-1.5 rounded-md bg-accent px-3 text-[12.5px] font-semibold text-accent-ink hover:bg-strong"
                >
                  <Plus size={14} />
                  <span>Pair a host</span>
                </button>
              )}
              {app.hosts.length > 0 && app.connection.state !== "connected" && (
                <button
                  type="button"
                  onClick={() => app.setHostModalOpen(true)}
                  className="tap h-7 rounded-md border border-line2 bg-transparent px-3 text-[12.5px] text-fg hover:border-faint hover:bg-hover hover:text-strong"
                >
                  Manage hosts
                </button>
              )}
            </div>
          </div>
        )}

        <Composer
          value={app.composerDraft}
          onChange={app.setComposerDraft}
          onSend={(text) => void app.sendMessage(text)}
          onInterrupt={() => void app.interrupt()}
          turnActive={Boolean(app.activeSession?.turnActive)}
          disabled={!app.activeSession || app.connection.state !== "connected"}
          models={app.models}
          currentModel={app.activeSession?.meta.model}
          currentEffort={app.activeSession?.meta.effort}
          currentMode={app.activeSession?.meta.mode}
          onSetModel={(route) => void app.setModel(route)}
          onSetEffort={(effort) => void app.setEffort(effort)}
          onSetMode={(mode) => void app.setMode(mode)}
          uploads={app.uploads}
          onQueueFiles={app.queueFiles}
          onRemoveUpload={app.removeUpload}
        />
      </main>

      {app.activeSession && (
        <ActivityDrawer
          open={drawerOpen}
          onClose={() => setDrawerOpen(false)}
          tasks={app.activeSession.tasks}
          agents={app.activeSession.agents}
          plan={app.activeSession.plan}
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
      />

      {app.toasts.length > 0 && (
        <div
          role="region"
          aria-label="Notifications"
          className="pointer-events-none fixed inset-x-4 top-12 z-50 flex flex-col items-center gap-2 sm:left-auto sm:right-4 sm:items-end"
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
            const borderCls =
              t.level === "error"
                ? "border-danger/45"
                : t.level === "warn"
                  ? "border-warn/45"
                  : t.level === "success"
                    ? "border-ok/35"
                    : "border-line2";
            const Icon =
              t.level === "error"
                ? WarningCircle
                : t.level === "warn"
                  ? Warning
                  : t.level === "success"
                    ? Check
                    : Info;
            return (
              <div
                key={t.id}
                role={isUrgent ? "alert" : "status"}
                aria-live={isUrgent ? "assertive" : "polite"}
                onMouseEnter={() => app.pauseToast(t.id)}
                onMouseLeave={() => app.resumeToast(t.id)}
                className={`toast-enter pointer-events-auto flex w-auto min-w-[220px] max-w-[min(360px,100%)] items-start gap-2.5 rounded-md border bg-raised px-3 py-2 text-[12px] shadow-[var(--shadow-pop)] ${borderCls}`}
              >
                <span
                  className={`mt-0.5 flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-sm ${badgeCls}`}
                >
                  <Icon size={13} weight="bold" />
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
                  className="tap mt-0.5 flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-sm text-dim hover:bg-hover hover:text-strong"
                >
                  <X size={13} />
                </button>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}

