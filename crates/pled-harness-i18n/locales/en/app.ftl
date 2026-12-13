## Texts built by pled-harness-app for every client: error text, toasts, commands. Keys start with `app-`.

## Error summaries and hints (`error_text.rs`)

app-error-region-proxy-hint = Set a proxy for this provider in Settings → Providers → Proxy
app-error-turn-failed = Turn failed
app-error-turn-failed-region-blocked = turn failed{ $sep }region blocked
app-error-turn-failed-auth = turn failed{ $sep }auth
app-error-turn-failed-rate-limit = turn failed{ $sep }rate limit
app-error-turn-failed-network = turn failed{ $sep }network
app-error-turn-failed-config = turn failed{ $sep }config
app-error-turn-failed-content-policy = turn failed{ $sep }blocked by content policy
app-error-turn-failed-context-length = turn failed{ $sep }context length exceeded
app-error-context-length-hint = Shorten the request, start a new session, or switch to a model with a larger context window.
app-error-turn-failed-rejected = turn failed{ $sep }request rejected
app-error-turn-failed-malformed = turn failed{ $sep }malformed
app-error-turn-failed-http = turn failed{ $sep }http { $code }
app-error-turn-failed-timeout = turn failed{ $sep }timeout

## Notice lock (`lock.rs`)

app-lock-badge-holding = LOCK { $count }
app-lock-stats-off = notice lock: off
app-lock-stats-holding = notice lock: on, holding { $count ->
    [one] { $count } notice
   *[other] { $count } notices
}
app-lock-stats-holding-dropped = notice lock: on, holding { $count ->
    [one] { $count } notice
   *[other] { $count } notices
}, { $dropped } dropped
app-lock-stats-draining = notice lock: off, draining { $count ->
    [one] { $count } notice
   *[other] { $count } notices
}

## Prompt sending, paste caps, and queues (`app/prompt.rs`, `state/pasted_text.rs`, `state/barriers.rs`, `state/slots.rs`)

app-prompt-paste-truncated-title = Pasted text truncated to { $cap } bytes
app-prompt-paste-truncated-detail = { $bytes } bytes received
app-prompt-queue-full-title = Prompt queue full
app-prompt-queue-full-detail = Maximum { $max } prompts queued
app-prompt-request-queue-full = request queue full — not sent
app-prompt-not-sent-title = prompt not sent
app-prompt-not-sent-detail = press Enter to retry

app-paste-gone-title = Pasted text is gone
app-paste-gone-detail = { $token } no longer has its text; delete it or paste again
app-paste-too-large-title = Prompt too large to send
app-paste-too-large-detail = { $bytes } bytes with the pastes expanded; the limit is { $limit }

app-barriers-dropped-title = { $count ->
    [one] { $count } queued prompt dropped
   *[other] { $count } queued prompts dropped
}
app-barriers-dropped-detail = they belonged to the cleared conversation

app-slots-dropped-queue-title = Dropped { $count } queued prompt(s)
app-slots-dropped-queue-detail = too many sessions left with queued prompts
app-slots-queue-full = Prompt queue full; a queued prompt was dropped

## Slash commands: registry descriptions (`commands/registry.rs`, `commands/templates.rs`)

app-cmd-model-help = model palette: model, effort, sign-in
app-cmd-effort-help = reasoning effort
app-cmd-mode-help = permission mode
app-cmd-theme-help = switch color theme
app-cmd-menu-help = open the menu hub
app-cmd-config-help = settings
app-cmd-settings-help = settings — alias of /config
app-cmd-remote-help = pair a phone: remote control code and QR
app-cmd-telemetry-help = anonymous usage stats: status, on or off
app-cmd-reset-usage-help = saved ChatGPT usage resets: list them, or spend one with confirm
app-cmd-reset-usage-usage = Usage: /reset-usage [confirm]
app-cmd-reset-usage-no-model = No model is selected, so there is no provider whose saved usage resets to show.
app-cmd-reset-usage-unsupported = { $provider } has no saved usage resets; they come with a ChatGPT login.
app-cmd-reset-usage-none = No saved usage resets right now.
app-cmd-reset-usage-list = Saved usage resets: { $count }, the nearest { $expiry }. Spend one with /reset-usage confirm.
app-cmd-reset-usage-list-no-expiry = Saved usage resets: { $count }. Spend one with /reset-usage confirm.
app-cmd-reset-usage-reset = Saved usage reset spent: the usage window is reset.
app-cmd-reset-usage-already = That saved usage reset was already spent.
app-cmd-reset-usage-no-credit = There is no saved usage reset to spend.
app-cmd-reset-usage-nothing = Nothing to reset: the usage window is not limited right now, so no reset was spent.
app-cmd-reset-usage-busy = A saved usage reset is being spent already; try again in a moment.
app-cmd-reset-usage-failed = The saved usage reset was not spent ({ $code }).
app-reset-expires-in = expires in { $left }
app-reset-expired = has expired
app-duration-days-hours = { $days }d { $hours }h
app-duration-hours-minutes = { $hours }h { $minutes }m
app-duration-minutes = { $minutes }m
app-duration-under-a-minute = under a minute
app-cmd-sessions-help = pick a session
app-cmd-login-help = sign in to a model provider
app-cmd-mcp-help = manage MCP servers
app-cmd-plugins-help = manage plugins
app-cmd-keys-help = customize keybindings
app-cmd-editor-help = edit prompt in $EDITOR
app-cmd-import-help = import MCP servers and skills
app-cmd-analyze-help = where the tokens went, and whether the context held up
app-cmd-compact-help = compact the context now
app-cmd-clear-help = forget the conversation, keep the session
app-cmd-new-help = start a fresh session; this one stays in /sessions
app-cmd-export-help = save transcript as markdown
app-cmd-copy-help = copy the last answer; /copy code: its last code block
app-cmd-help-help = show keys and commands
app-cmd-quit-help = exit the client
app-cmd-init-help = write an AGENTS.md for this repository
app-cmd-skill-default = run the { $name } skill
app-cmd-skill-desc = skill: { $description }
app-cmd-mcp-prompt = MCP prompt '{ $prompt }' from { $server }
app-cmd-plugin = run plugin command '{ $name }'
app-cmd-template-default = prompt template
app-cmd-template-read-failed = Cannot read template { $path }: { $error }
app-cmd-template-too-large = Template { $path } is { $bytes } bytes; the limit is { $limit }

## Slash commands: execution notices (`commands/mod.rs`, `copy.rs`, `export.rs`, `model.rs`, `telemetry.rs`)

app-cmd-effort-no-control = This model has no reasoning effort control
app-cmd-effort-unsupported = effort { $effort } is not supported by the current model
app-cmd-effort-invalid = Invalid effort '{ $arg }'. Valid: { $valid }
app-cmd-mode-invalid = Invalid mode '{ $arg }'. Valid: build, auto, plan, bypass
app-cmd-analyze-needs-flag = /analyze needs --analyze-mode at startup
app-cmd-mcp-invalid-format = Invalid MCP prompt format: /{ $cmd }. Expected /mcp:<server>:<prompt>
app-cmd-unknown = Unknown command: /{ $name }. Type /help for commands, or start the line with a space to send it as a message.

app-cmd-copy-empty = Nothing to copy yet
app-cmd-copy-no-code = The last answer has no code block
app-cmd-copy-usage = Usage: /copy [code]

app-cmd-export-partial = Exported { $count } loaded items to { $path }; older history was not loaded (scroll up to load it, then export again)
app-cmd-export-ok = Exported { $count } items to { $path }
app-cmd-export-failed = Export to { $path } failed: { $error }

app-cmd-model-no-match = No model matches '{ $query }'. Closest: { $closest }. Run /model to browse.
app-cmd-model-not-chat = { $route } is not a chat model ({ $kind })

app-cmd-telemetry-usage = Usage: /telemetry [on|off|status]
app-cmd-telemetry-off = Anonymous usage stats are off; nothing is counted or sent. /telemetry on turns them on.
app-cmd-telemetry-on = Anonymous usage stats are on. /telemetry off stops them.
app-cmd-telemetry-id = Your id: { $id }
app-cmd-telemetry-page = Your page (see and delete everything sent): { $url }
app-cmd-telemetry-last-sent = Last report: { $hours } h ago
app-cmd-telemetry-never-sent = No report sent yet; the first goes out after a day.

## Markdown export (`commands/export.rs`)

app-export-bg-task-completed = Task completed: { $label }
app-export-bg-task-failed = Task failed: { $label }
app-export-bg-task-killed = Task killed: { $label }
app-export-bg-agent-completed = Agent completed: { $label }
app-export-bg-agent-failed = Agent failed: { $label }
app-export-bg-agent-killed = Agent killed: { $label }
app-export-warning = Warning: { $text }
app-export-user = User
app-export-images = { $count } image(s)
app-export-assistant = Assistant
app-export-reasoning = Reasoning
app-export-tool = Tool: { $name } - { $title }
app-export-notice-info = Info: { $text }
app-export-notice-success = Success: { $text }
app-export-notice-warn = Warning: { $text }
app-export-notice-error = Error: { $text }
app-export-permission = Permission: { $title }
app-export-question = Question
app-export-answer-label = Answer:
app-export-exit-code = exit { $code }
app-export-output-truncated = output truncated
app-export-agent-to = To { $name }:
app-export-agent-asks = { $name } asks:
app-export-agent-no-answer = No answer.
app-export-agent-failed = No answer: the orchestrator's turn failed.
app-export-agent-cancelled = Cancelled.

## Session and turn stats (`state/stats.rs`)

app-stats-cost-unpriced = unpriced
app-stats-cost-partial = ? + { $cost }

app-stats-verb-munched = Munched
app-stats-verb-chomped = Chomped
app-stats-verb-nibbled = Nibbled
app-stats-verb-crunched = Crunched
app-stats-verb-gobbled = Gobbled
app-stats-verb-devoured = Devoured
app-stats-verb-snacked = Snacked
app-stats-verb-feasted = Feasted
app-stats-verb-dotted = Dotted
app-stats-verb-waka = Waka-waka'd
app-stats-verb-chewed = Chewed
app-stats-verb-gnawed = Gnawed
# Completion clock: 12h or 24h.
app-stats-clock = 12h
app-stats-line = { $verb } for { $duration } · done { $done }

## Alerts and login toasts (`state/notices.rs`)

app-update-installed = updated to { $version } — restart Pled Harness to use it
app-update-available = update { $version } available — { $hint }
app-update-self = run `pled update`
app-update-managed = Update Pled Harness with { $owner }.
app-update-package-manager = Update Pled Harness with your package manager.

app-notice-turn-finished = Turn finished
app-notice-turn-failed = Turn failed: { $message }

app-login-title = Login
app-login-opened-browser = Opened browser to sign in to { $provider }: { $url }
app-login-open-url = Open this URL in your browser to sign in to { $provider }:
    { $url }
app-login-waiting = Waiting for authorization from { $provider }...
app-login-exchanging = Exchanging authorization code for { $provider }...
app-login-signed-in = Signed in
app-login-cancelled = Login cancelled: { $provider }
app-login-failed = Login failed: { $provider }

## Remote control (`state/remote.rs`)

app-remote-turned-on = Remote control was off: turned it on. Connecting to the relay…
app-remote-enable-failed = Could not turn Remote control on: { $error }
app-remote-relay-unreachable = Could not reach the relay. Check the connection and run /remote again.
app-remote-relay-unreachable-detail = Could not reach the relay ({ $detail }). Check the connection and run /remote again.
app-remote-pairing-header = Remote control: scan this in the Pled Harness app (valid 10 minutes, one device)
app-remote-pairing-code-prompt = or paste this code:

## Daemon events (`state/events.rs`, `state/client_events.rs`, `state/transcript_cell.rs`, `state/activity.rs`)

app-events-turn-failed = turn failed
app-events-permission-needed = Permission needed: { $title }
app-events-permission-allowed = Allowed: { $title }
app-events-permission-allowed-session = Allowed for session: { $title }
app-events-permission-allowed-project = Allowed for project: { $title }
app-events-permission-denied = Denied: { $title }
app-events-permission-denied-reason = Denied: { $title } — { $reason }
app-events-explain-notice = explain · { $level }: { $text }
app-events-question-needed = Question: { $question }
app-events-daemon-shutting-down = Daemon shutting down
app-events-stopped = Stopped
app-events-stopped-duration = Stopped · { $duration }

app-explain-level-none = none
app-explain-level-low = low
app-explain-level-medium = medium
app-explain-level-high = high
app-explain-level-catastrophic = catastrophic

app-daemon-restarted = daemon was running an older build · restarted it, session reattached
    { $versions }
app-daemon-kept-busy = daemon is running an older build · left running, a session is busy
    { $versions }
    run `pled daemon stop` once it is idle to switch to this build

app-activity-thinking = Thinking…
app-activity-thinking-ascii = Thinking...
app-activity-responding = responding…
app-activity-responding-ascii = responding...
app-activity-thinking-tokens = { $arrow } { $tokens } tokens

## Sessions, attach, onboarding, pickers (`state/session_list.rs`, `state/attach.rs`, `state/onboarding.rs`, `state/pickers.rs`)

app-sessions-search-too-long = a query of more than { $max } characters is not searched
app-sessions-bulk-archive-ok = archived { $done ->
    [one] { $done } session
   *[other] { $done } sessions
}
app-sessions-bulk-delete-ok = deleted { $done ->
    [one] { $done } session
   *[other] { $done } sessions
}
app-sessions-bulk-archive-failed = could not archive { $failed ->
    [one] { $failed } session
   *[other] { $failed } sessions
}: { $reason }
app-sessions-bulk-delete-failed = could not delete { $failed ->
    [one] { $failed } session
   *[other] { $failed } sessions
}: { $reason }
app-sessions-bulk-archive-mixed = archived { $done ->
    [one] { $done } session
   *[other] { $done } sessions
}, { $failed } failed: { $reason }
app-sessions-bulk-delete-mixed = deleted { $done ->
    [one] { $done } session
   *[other] { $done } sessions
}, { $failed } failed: { $reason }
app-session-archived = archived session
app-context-prune-nothing = nothing to prune
app-context-prune-done = pruned { $items } results, ~{ $tokens } tokens
app-panel-load-error-title = Panel load error

app-attach-missing-session-title = Previous session no longer exists
app-attach-missing-session-detail = Opened a new session instead.
app-attach-failed = attach failed: { $reason }

app-onboarding-no-model = no model configured · pick one to start
    sign in to a provider (enter on its header), then pick a model; /model reopens the picker
app-onboarding-no-model-key = no model configured · pick one to start
    sign in to a provider (enter on its header), then pick a model; { $key } or /model reopens the picker
app-onboarding-config-load-failed = config not loaded · { $error }
app-onboarding-config-issues = config: { $count ->
    [one] { $count } issue
   *[other] { $count } issues
} · ignored or repaired
app-onboarding-config-more = { $count } more not shown

app-pickers-effort-clamped = { $route } does not accept effort { $current }; asking for { $next }
app-pickers-effort-clamped-switch = { $route } does not accept effort { $current }; asking for { $next } with the switch

## Model prices (`model_catalog.rs`)

app-price-step = → { $prices } above { $size }

## Devin Fusion: the Lead and Sidekick selectors shared by the GUI picker and the TUI palette (`state/fusion_selectors.rs`)

app-fusion-lead = Lead
app-fusion-sidekick = Sidekick
app-fusion-lead-hint = Plans, delegates, reviews
app-fusion-sidekick-hint = Explores, implements, runs tests
app-fusion-no-model = Auto
app-fusion-error-zdr = Fusion needs a subagent and is unavailable while zero-data-retention (ZDR) is active.
app-fusion-error-provider = Fusion requires a Devin provider. “{ $provider }” is not a Devin provider.
app-fusion-error-lead = No frontier model is known on “{ $provider }” yet. Choose the lead manually.
app-fusion-error-mixed = Both Fusion models must use the same provider. { $route } is not on “{ $provider }”.
app-fusion-error-recursive = Fusion cannot be its own lead or sidekick.
app-fusion-error-restricted = { $route } is restricted for subagents. Choose another sidekick or set agents.allow_restricted = true.

## Project instruction files (`state/instructions.rs`, `/instructions`)

app-instructions-found = Instruction files for other agents are in this project but not loaded (only AGENTS.md and PLED.md are read by default):
app-instructions-foreign-label = rules of other agents (.cursor/rules, .clinerules, Copilot, Windsurf, Codex)
app-instructions-more = { $count } more
app-instructions-found-hint = To load them, run { $command }. Instructions go with every request, so enable only what you need.
app-instructions-large = Project instructions are large: about { $tokens } tokens go with every request ({ $reasons }).
app-instructions-reason-file-cut = { $file } is cut at { $cap } characters
app-instructions-reason-total-cut = the files together are cut at { $cap } characters
app-instructions-reason-over = more than { $limit } tokens
app-instructions-cost-cache = At the cache-read price that is about { $cost } per request, more when the cache is cold.
app-instructions-cost-input = At the input price that is about { $cost } per request.
app-instructions-large-hint = Shorten the files, or remove some from [context] instruction_files.
app-instructions-none = No instruction files are read in this project (AGENTS.md and PLED.md are looked for by default).
app-instructions-status = Instruction files read for this session, about { $tokens } tokens:
app-instructions-file = { $path } ({ $tokens } tokens)
app-instructions-file-cut = { $path } ({ $tokens } tokens, cut)
app-cmd-instructions-help = instruction files in use; enable CLAUDE.md, GEMINI.md or other agents' rules
app-cmd-instructions-usage = Usage: /instructions [enable <file name>|foreign ...]
app-cmd-instructions-bad-name = '{ $name }' is not a file name; use a bare name such as CLAUDE.md, or foreign.
app-cmd-instructions-saved = Saved. Sessions opened from now on read: { $targets }.
app-cmd-instructions-failed = Could not save the setting: { $error }

## Memory jobs reported by the daemon
app-memory-no-model = Choose a provider/model route in memory.embedding_model.
app-memory-unknown-route = Unknown embedding route: { $route }
app-memory-wrong-kind = { $route } is not an embedding model.
app-memory-provider-error = Embedding provider unavailable: { $error }
app-memory-unknown-local = unknown local model '{ $model }'
app-memory-missing = Local model '{ $model }' is not downloaded. Run `pled memory download`.
app-memory-size = { $file }: expected { $expected } bytes, received { $got }.
app-memory-checksum = { $file }: checksum mismatch (expected { $expected }, got { $got }). Nothing was installed.
app-memory-no-job = This memory job is no longer running.
app-memory-off = Memory embeddings are off. Set memory.embedder to local or provider first.
app-memory-shutdown = The daemon is shutting down.
app-memory-busy = Another memory job is already running.
app-memory-changed = Memory settings or job status changed. Try again.
app-memory-download-cancelled = Download cancelled.
app-memory-installed = Installed { $model } ({ $size }). Set memory.embedder to local to use it.
app-memory-download-failed = Download of { $model } failed: { $error }
app-memory-global = Global
app-memory-project = Project
app-memory-report = { $scope }: embedded: { $embedded }, vectors dropped: { $purged }, without a vector: { $unindexed }
app-memory-rebuilt = Index built for { $model }. { $report }
app-memory-reindex-cancelled = Rebuild cancelled. Some entries may still need vectors.
app-memory-reindex-failed = Rebuild failed: { $error }
app-memory-reindex-stopped = Rebuild stopped: { $error }
