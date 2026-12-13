## Human messages of the `pled` command line (not clap's help text, not logs).
## Keys start with `cli-<command>-`.

cli-i18n-current = Language in use: { $code } ({ $name })
cli-i18n-setting = Set by ui.language = "{ $value }"; "auto" follows the system.
cli-i18n-dir = Your language files go in { $dir }
cli-i18n-list-header = Available languages:
cli-i18n-list-row = { $code }  { $name } ({ $source })
cli-i18n-source-builtin = built in
cli-i18n-source-builtin-user = built in, overridden by your file
cli-i18n-source-user = your file
cli-i18n-export-wrote = Wrote the template to { $file }.
cli-i18n-export-exists = { $file } already exists; pass --force to overwrite it.
cli-i18n-check-read-failed = Cannot read { $file }: { $reason }
cli-i18n-check-intro = { $file } against English ({ $total } messages):
cli-i18n-check-syntax = { $count ->
    [one] { $count } line could not be read.
   *[other] { $count } lines could not be read.
}
cli-i18n-check-missing = { $count ->
    [one] { $count } message is missing and will show in English:
   *[other] { $count } messages are missing and will show in English:
}
cli-i18n-check-unused = { $count ->
    [one] { $count } message does not exist in English (a typo, or a removed message):
   *[other] { $count } messages do not exist in English (typos, or removed messages):
}
cli-i18n-check-mismatch = { $count ->
    [one] { $count } message has different placeables than English:
   *[other] { $count } messages have different placeables than English:
}
cli-i18n-check-mismatch-row = { $id }: English uses { $english }, the file uses { $found }
cli-i18n-check-none = none
cli-i18n-check-ok = The file is consistent with English.
cli-i18n-check-bad = The file has problems (missing messages alone are fine).

## pled daemon
cli-daemon-status = pid: { $pid }, version: { $version }
cli-daemon-not-running = not running
cli-daemon-stop-failed = failed to stop daemon
cli-daemon-stopped = daemon stopped
cli-daemon-stop-pending = daemon will exit once idle ({ $work }); attached clients will be disconnected — use --force to stop now

## pled serve
cli-serve-spawn-failed = failed to spawn detached daemon
cli-serve-exe-failed = failed to determine the current executable
cli-serve-daemon-build-failed = failed to build the daemon
cli-serve-daemon-run-failed = the daemon stopped with an error

## pled sessions
cli-sessions-deleted = deleted { $id }
cli-sessions-connect-failed = failed to connect to daemon
cli-sessions-request-failed = daemon request failed
cli-sessions-daemon-error = daemon error: { $message }
cli-sessions-col-updated = updated
cli-sessions-col-title = title
cli-sessions-just-now = just now
cli-sessions-minutes-ago = { $count }m ago
cli-sessions-hours-ago = { $count }h ago
cli-sessions-days-ago = { $count }d ago

## pled update
cli-update-http-client-failed = cannot build the HTTP client
cli-update-listing-failed = cannot read the release listing
cli-update-current = current: { $version } ({ $variant })
cli-update-no-release = latest:  no { $variant } release is published
cli-update-dev-hint = this build is not a published release; pass --variant v3|v4|musl (Windows: windows-v3|windows-v2) to follow one
cli-update-latest = latest:  { $version }
cli-update-up-to-date = up to date
cli-update-available = update available: run `pled update`
cli-update-cannot-replace = cannot update this binary in place: { $reason }
cli-update-install-hint = update it with: { $command }
cli-update-not-updated = not updated
cli-update-downloading = downloading { $name } ...
cli-update-done = updated to { $version } ({ $path })
cli-update-restart-hint = restart Pled Harness to use it; a running daemon keeps the old version until `pled daemon stop`
cli-update-install-failed = update failed: { $error }

## Interactive launch
cli-interactive-chdir-failed = failed to change directory to { $dir }
cli-interactive-resume-hint = Resume this session with:
cli-interactive-gui-fallback = pled: { $error }; falling back to TUI
cli-interactive-no-display-fallback = pled: no graphical display (WAYLAND_DISPLAY/DISPLAY unset); falling back to TUI

## pled remote connect
cli-remote-connect-bad-code = the pairing code
cli-remote-connect-pair-failed = pairing failed
cli-remote-connect-paired = paired as "{ $name }"; identity saved to { $path }
cli-remote-connect-no-identity = no identity at { $path }; pass a pairing code to pair first
cli-remote-connect-host-failed = connecting to the host failed
cli-remote-connect-host-closed = the host closed the session
cli-remote-connect-connected = connected to Pled Harness { $version }
cli-remote-connect-hello-refused = the daemon refused the hello: { $message }
cli-remote-connect-sessions-count = { $count } session(s)
cli-remote-connect-list-failed = listing sessions failed: { $message }
cli-remote-connect-listening = listening for events for { $seconds } s
cli-remote-tui-pair-prompt = Paste the pairing code shown by `pled remote pair` on the host:
cli-remote-tui-pair-read-failed = failed to read the pairing code
cli-remote-tui-folder-read-failed = failed to read the folder
cli-remote-tui-pair-no-terminal = pairing needs the code typed on a terminal (or pair first with `pled remote connect`)
cli-remote-tui-pair-empty = no pairing code entered
cli-remote-tui-folder-prompt = Folder on the host for the first session:
cli-remote-tui-folder-no-terminal = the host has no session yet, and choosing its first folder needs a terminal
cli-remote-tui-folder-empty = no folder entered

## pled remote (host)
cli-remote-connect-daemon-failed = failed to connect to the daemon
cli-remote-daemon-no-answer = the daemon did not answer
cli-remote-enable-failed = failed to turn remote control on
cli-remote-turned-on = Remote control was off; turned it on.
cli-remote-no-offer = the daemon did not return a pairing offer
cli-remote-pair-cancelled = Cancelled; the code no longer works.
cli-remote-paired = Paired "{ $name }" ({ $id }).
cli-remote-no-detail = no detail
cli-remote-relay-connecting = Connecting to the relay at { $url }…
cli-remote-relay-unreachable = The relay is unreachable ({ $detail }); still trying…
cli-remote-daemon-closed = the daemon closed the connection
cli-remote-relay-off-timeout = the daemon did not turn remote control on within { $wait } s; check `remote.relay_url` in config.toml (and the daemon log), then run this again
cli-remote-relay-unreachable-timeout = could not reach the relay { $url } within { $wait } s ({ $detail }); check this machine's network and run this again
cli-remote-relay-timeout = the relay { $url } did not answer within { $wait } s; run this again
cli-remote-code-closed = the code expired or was closed before a device used it
cli-remote-code-expired = the code expired before a device used it
cli-remote-revoked = Revoked "{ $name }" ({ $id }).
cli-remote-expiry-minutes = { $count } min
cli-remote-expiry-seconds = { $count } s
cli-remote-scan-qr = Scan this in the Pled Harness app on your phone:
cli-remote-qr-too-narrow = The terminal is { $have } columns wide and the QR code needs { $need }: widen it and run this again, or paste the code below into the app.
cli-remote-pairing-code = Pairing code (paste it into the Pled Harness app):
cli-remote-offer-valid = Valid for { $expiry }, one device, one use.
cli-remote-offer-waiting = Waiting for a device… (Ctrl-C cancels)
cli-remote-devices-none = No devices are paired. Run `pled remote pair`.
cli-remote-devices-col-id = id
cli-remote-devices-col-name = name
cli-remote-devices-col-paired = paired
cli-remote-devices-col-state = state
cli-remote-device-connected = connected
cli-remote-device-last-seen = last seen { $ago }
cli-remote-device-never-connected = never connected
cli-remote-name-a-device = name a device: `pled remote devices` lists them
cli-remote-no-device-match = no paired device matches "{ $query }"; `pled remote devices` lists them
cli-remote-device-ambiguous = "{ $query }" matches { $count } devices ({ $ids }); use the id

## pled import
cli-import-none-found = No MCP servers or skills found to import.
cli-import-col-source = SOURCE
cli-import-col-type = TYPE
cli-import-col-name = NAME
cli-import-col-status = STATUS
cli-import-col-detail = DETAIL
cli-import-warnings = Warnings:
cli-import-rerun-hint = Re-run with --apply to import.
cli-import-item-imported = Imported { $kind } '{ $name }'
cli-import-item-conflict = Skipped { $kind } '{ $name }' (conflict, use --force to overwrite)
cli-import-item-same = Skipped { $kind } '{ $name }' (already imported)
cli-import-item-failed = Failed to import { $kind } '{ $name }': { $error }
cli-import-summary = Imported { $servers } server(s), { $skills } skill(s).
cli-import-unknown-source = unknown import source '{ $source }', valid sources: claude, codex, opencode, cursor, gemini, vscode, all
cli-import-no-sources = no valid import sources specified

## pled login
cli-login-connect-failed = failed to connect to daemon
cli-login-no-providers = No providers available
cli-login-select-prompt = Select a provider to sign in:
cli-login-enter-number = Enter number (1-{ $max }):
cli-login-invalid-selection = invalid selection: { $input }
cli-login-request-failed = failed to send login request
cli-login-daemon-error = daemon error: { $message }
cli-login-opened-browser = Opened browser to: { $url }
cli-login-open-url = Open this URL in your browser to sign in:
cli-login-waiting = Waiting for authorization...
cli-login-exchanging = Exchanging authorization code...
cli-login-done = Successfully signed in to { $provider } ({ $label })
cli-login-failed = Login to { $provider } failed: { $message }
cli-login-disconnected = Disconnected from daemon: { $reason }
cli-login-connection-closed = Daemon connection closed unexpectedly
cli-login-list-failed = failed to list auth providers
cli-login-col-name = name
cli-login-col-kind = kind
cli-login-col-status = status
cli-login-status-active = { $status } (active: { $active })
cli-login-status-configured = configured
cli-login-status-needs-attention = needs attention ({ $reason })
cli-login-status-not-configured = not configured

## pled plugins
cli-plugins-load-failed = one or more plugins failed to load
cli-plugins-col-name = NAME
cli-plugins-col-version = VERSION
cli-plugins-col-kind = KIND
cli-plugins-col-tools = TOOLS
cli-plugins-col-commands = COMMANDS
cli-plugins-col-error = ERROR

## pled mcp
cli-mcp-load-config-failed = failed to load configuration
cli-mcp-session-missing = PLED_SESSION is not set. Run this command in the bash tool of a Pled session.
cli-mcp-socket-missing = PLED_SOCKET is not set. Run this command in the bash tool of a Pled session.
cli-mcp-json-invalid = the arguments are not valid JSON
cli-mcp-json-object = the arguments must be a JSON object
cli-mcp-args-too-large = the arguments exceed { $limit } bytes
cli-mcp-stdin-failed = cannot read the arguments from stdin
cli-mcp-connect-failed = cannot reach the Pled daemon of this session
cli-mcp-col-name = NAME
cli-mcp-col-transport = TRANSPORT
cli-mcp-col-command = COMMAND/URL
cli-mcp-col-enabled = ENABLED
cli-mcp-col-lazy = LAZY
cli-mcp-need-cmd-or-url = either --cmd or --url must be specified
cli-mcp-cmd-url-exclusive = --cmd and --url are mutually exclusive
cli-mcp-invalid-header = invalid --header
cli-mcp-invalid-env = invalid --env
cli-mcp-read-failed = failed to read { $path }
cli-mcp-parse-failed = failed to parse { $path }
cli-mcp-mkdir-failed = failed to create directory { $path }
cli-mcp-write-failed = failed to write { $path }
cli-mcp-not-table = [mcp] in config is not a table
cli-mcp-servers-not-table = [mcp.servers] in config is not a table
cli-mcp-server-not-table = [mcp.servers.{ $name }] is not a table
cli-mcp-parse-cmd-failed = failed to parse --cmd
cli-mcp-empty-cmd = --cmd cannot be empty
cli-mcp-updated = Updated MCP server '{ $name }'
cli-mcp-added = Added MCP server '{ $name }'
cli-mcp-not-found = MCP server '{ $name }' not found
cli-mcp-removed = Removed MCP server '{ $name }'
cli-mcp-invalid-kv = invalid key-value pair '{ $pair }', expected K=V
cli-mcp-empty-kv-key = empty key in key-value pair '{ $pair }'

## pled setup
cli-setup-missing-arg = pass a setup file or URL, or `pled setup create`
cli-setup-custom-renamed = note: { $custom } goes into the file as { $builtin }, the built-in provider for the same endpoint
cli-setup-output-exists = { $file } already exists; remove it or pass -o <file>
cli-setup-read-creds-failed = cannot read credentials
cli-setup-wrote = Wrote { $file } (readable by you only).
cli-setup-devin-warning = warning: { $file } exports your own Devin account/session. Anyone with this file can use your Devin account until you sign out or revoke the session.
cli-setup-encrypted-note = It is encrypted: send the passphrase separately (not next to the file).
cli-setup-plaintext-warning = warning: { $file } holds live credentials in plain text. Send it privately (a secret gist, a direct message), delete it afterwards, or recreate it with --password.
cli-setup-next-machine-hint = On the other machine:  pled setup { $file }   (or an https:// link to it)
cli-setup-file-will = The file will:
cli-setup-summary-heading = This setup will:
cli-setup-summary-add-key = add API key
cli-setup-summary-add-account = add account
cli-setup-summary-provider = { $action }  { $name } ({ $id })  { $masked }  (added as a new account, becomes active)
cli-setup-summary-default-model = default model   { $model }
cli-setup-summary-default-model-replaces = default model   { $model }  (replaces { $current })
cli-setup-summary-default-effort = default effort  { $effort }
cli-setup-summary-allowed-models = allowed models  { $models }
cli-setup-summary-allowed-models-replaces = allowed models  { $models }  (replaces { $current })
cli-setup-summary-theme = theme           { $theme }
cli-setup-summary-show-thinking = show thinking   { $value }
cli-setup-summary-vim = vim keys        { $value }
cli-setup-outcome-applied = applied
cli-setup-outcome-skipped = skipped
cli-setup-outcome-failed = failed
cli-setup-item-devin-account = Devin account
cli-setup-item-api-key = API key { $name }
cli-setup-item-allowed-models = allowed models
cli-setup-item-default-model = default model
cli-setup-item-default-effort = default effort
cli-setup-item-theme = theme
cli-setup-item-show-thinking = show thinking
cli-setup-item-vim-keys = vim keys
cli-setup-detail-active-account = active account { $label }
cli-setup-detail-active-account-reason = active account { $label } ({ $reason })
cli-setup-detail-stored = stored
cli-setup-detail-kept-allowlist = kept your current allowlist
cli-setup-detail-key-not-stored = { $route }: its API key was not stored
cli-setup-detail-kept-default = kept your current default
cli-setup-detail-kept-effort = kept with your current default model
cli-setup-detail-save-prefs-failed = cannot save prefs: { $error }
cli-setup-detail-unexpected-reply = unexpected reply from the daemon
cli-setup-downloading = Downloading { $url }
cli-setup-passphrase-prompt = Passphrase:
cli-setup-confirm-apply = Apply? [y/N]
cli-setup-nothing-changed = Nothing changed.
cli-setup-confirm-replace-model = Replace your default model { $model }? [y/N]
cli-setup-confirm-replace-allowlist = Replace your allowed models ({ $models })? [y/N]
cli-setup-daemon-unreachable = cannot reach the Pled Harness daemon: { $error }
cli-setup-items-failed = { $count } item(s) failed; the rest was applied
cli-setup-done = Done. Start pled to use it.
cli-setup-new-passphrase-prompt = Passphrase for the file:
cli-setup-passphrase-too-short = the passphrase must be at least { $min } characters
cli-setup-repeat-passphrase-prompt = Repeat the passphrase:
cli-setup-passphrase-mismatch = the passphrases do not match
cli-setup-cancelled = cancelled
cli-io-flush-stdout = failed to flush stdout
cli-io-flush-stderr = failed to flush stderr
cli-io-read-stdin = failed to read stdin

## pled service
cli-service-no-home = cannot find the home directory (HOME is unset)
cli-service-systemctl-run-failed = failed to run systemctl { $args }
cli-service-systemctl-failed = `systemctl --user { $args }` failed
cli-service-cannot-install = cannot install the service on this machine
cli-service-mkdir-failed = failed to create { $path }
cli-service-write-failed = failed to write { $path }
cli-service-wrote-unit = Wrote { $file }
cli-service-unchanged-unit = Unchanged: { $file }
cli-service-foreign-daemon = A daemon is already running outside the service (pid { $pid }); the service is enabled and will start at the next login or boot.
cli-service-foreign-daemon-switch = To switch now: pled daemon stop && systemctl --user start { $unit }
cli-service-enabled-started = Enabled and started { $unit }.
cli-service-daemon-log = Daemon log: { $path }
cli-service-check-hint = Check it with: pled service status
cli-service-idle-note = The daemon keeps running while remote control is on; with it off it exits when idle and is not restarted.
cli-service-linger-enabled = Enabled lingering: the service keeps running after you log out.
cli-service-linger-manual-intro = To keep it running after you log out and across reboots, run once:
cli-service-linger-manual-root = (as root: `sudo loginctl enable-linger { $user }`)
cli-service-remove-failed = failed to remove { $path }
cli-service-removed-unit = Removed { $file }
cli-service-not-installed-uninstall = No service installed.
cli-service-uninstalled-note = The service is gone; a daemon stopped with it comes back with the next `pled`.
cli-service-status-unavailable = service: systemd user manager not available here
cli-service-status-not-installed = service: not installed (`pled service install`)
cli-service-status-unit = service: { $unit } { $active }, { $enabled } ({ $file })
cli-service-status-daemon-managed = daemon:  running, pid { $pid }, v{ $version } (run by the service)
cli-service-status-daemon-foreign = daemon:  running, pid { $pid }, v{ $version } (started outside the service)
cli-service-status-daemon-stopped = daemon:  not running
cli-service-status-linger-on = linger:  on (the service outlives your logins)
cli-service-status-linger-off = linger:  off (the service stops when you log out; `loginctl enable-linger`)
cli-service-status-remote = remote:  { $detail }
cli-service-remote-unknown = unknown (the daemon is not running)
cli-service-remote-off = off (`pled remote pair` turns it on)
cli-service-remote-connected = connected
cli-service-remote-connecting = connecting
cli-service-remote-unreachable = relay unreachable ({ $detail })
cli-service-remote-on = on, { $link }; relay { $url }; { $count } device(s) paired
cli-service-task-no-user = cannot tell the current user account
cli-service-task-run-failed = failed to run schtasks { $args }
cli-service-task-failed = `schtasks { $args }` failed: { $detail }
cli-service-task-installed = Registered the logon task "{ $task }": Task Scheduler starts the daemon (`pled serve --detach`) when you log on, with your normal rights.
cli-service-task-start-hint = It starts at your next logon; until then any `pled` command starts the daemon when needed.
cli-service-task-removed = Removed the logon task "{ $task }".
cli-service-task-uninstalled-note = A daemon running now keeps running until it is idle or stopped with `pled daemon stop`.
cli-service-status-task = service: logon task "{ $task }" installed
cli-service-status-daemon-running = daemon:  running, pid { $pid }, v{ $version }

## pled stats
cli-stats-connect-failed = failed to connect to daemon
cli-stats-read-failed = failed to read runtime stats
cli-stats-daemon-error = daemon error: { $message }
cli-stats-resident-header = resident
cli-stats-resident-summary = sessions { $sessions }   agents { $agents } ({ $running } running)   transcript { $bytes } in { $items } items
cli-stats-store-header = store (single writer, group commit)
cli-stats-store-calls = calls { $completed } done, { $refused } refused, { $faults } faults   queue { $depth } now, peak { $peak }
cli-stats-store-commits = { $batches } commits for { $completed } calls — mean batch { $batch }
cli-stats-store-wait = wait (queued behind other calls)
cli-stats-store-exec = exec (the call's own statements)
cli-stats-store-commit = commit (one per batch, shared by all of it)
cli-stats-providers-header = providers ({ $count } governors)
cli-stats-providers-ceiling = ceiling reached: peak { $in_flight } in flight, peak { $queued_peak } queued   { $admitted } admitted, { $queued } queued, { $refused } refused
cli-stats-providers-wait-none = permit wait: none — the ceiling is not the constraint
cli-stats-providers-wait = permit wait: { $count } over { $queued } queued admissions, worst { $max }us, mean { $mean }us
cli-stats-providers-cooldowns = cooldowns: { $count }
cli-stats-opens-header = session opens
cli-stats-opens-none = none yet
cli-stats-opens-hist = open (resume included)
cli-stats-history-pages = history pages served: { $count }
cli-stats-render-no-client = { $surface } render (no sample)
cli-stats-render-no-client-hint = run the { $surface } with PLED_FRAME_METRICS=1, then quit to save a sample
cli-stats-render-no-frames = { $surface } render (no frames recorded)
cli-stats-render-header = { $surface } render (sampled { $age })
cli-stats-gui-frame = GPUI panel (CPU, excluding GPU presentation)
cli-stats-gui-layout = render, layout and prepaint
cli-stats-gui-paint = scene painting
cli-stats-render-draws = { $draws } draws — { $content } content, { $anim } animation, { $dropped } refused by their gate
cli-stats-render-frame = frame  (whole frame, sync markers included)
cli-stats-render-layout = layout (prepare_frame + widgets + font)
cli-stats-render-backend = backend(ratatui diff + write + flush)
cli-stats-render-resize = { $count } of those frames also reallocated the buffers (resize);
cli-stats-render-resize-note = their cost is inside frame/layout and cannot be separated out.
cli-stats-render-backlog-none = none
cli-stats-render-cadence = cadence x{ $cadence }   stream backlog peak { $peak } chars, { $last } at the last frame
cli-stats-explain-render-no-frames = render: no frames
cli-stats-explain-render-stretched = cadence stretched to x{ $cadence } — the clock is being held back because frames are expensive
cli-stats-explain-render-nominal = cadence at nominal
cli-stats-explain-render-resize = { $cadence }; most frames are resizes, so the frame cost is reflow, not steady-state painting
cli-stats-explain-render-backend = { $cadence }; the backend half dominates (p50 { $backend }us vs layout { $layout }us) —              the terminal is not draining, not this crate's widgets
cli-stats-explain-render-layout = { $cadence }; layout dominates (p50 { $layout }us, backend { $backend }us) —              transcript/widget work is where to look
cli-stats-explain-render-dropped = { $cadence }; more frames were refused than painted, so the gate is the constraint              (p50 { $p50 }us, p99 { $p99 }us)
cli-stats-explain-render-healthy = { $cadence }; healthy (p50 { $p50 }us, p99 { $p99 }us)
cli-stats-age-secs = { $count }s ago
cli-stats-age-mins = { $count }m ago
cli-stats-age-hours = { $count }h ago
cli-stats-age-days = { $count }d ago
cli-stats-age-future = with a clock in the future
cli-stats-launch-header = subagent launch (4 stages, same spawn measured twice)
cli-stats-launch-none = no subagents spawned yet
cli-stats-launch-counts = { $spawned } spawned, { $refused } refused
cli-stats-launch-resolve = 1 resolve     (kind lookup, tool selection)
cli-stats-launch-open = 2 session open(store write, registration)
cli-stats-launch-ready = 3 ready       (whole agent call)
cli-stats-launch-first = 4 first event (spawn -> provider)
cli-stats-launch-idle = launch: idle
cli-stats-launch-provider-bound = launch: provider-bound — { $first }us to first token against { $ready }us to hand off. The model round-trip and the queue ahead of it dominate; trim tool schemas or spread over more provider keys rather than tuning the store
cli-stats-launch-local = launch: local — { $local }us of the { $ready }us call is ours, and the call itself is slow. Kind lookup, tool selection and the store write are where to look
cli-stats-launch-healthy = launch: healthy — { $ready }us to hand off, { $first }us to first token
cli-stats-hist-no-samples = { $label }: no samples
cli-stats-hist-row = { $label }: n={ $count } mean={ $mean }us p50={ $p50 }us p99={ $p99 }us max={ $max }us
cli-stats-bytes-mib = { $value } MiB
cli-stats-bytes-kib = { $value } KiB
cli-stats-bytes-b = { $value } B
cli-stats-na = n/a
cli-stats-store-idle = store: idle
cli-stats-store-writer-bound = store: writer-bound — callers wait { $wait }us for { $exec }us of work; batch commits or widen the writer rather than touching durability
cli-stats-store-commit-bound = store: commit-bound — { $per_call }us of commit per call, over batches of { $batch }; synchronous=NORMAL is already in force, so the lever is batch depth or the WAL checkpoint
cli-stats-store-healthy = store: healthy — { $exec }us of work per call, { $wait }us queued, { $per_call }us of commit in batches of { $batch }

## CLI argument and prompt errors
cli-run-no-prompt = no prompt: pass it as an argument or pipe it on stdin
cli-run-stdin-read-failed = failed to read the prompt from stdin
cli-run-stdin-too-large = prompt on stdin exceeds { $max } bytes
cli-run-stdin-invalid-utf8 = prompt on stdin is not valid UTF-8
cli-run-stdin-empty = prompt on stdin is empty
cli-invalid-model = invalid model: { $value }
cli-invalid-effort = invalid effort level: { $value } (expected low, medium, high, max)
cli-invalid-mode = invalid mode: { $value } (expected build, auto, plan, bypass)
cli-remote-no-subcommand = --remote takes no subcommand; use `pled tui --remote` for the terminal UI
cli-runtime-create-failed = failed to create the async runtime
cli-client-logger-failed = failed to initialize the client log
cli-daemon-logger-failed = failed to initialize the daemon log
cli-config-load-failed = failed to load the config
cli-dirs-create-failed = failed to create the Pled Harness directories
cli-cwd-failed = failed to get the current working directory
cli-tui-failed = the terminal UI failed
cli-unexpected-reply = unexpected reply from the daemon: { $reply }

## pled run
cli-run-main-agent-failed = main agent failed
cli-run-send-error = message send error: { $error }
cli-run-auto-deny-permission = auto-denying permission request: { $title } ({ $tool })
cli-run-permission-reply-failed = permission reply failed: { $error }
cli-run-question-cancel-failed = question cancellation failed: { $error }
cli-run-turn-interrupted = turn interrupted
cli-run-turn-failed = turn failed: { $message }
cli-run-stream-closed-attach = event stream closed before session attach
cli-run-attach-failed = session attach failed for { $attach }: { $reason }
cli-run-tool-running = running
cli-run-tool-ok = ok
cli-run-tool-error = error
cli-run-tool-backgrounded = backgrounded
cli-run-tool-denied = denied
cli-run-tool-line = [tool] { $title } … { $status }
cli-run-wait-queued = [wait] queued for a provider slot
cli-run-wait-retrying = [wait] retrying in { $seconds }s · attempt { $attempt }/{ $max } ({ $reason })
cli-run-timeout = timed out waiting for turn completion ({ $seconds }s limit)
cli-run-connection-error = connection error: { $error }
cli-run-attach-error = attach error: { $error }
cli-run-override-failed = { $name } failed: { $error }
cli-run-stream-closed = event stream closed before turn completion
cli-run-stream-closed-after-disconnect = event stream closed before turn completion after disconnect
cli-run-snapshot-recovery-error = snapshot recovery error: { $error }

cli-sandbox-bridge-error = pled sandbox: cannot start the network relay on 127.0.0.1:{ $port }: { $error }
## pled memory
cli-memory-help-status = Show the embedder setting, local models and this directory's memory index (the default).
cli-memory-help-download = Download the local embedding model explicitly. Print its size and license first; verify checksums before installing. Unavailable when memory.embedder is off.
cli-memory-help-model = Model id; defaults to [memory] local_model, then potion-base-8M.
cli-memory-help-reindex = Rebuild the global and this directory's memory index: drop all vectors, including current ones, and embed every entry again.
cli-memory-runtime-failed = failed to create the memory command runtime
cli-memory-cwd-failed = failed to get the current directory
cli-memory-status-failed = memory status task failed
cli-memory-reindex-failed = memory rebuild task failed
cli-memory-embedder-off = off
cli-memory-embedder-local = local
cli-memory-embedder-provider = provider
cli-memory-status-embedder = embedder      { $setting }
cli-memory-status-model = model         { $model }
cli-memory-status-local = local model   { $model } ({ $size }, { $license }, { $state })
cli-memory-installed = installed
cli-memory-not-downloaded = not downloaded
cli-memory-unavailable = unavailable   { $error }
cli-memory-scope-global = global
cli-memory-scope-project = project
cli-memory-status-scope = { $scope }: { $entries } entries, { $vectors } vectors{ $stale }
cli-memory-status-stale = , { $count } stale (run `pled memory reindex`)
cli-memory-unknown-model = unknown local model '{ $model }' (known: { $known })
cli-memory-download-off = memory.embedder is off: downloads are disabled (set it to local or provider first)
cli-memory-already-installed = { $model } is already installed
cli-memory-downloading = Downloading { $model } ({ $size }, license { $license }) from { $url }
cli-memory-progress = { $percent }%  { $file }
cli-memory-install-done = Installed { $model } in { $dir }
cli-memory-enable-hint = Enable it with: memory.embedder = "local" (Settings, or config.toml [memory])
cli-memory-reindex-off = memory.embedder is off: nothing to index (set it to provider or local)
cli-memory-reindex-scope = { $scope }: embedded { $embedded }, vectors dropped: { $purged }, { $unindexed } without a vector
cli-memory-reindex-done = index built for { $model }
cli-memory-size-mb = { $size } MB
cli-memory-size-kb = { $size } KB
cli-memory-no-model = memory.embedding_model is empty: set it to a provider/model embedding route
cli-memory-unknown-route = unknown embedding model route '{ $route }'
cli-memory-not-embedding = '{ $route }' is not an embedding model
cli-memory-io-error = memory file operation failed: { $error }
cli-memory-http-error = model download failed: { $error }
cli-memory-size-mismatch = { $file }: expected { $expected } bytes, got { $got }; nothing was installed
cli-memory-checksum-mismatch = { $file }: checksum mismatch (expected { $expected }, got { $got }); nothing was installed
cli-memory-model-error = cannot load the local model: { $error }
cli-memory-unknown-local = unknown local model '{ $model }'
cli-memory-model-not-downloaded = local model '{ $model }' is not downloaded; run `pled memory download`
cli-memory-provider-config = embedding provider configuration error: { $error }
cli-memory-provider-auth = embedding provider authentication failed: { $error }
cli-memory-provider-rate-limit = embedding provider rate limited: { $error }
cli-memory-provider-usage-limit = embedding provider usage limit reached: { $error }
cli-memory-provider-http = embedding request failed ({ $status }): { $error }
cli-memory-provider-transport = embedding connection failed: { $error }
cli-memory-provider-idle = embedding response idle for { $seconds }s
cli-memory-provider-content-policy = embedding request blocked by content policy: { $error }
cli-memory-provider-context-length = embedding context length exceeded: { $error }
cli-memory-provider-rejected = embedding request rejected: { $error }
cli-memory-provider-malformed = malformed embedding response: { $error }
cli-memory-cancelled = cancelled
cli-memory-provider-region = embedding provider { $provider } is unavailable in your network region; configure its proxy in Settings → Providers
cli-memory-response-headers = response headers
cli-memory-response-first-byte = first byte
cli-memory-provider-no-response = no response from embedding provider { $provider }: no { $stage } within { $seconds }s
cli-memory-db-error = memory database error: { $error }
cli-memory-invalid = invalid memory input: { $error }
cli-memory-not-found = no memory with id '{ $id }'
cli-memory-embedding-error = embedding failed: { $error }
