## GUI shell: window chrome, sidebar, tabs, toasts, remote windows. Keys start with `shell-`.

## Provider sign-in and API key errors (shown in the Settings notice).
shell-auth-error-not-connected = not connected to daemon
shell-auth-error-bridge-unavailable = daemon bridge unavailable
# { $host } is the name of the remote host.
shell-auth-error-custom-provider-remote = custom providers are set up in the config.toml on { $host }
shell-auth-error-config-write = failed to write provider config: { $error }
shell-auth-error-config-task = config write task failed: { $error }

## Prompt submission: image warnings and toasts.
# { $max } is a number.
shell-image-warn-too-many = At most { $max } images per message; extra image(s) skipped
# { $index } is the 1-based position of an unnamed image.
shell-image-default-label = image { $index }
shell-image-warn-too-large = Skipped { $label }: exceeds { $mib } MiB image limit
shell-image-warn-total-too-large = Skipped { $label }: exceeds { $mib } MiB total image limit
shell-image-warn-empty = Skipped { $label }: image has no bytes or path
# { $count } is the number of files being sent to the remote host before the message goes out.
shell-upload-title = Sending { $count } file(s) to { $host }
shell-upload-body = The message goes out when the host has them.
# { $name } is the file that failed, { $host } the remote host.
shell-upload-failed-title = Could not send { $name } to { $host }
shell-upload-local-failed-title = Could not send { $name } to daemon
shell-upload-failed-body = The message was not sent: { $error }
shell-toast-needs-terminal-title = needs a terminal
# { $command } is a shell command.
shell-toast-needs-terminal-body = `{ $command }` is interactive; run it in an external terminal
shell-toast-no-model-title = No model selected
shell-toast-no-model-body = Connect a provider in Settings → Providers, then pick a model to start a session.
shell-toast-command-cancelled = cancelled running command
shell-toast-no-effort-control = This model has no reasoning effort control

## Voice microphone right-click menu.
shell-voice-menu-devices = Input device
shell-voice-menu-live-mode = Live mode (auto-send on pause)
shell-voice-menu-noise-suppression = Noise suppression
shell-voice-menu-choose-model = Choose voice model…
shell-voice-menu-settings = Voice settings…

## Eviction notice.
# { $cap } is a number, { $label } the CLI name (Claude Code, Antigravity).
shell-eviction-message = Pled Harness keeps at most { $cap } { $label } processes running. The least recently used idle session was paused; it resumes automatically on its next message. Change the limit in Settings › Providers.

## File and output viewer status lines.
shell-viewer-loading = Loading…
shell-viewer-nothing = Nothing loaded.
# { $count } is the number of entries, { $more } is "+" when the list is cut.
shell-viewer-items = { $count }{ $more } items
# { $size } is a size such as "12.5 KiB".
shell-viewer-binary = binary · { $size }
# { $from }, { $to } and { $total } are sizes such as "64.0 KiB".
shell-viewer-range = { $from } – { $to } of { $total }
shell-viewer-range-stored = { $from } – { $to } of { $total } (stored result, not the command's whole output)
shell-viewer-label-loading = { $label } · loading…
# { $value } is a number.
shell-size-bytes = { $value } B
shell-size-kib = { $value } KiB
shell-size-mib = { $value } MiB

## App errors, daemon connection, and turn failure toasts.
shell-toast-turn-failed = turn failed
shell-toast-daemon-connect-failed = daemon connection failed

## Remote host errors, session listing, and connect dialog.
# { $host } is the remote host name.
shell-remote-no-sessions-title = No sessions on { $host } yet
shell-remote-no-sessions-body = Type a folder on { $host } to start the first one
shell-remote-list-failed-title = Could not list the sessions on { $host }
shell-remote-setting-unchanged-title = Setting not changed
shell-remote-setting-unchanged-body = { $key } belongs to { $host }: change it in the config.toml on { $host }
shell-remote-pairing-unusable = The saved pairing is unusable: { $error }
# { $name } is the quoted invalid remote name.
shell-remote-error-invalid-name = invalid remote name { $name }: use letters, digits, '.', '-' or '_' (at most 64, not starting with '.')
# { $names } is a comma-separated list of paired remote names.
shell-remote-error-ambiguous = several remotes are paired ({ $names }); name one: pled --remote <name>
shell-remote-error-list = cannot read the paired remotes in { $path }: { $error }
shell-remote-dialog-title = Connect to a remote Pled Harness
shell-remote-field-code-placeholder = Pairing code
shell-remote-field-name-placeholder = e.g. vps
shell-remote-field-device-placeholder = This computer
shell-remote-error-empty-code = Paste the pairing code the host printed
shell-remote-error-empty-device = Name this computer: the host lists it by that name
shell-remote-error-already-paired = { $name } is paired already: connect to it above, or pick another name
shell-remote-error-pair-task = the pairing task failed: { $error }
shell-remote-button-connect = Connect
shell-remote-dialog-intro = This window will drive the Pled Harness daemon on another machine through the relay. Nothing runs on this computer but the window.
shell-remote-paired-hosts = Paired hosts
shell-remote-pair-new-host = Pair a new host
shell-remote-pair-instructions = On the host, run `pled remote pair` (or open Settings › Remote there) and paste the code it prints.
shell-remote-label-code = Pairing code
shell-remote-label-host-name = Name for the host
shell-remote-label-device-name = This computer's name on the host
shell-remote-button-pairing = Pairing…
shell-remote-button-pair = Pair and connect

## Theme file actions and hot-reload warnings.
shell-theme-dir-create-error = cannot create { $path }: { $error }
shell-theme-dir-toast-title = themes folder
shell-theme-exported-title = theme exported
shell-theme-exported-body =
    { $path }
    Edit it, or add `extends` and keep only what differs.
shell-theme-export-failed-title = export failed
shell-theme-import-prompt = Import Zed theme
shell-theme-import-failed-title = import failed
shell-theme-file-dialog-error = file dialog: { $error }
shell-theme-imported-title = imported { $count } theme(s)
shell-theme-file-too-large = file is larger than 2 MiB
shell-theme-warnings-more = and { $count } more
shell-theme-warnings-title = theme warnings
shell-theme-not-applied = theme { $name } not applied

## Window titles.
shell-window-title-remote = { $name } (remote) · { $product }
shell-settings-window-title = { $product } settings
shell-window-title = { $product }: { $line }
# The playful line after the product name in the window title.
shell-window-line-0 = Pled your case, not your wallet
shell-window-line-1 = Objection! The tests pass
shell-window-line-2 = The defense rests, the daemon does not
shell-window-line-3 = Warm, cozy and type-checked
shell-window-line-4 = Knitting a diff one hunk at a time
shell-window-line-5 = Your honor, I can explain this regex
shell-window-line-6 = Pleading the fifth refactor
shell-window-line-7 = Zero timers while you nap
shell-window-line-8 = No tokens were harmed
shell-window-line-9 = Case closed, branch merged
shell-window-line-10 = Tucked in with a fresh context window
shell-window-line-11 = It compiled, we swear
shell-window-line-12 = Same agent, softer blanket
shell-window-line-13 = Billable hours: zero
shell-window-line-14 = Motion to dismiss the flaky test
shell-window-line-15 = Woven from Rust, not wool

## Model promo badge and tooltip.
shell-promo-tooltip = { $percent }% off, { $from_local }–{ $until_local } your time every day ({ $from_provider }–{ $to_provider } { $utc } at the provider).
shell-promo-chip-until = −{ $percent }% until { $until }

## Subscription rate-limit labels.
shell-rate-5h = 5h
shell-rate-1d = 1d
shell-rate-7d = 7d
shell-rate-monthly = monthly
shell-rate-5h-named = 5h { $name }
shell-rate-7d-named = 7d { $name }
shell-rate-quota = quota
shell-rate-value-resets = { $pct }% · resets { $time }

## Context popover and snapshot.
shell-context-no-model = No model
shell-context-popover-title = Context & Usage
shell-context-window = Window
shell-context-io = Input / Output
shell-context-cache-hit = Cache hit
shell-context-turns-cost = Turns / Cost
shell-context-subscription-quota = Subscription quota
shell-context-view-button = Context view
shell-context-compact-button = Compact now
shell-context-reset-title = Saved resets
shell-context-reset-available = Available
shell-context-reset-button = Reset usage
shell-context-reset-cancel = Cancel
shell-context-reset-confirm-prompt = Spend one saved reset now? It resets your Codex usage window.
shell-context-pruned-earlier = { $count ->
    [one] { $count } result already replaced by stubs
   *[other] { $count } results already replaced by stubs
}

## Effort popover.
shell-effort-popover-title = Reasoning effort
shell-effort-mode-manual = Manual
shell-effort-mode-decider = Auto (Decider)
shell-effort-mode-tool = Auto (Tool)
shell-effort-auto-unsupported = Auto effort requires a model with cache-safe mid-conversation effort updates.
shell-effort-auto-decider-hint = A lightweight model picks reasoning effort before each turn without busting the prompt cache.
shell-effort-auto-tool-hint = The active model can adjust its own reasoning effort mid-conversation via the set_effort tool.
shell-effort-live-cache-hint = Changing effort mid-conversation keeps your prompt cache warm on this model.

## Eviction notice dialog.
shell-eviction-dont-show = Don't show again
shell-eviction-title = Idle CLI session paused
shell-eviction-open-settings = Open settings
shell-eviction-ok = OK

## Keyboard shortcuts catalog.
shell-shortcut-section-navigation = Navigation
shell-shortcut-section-model-turn = Model & Turn
shell-shortcut-section-transcript = Transcript
shell-shortcut-section-composer = Composer
shell-shortcut-section-application = Application
shell-shortcut-command-palette = Command palette
shell-shortcut-switch-session = Switch session
shell-shortcut-new-session = New session
shell-shortcut-new-session-folder = New session in a folder…
shell-shortcut-toggle-sidebar = Toggle sidebar
shell-shortcut-toggle-rail = Toggle activity panel
shell-shortcut-context-view = Context view
shell-shortcut-settings = Settings
shell-shortcut-shortcuts = Keyboard shortcuts
shell-shortcut-model-picker = Model picker
shell-shortcut-cycle-effort = Cycle effort
shell-shortcut-cycle-mode = Cycle permission mode
shell-shortcut-stop-turn = Stop running turn
shell-shortcut-toggle-last-tool = Toggle last tool output
shell-shortcut-next-session = Next session
shell-shortcut-prev-session = Previous session
shell-shortcut-session-slot = Session by position
shell-shortcut-note-session-slot = Counted down the sidebar.
shell-shortcut-zoom-in = Zoom in
shell-shortcut-zoom-out = Zoom out
shell-shortcut-zoom-reset = Reset zoom
shell-shortcut-retry = Retry last message
shell-shortcut-note-retry = Only when no turn runs and nothing is queued.
shell-shortcut-clear-chat = Clear chat
shell-shortcut-note-clear-chat = Same as /clear.
shell-shortcut-find = Find in conversation
shell-shortcut-note-find = Enter: next hit. Esc: close.
shell-shortcut-jump-message = Go to one of your messages
shell-shortcut-prev-own-message = Previous own message
shell-shortcut-next-own-message = Next own message
shell-shortcut-transcript-top = Top of conversation
shell-shortcut-transcript-bottom = End of conversation
shell-shortcut-note-empty-composer = With an empty composer.
shell-shortcut-copy-selection = Copy selection
shell-shortcut-copy-last-reply = Copy last reply
shell-shortcut-note-copy-last-reply = With an empty composer. In the selection menu: copy as Markdown.
shell-shortcut-send-steer = Send / steer message
shell-shortcut-recall-history = Recall sent messages
shell-shortcut-note-recall-history = On an empty draft; Down returns. With queued messages Up edits the queue.
shell-shortcut-undo = Undo
shell-shortcut-redo = Redo
shell-shortcut-paste-plain = Paste as plain text
shell-shortcut-slash-commands = Slash commands
shell-shortcut-mention-files = Mention project files
shell-shortcut-voice-input = Voice input
shell-shortcut-note-voice-input = Tap to toggle, hold for push-to-talk.
shell-shortcut-quit = Quit Pled Harness

## Go-to-message modal.
shell-jump-placeholder = Go to one of your messages…
shell-jump-no-matches = No message matches.
shell-jump-attachment = (attachment)

## Activity rail overview and cards.
shell-rail-title = Activity
shell-rail-empty = Plan, subagents, background tasks, and changes appear here during a turn.
shell-rail-card-changes = Changes
shell-rail-cache-percent = cache { $pct }%
shell-rail-no-cache = no cache yet
shell-rail-card-context = Context
shell-rail-card-plan = Plan
shell-rail-agents-active = { $count } active
shell-rail-card-agents = Agents
shell-rail-more-agents = Load more agents
shell-rail-card-background = Background
# The sidekick's card in the Activity rail (Devin Fusion).
shell-sidekick-status-asking = asking the lead
shell-sidekick-status-working = working

## Activity rail detail: agents, files, output, background tasks, and diffs.
shell-rail-detail-output = Output
shell-rail-kv-status = Status
shell-rail-kv-model = Model
shell-rail-kv-effort = Effort
shell-rail-kv-tokens = Tokens
shell-rail-tokens-in-out = { $input } in · { $output } out
shell-rail-kv-duration = Duration
shell-rail-earlier-items = { $count } earlier item(s)
shell-rail-no-transcript-items = No transcript items loaded yet.
shell-rail-agent-stop = Stop
shell-rail-agent-steer = Steer
shell-rail-file-remote-open-off = On { $host }: opening it on this computer is off.
shell-rail-file-open-folder = Open folder
shell-rail-file-open-browser = Open in browser
shell-rail-file-preview = Preview
shell-rail-file-open-editor = Open in editor
shell-rail-webview-back = Back
shell-rail-webview-forward = Forward
shell-rail-webview-reload = Reload
shell-rail-webview-devtools = DevTools
shell-rail-webview-source = Source
shell-rail-webview-open-browser = Open in browser
shell-rail-webview-loading = Loading…
shell-rail-webview-fallback-feature = Live WebView is not compiled into this build (rebuild with --features webview after installing webkit2gtk-4.1). Showing static screenshot preview.
shell-rail-webview-fallback-wayland = Live WebView requires an X11/XWayland window handle; native Wayland cannot embed WebKitGTK child views. Showing static screenshot preview.
shell-rail-file-empty-folder = Empty folder.
shell-rail-file-not-text = { $name } is not a text file.
shell-rail-file-empty-file = Empty file.
shell-rail-file-copy = Copy
shell-rail-file-copy-page = Copy page
shell-rail-file-copied = Copied
shell-rail-file-copy-path = Copy path
shell-rail-file-path-copied = Path copied
shell-rail-file-reload = Reload
shell-rail-file-mode-rendered = Preview
shell-rail-file-mode-source = Source
shell-rail-file-lines = { $count ->
    [one] { $count } line
   *[other] { $count } lines
}
shell-rail-output-nav-first = First
shell-rail-output-nav-prev = Prev
shell-rail-output-nav-next = Next
shell-rail-output-nav-last = Last
shell-rail-output-copy-page = Copy page
shell-rail-output-empty = No output.
shell-rail-output-range-loading = { $range } · loading…
shell-rail-output-loading = Loading the output…
shell-rail-output-no-page = No page loaded.
shell-rail-task-status-running = running
shell-rail-task-status-completed = completed
shell-rail-task-status-failed = failed
shell-rail-task-status-killed = killed
shell-rail-kv-progress = Progress
shell-rail-kv-errors-warnings = Errors / Warnings
shell-rail-task-filter-all = All
shell-rail-task-filter-problems = Problems
shell-rail-task-kill = Kill
shell-rail-task-ack = Acknowledge
shell-rail-task-no-output = No output lines.
shell-rail-task-exit-code = exit { $code }
shell-rail-diff-touched = Touched
shell-rail-diff-ops = { $count ->
    [one] { $count } op
   *[other] { $count } ops
} (+{ $added } -{ $removed })
shell-rail-diff-loading = Loading the diff…
shell-rail-diff-empty = No uncommitted changes.

## Shell root, actions, folders, embedded host, and key shortcut toasts.
shell-rail-steer-placeholder = Steer subagent…
shell-toast-bridge-startup-failed = bridge startup failed
shell-queued-image-attachment = (image attachment)
shell-toast-not-a-folder = not a folder
shell-folder-dialog-prompt = Open folder
shell-toast-folder-dialog-failed = could not open the folder dialog
shell-remote-link-not-opened = Not opened here
shell-remote-link-on-host = { $target } is on { $host }
shell-attach-failed = could not attach
shell-attach-choose-model = choose a model first
shell-attach-not-connected = Pled Harness is not connected
shell-attach-not-sent = not sent
shell-toast-no-own-messages = No messages of yours here yet
shell-toast-retry-wait-turn = Retry waits for the running turn to end
shell-toast-retry-queued = Retry is off while messages are queued
shell-toast-nothing-to-retry = Nothing to retry yet
shell-toast-copied-last-reply = Copied the last reply
shell-toast-no-reply-to-copy = No reply to copy yet
shell-palette-connect-remote-title = Connect to a remote Pled Harness…
shell-palette-connect-remote-desc = Drive the agent on another machine (a VPS) in a new window
shell-toast-cannot-delete-busy-session = The open or working session cannot be deleted
shell-toast-too-many-pinned-projects = Too many pinned projects; unpin one first

## Sidebar and session context menus.
shell-menu-rename-placeholder = Session name…
shell-menu-cancel = Cancel
shell-menu-delete-confirm = Delete
shell-menu-rename = Rename
shell-menu-pin = Pin
shell-menu-unpin = Unpin
shell-menu-archive = Archive
shell-menu-delete = Delete…
shell-menu-copy-id = Copy session id
shell-menu-open-folder = Open folder
shell-menu-delete-empty = Delete empty sessions
shell-menu-pin-project = Pin project
shell-menu-unpin-project = Unpin project
shell-menu-spoiler = Spoiler
shell-menu-reveal = Reveal
shell-menu-spoiler-all = Spoiler all sessions
shell-menu-reveal-all = Reveal all sessions
shell-menu-spoiler-count = Spoiler { $count }
shell-menu-reveal-count = Reveal { $count }
shell-spoiler-hidden-title = Hidden session
shell-menu-confirm-delete-one = Delete “{ $title }”? Its history is removed for good.
shell-menu-confirm-delete-many = Delete { $count } sessions? Their history is removed for good.
shell-menu-confirm-delete-empty = Delete { $count } empty sessions? This cannot be undone.
shell-menu-archive-count = Archive { $count }
shell-menu-delete-count = Delete { $count }…
shell-sidebar-daemon-version = { $version }
shell-sidebar-daemon-connected = daemon connected
shell-sidebar-connecting = connecting…
shell-sidebar-reconnecting = reconnecting #{ $attempt }
shell-sidebar-disconnected = disconnected
shell-sidebar-remote-state = remote { $host } · { $state }
shell-sidebar-new-session = New session
shell-sidebar-find-session = Find session
shell-sidebar-no-sessions = No sessions yet
shell-sidebar-group-pinned = Pinned
shell-sidebar-needs-you = needs you

## Toasts overlay.
shell-toast-turn-failed-detail = turn failed: { $detail }
shell-toast-cancel = Cancel
shell-toast-choose-model = Choose a model

## Daemon viewer, config, and auth outcome errors.
shell-error-not-connected-daemon = not connected to the daemon
shell-error-unexpected-reply = unexpected reply from the daemon
shell-error-unexpected-daemon-reply = unexpected daemon reply
shell-toast-tool-details-failed = could not load tool details
shell-toast-signed-in = Signed in
shell-config-save-failed = failed to save { $key }: { $error }
shell-config-reset-failed = failed to reset { $key }: { $error }
shell-diff-remote-note = the worktree is on { $host }: file diffs are not shown in a remote window

## Desktop GUI startup errors.
shell-gui-display-libraries = the desktop GUI cannot start: { $error }; install the missing libraries

## pled:// links (pled open-url, the OS opening a link)
remote-url-not-pled = this is not a pled:// link
# { $kind } is what follows pled:// in the link, shortened.
remote-url-unsupported = pled://{ $kind } links cannot be opened here: only pairing links (pled://pair/1/…) are supported
remote-url-bad-pair = the pairing link is damaged or incomplete: copy it again from the device that showed it

## The `pled` command for Terminal (macOS app: offered on the first launch, also in Settings › Shell)
shell-cli-title = Use Pled in Terminal?
shell-cli-offer = Install the pled command, so you can start Pled by typing pled in Terminal. This adds a link in /usr/local/bin and asks for your Mac password once.
shell-cli-hint-settings = You can install or remove it later in Settings › Shell.
shell-cli-not-now = Not now
shell-cli-install = Install
shell-cli-working = Waiting for the password prompt…
shell-cli-done = Done. Open a new Terminal window and type pled.
shell-cli-cancelled = The password prompt was closed and nothing was changed. You can install the command for your user only: that needs no password.
# { $error } is the message of the failed step.
shell-cli-failed = The command could not be installed: { $error }
shell-cli-install-user = Install for me only
# { $path } is the new link, under the home folder.
shell-cli-user-done = Installed at { $path }. If Terminal does not find pled, add this line to ~/.zshrc and open a new window:
shell-cli-copy-line = Copy line
shell-cli-ok = OK

## Voice input toasts
shell-voice-start-failed = Could not start voice input
shell-voice-mic-failed = Could not open microphone
shell-voice-error = Voice input error
shell-voice-too-short = Recording too short
shell-voice-empty = No speech detected

## Shortcuts and setup file import
shell-shortcut-send-now = Send now (next step; press twice to interrupt and run)
shell-setup-import-dialog-title = Choose a Pled setup file (.toml)
shell-setup-import-remote = Setup files can only be imported on the local machine
shell-setup-import-not-setup = That file is not a Pled setup file
shell-setup-import-failed = Could not read setup file
shell-setup-import-applied = Setup applied ({ $count } items)
shell-setup-import-partial = Setup applied: { $applied } succeeded, { $failed } failed
shell-setup-passphrase-title = Encrypted setup file
shell-setup-passphrase-desc = Enter the passphrase to decrypt and apply this setup file.
shell-setup-passphrase-placeholder = Passphrase
shell-setup-passphrase-apply = Decrypt and apply

## Anonymous bug reports and feedback
shell-report-bug-title = Report a bug
shell-report-bug-subtitle = Sent anonymously. Session prompts, files, paths, and secrets are never included.
shell-report-feedback-title = Send feedback
shell-report-feedback-subtitle = Share a feature idea or improvement anonymously.
shell-report-category-label = Category
shell-report-title-label = Title
shell-report-title-placeholder = Short summary of the issue
shell-report-desc-label = Description
shell-report-desc-placeholder = What happened and how to reproduce it
shell-report-msg-label = Suggestion
shell-report-msg-placeholder = What should we add or improve?
shell-report-include-diag = Include anonymous diagnostics (tools, OS, scrubbed logs)
shell-report-privacy-pending = Checking payload for leaks…
shell-report-privacy-passed = Privacy check passed ({ $bytes } B, { $kept } log lines kept, { $dropped } dropped)
shell-report-privacy-blocked = Privacy check blocked: { $reason }
shell-report-preview-show = Inspect exact payload JSON
shell-report-preview-hide = Hide payload JSON
shell-report-preview-empty = No payload preview yet.
shell-report-feedback-note = Only your message, category, app version, and OS name are sent. Checked locally before sending.
shell-report-submit = Send anonymously
shell-report-submitting = Sending…
shell-report-submitted = Sent anonymous report #{ $id }
shell-report-remote-unsupported = Reports can only be sent from the local machine
shell-report-daemon-unavailable = Local daemon is not connected
shell-report-cat-general = General
shell-report-cat-crash = Crash
shell-report-cat-ui = UI
shell-report-cat-tools = Tools
shell-report-cat-provider = Provider
shell-report-cat-remote = Remote
shell-report-cat-performance = Performance
shell-report-cat-other = Other
shell-report-fb-cat-feature = Feature
shell-report-fb-cat-improvement = Improvement
shell-report-fb-cat-ux = UX
shell-report-fb-cat-performance = Performance
shell-report-fb-cat-other = Other

## Usage view
usage-balance-available = Available { $amount }
usage-balance-label = Balance
usage-balance-total = Total { $amount }
usage-balance-used = Used { $amount }
usage-col-cache = Cache R/W
usage-col-cost = Cost
usage-col-input = Input
usage-col-model = Model
usage-col-output = Output
usage-col-project = Project
usage-col-provider = Provider
usage-col-requests = Reqs
usage-col-sessions = Sessions
usage-col-tokens = Tokens
usage-daily-scale-cost = Daily spend · peak { $max }
usage-daily-scale-tokens = Daily tokens · peak { $max }
usage-daily-tooltip-tokens = { $tokens } tokens · { $requests } requests
usage-empty-hint = No usage data recorded for this period yet.
usage-empty-loading-hint = Fetching local spend rollups and live provider quotas.
usage-empty-title = No usage data
usage-period-30d = 30d
usage-period-7d = 7d
usage-period-all = All
usage-period-today = Today
usage-quota-used-left = { $used }% used · { $left }% left
usage-quotas-empty = No live quotas, balances, or reset credits reported yet.
usage-reset-available = { $count } available
usage-reset-confirm = Confirm redeem
usage-reset-credits-label = Reset credits
usage-reset-now = resetting now
usage-reset-redeem = Redeem reset
usage-reset-redeeming = Redeeming…
usage-resets-in = resets in { $left }
usage-section-by-model = By model
usage-section-by-project = By project
usage-section-by-provider = By provider
usage-section-daily = Daily trend
usage-section-quotas = Live quotas & balances
usage-status-loading = Loading…
usage-summary-cache = Cache hit
usage-summary-cache-detail = read { $read } · write { $write }
usage-summary-cost = Local spend
usage-summary-cost-note = Estimated from priced requests
usage-summary-requests = Requests
usage-summary-requests-note = Recorded in local SQLite store
usage-summary-tokens = Total tokens
usage-summary-tokens-detail = in { $input } · out { $output } · reason { $reasoning }
usage-title = Usage & quotas
usage-unpriced-count = { $count } unpriced requests
usage-updated-ago = updated { $ago }
usage-cost-about-api = about { $cost } on API
usage-cost-about-api-compact = ~{ $cost } API
usage-summary-api-note = Reference API equivalent
usage-summary-api-mixed-note = { $billed } billed · ~{ $api } API est.
usage-summary-api-with-unpriced = Reference API equiv. · { $count } unpriced
usage-summary-cache-saved = ~{ $saved } saved · { $read } / { $write }
usage-section-activity = Activity
usage-activity-subtitle = { $tokens } tokens · trailing { $weeks } weeks
usage-stat-current-streak = Current streak
usage-stat-longest-streak = Longest streak
usage-stat-active-days = Active days
usage-stat-peak-day = Peak day
usage-stat-daily-avg = Daily avg
usage-stat-streak-days = { $days }d
usage-stat-active-ratio = { $active } / { $total }
usage-stat-avg-tokens = { $tokens } / day
usage-heatmap-less = Less
usage-heatmap-more = More
usage-heatmap-weekday-mon = Mon
usage-heatmap-weekday-wed = Wed
usage-heatmap-weekday-fri = Fri
usage-heatmap-tooltip-empty = No activity
usage-trend-tokens = Tokens
usage-trend-cost = Cost
usage-token-mix-title = Token mix
usage-token-mix-input = Input
usage-token-mix-cache-read = Cache read
usage-token-mix-cache-write = Cache write
usage-token-mix-output = Output
usage-token-mix-reasoning = Reasoning

## Rail preview, find, and agent detail pagination
shell-rail-file-doc-preview = Preview
shell-rail-file-open-viewer = Open in viewer
shell-rail-file-doc-empty = No preview text extracted from { $name }.
shell-rail-find-prev = Previous match
shell-rail-find-next = Next match
shell-rail-find-close = Close find
shell-rail-find-placeholder = Find in panel…
shell-rail-agent-load-older = Load older
shell-rail-agent-loading-older = Loading…

## Notifications, live window title, session menu, and sidebar
shell-notify-turn-finished-title = Finished: { $session }
shell-notify-turn-finished-body = The agent finished its turn.
shell-notify-needs-attention-title = Needs attention: { $session }
shell-notify-needs-attention-body = The agent is waiting for your response.
shell-notify-turn-failed-title = Failed: { $session }
shell-notify-turn-failed-body = The turn stopped with an error.
shell-window-title-live = { $session } · { $product }
shell-window-title-live-remote = { $name } (remote) · { $session } · { $product }
shell-menu-clone = Clone
shell-menu-open-in-new-window = Open in new window
shell-sidebar-branched-from = Branched from { $parent }
shell-sidebar-cloned-from = Cloned from { $parent }
shell-sidebar-usage = Usage
shell-copy-copied = Copied to clipboard.
shell-palette-prompt-history = Search prompt history
