## GUI Settings view (crates/pled-harness-gui/src/views/settings*). Keys start with `settings-`.
## The names of registry entries, tabs and groups are in registry.ftl.

settings-title = Settings
settings-unset = unset
settings-search-placeholder = Search settings
settings-search-clear = Clear
settings-search-results = Results for “{ $query }”
settings-search-none = No matches. Try a config key like `context.`, a provider name, or `mouse`.
settings-search-clear-all = Clear search
settings-remote-note = This window drives { $host }. These settings are this computer's; models, tools, providers, updates and the rest of { $host }'s settings live in the config.toml on { $host }.

settings-row-default = default { $value }

## Appearance
settings-appearance-theme-heading = Theme
settings-appearance-theme-title = Theme
settings-appearance-theme-desc = Quick switch between the builtin dark and light themes
settings-appearance-theme-dark = Dark
settings-appearance-theme-light = Light
settings-appearance-themes-heading = Themes
settings-appearance-themes-open-folder = Open themes folder
settings-appearance-themes-export = Export current theme
settings-appearance-themes-import-zed = Import Zed theme…
settings-appearance-themes-note = Theme files are TOML in { $folder } and reload as you save them. Export writes every token with a description; start from it.
settings-appearance-themes-kind-builtin = builtin
settings-appearance-themes-kind-file = file
settings-appearance-themes-mode-dark = dark
settings-appearance-themes-mode-light = light
settings-appearance-picker-heading = Model picker
settings-appearance-picker-title = Model picker
settings-appearance-picker-desc = Simple: a short list grouped by provider. Advanced: filters, sorting, benchmarks and details
settings-appearance-picker-simple = Simple
settings-appearance-picker-advanced = Advanced
settings-language-auto = Automatic (system language)
settings-voice-model-auto = Automatic
settings-voice-device-default = System default microphone

## Dynamic rows (search index and Rules section) and settings_logic.rs
settings-dynamic-theme-desc = Neutral gray, dark or light
settings-dynamic-picker-desc = Simple: a short grouped list. Advanced: filters, sorting and details
settings-dynamic-provider-local = local endpoint
settings-dynamic-provider-signed-in = signed in
settings-dynamic-provider-needs-attention = needs attention
settings-dynamic-provider-signed-out = signed out
settings-dynamic-group-providers = Providers
settings-dynamic-group-profiles = Profiles
settings-dynamic-group-rules = Rules
# { $section } is the name of a shortcut section
settings-dynamic-group-keybindings = Keybindings · { $section }
settings-dynamic-group-daemon = Daemon
settings-dynamic-daemon-status = Daemon status
settings-dynamic-mcp-server = MCP server
settings-dynamic-mcp-configured = configured
settings-dynamic-rules-heading = Remembered decisions
settings-dynamic-rules-empty = No allow/deny permission rules configured.
settings-dynamic-rule-remove = Remove

## Permission rule badges and scopes
settings-rule-kind-allow = allow
settings-rule-kind-ask = ask
settings-rule-kind-deny = deny
settings-rule-scope-everywhere = everywhere
settings-rule-scope-project = this project
settings-rule-scope-session = this session

## Why a setting is locked
settings-lock-env-model = Overridden by PLED_MODEL
settings-lock-env-effort = Overridden by PLED_EFFORT
settings-lock-env-mode = Overridden by PLED_MODE
settings-lock-env-generic = Overridden by environment variable

## Disk
settings-disk-heading = What Pled Harness takes on disk
settings-disk-scanning = Scanning…
settings-disk-label-total = Total
settings-disk-label-free = Free
settings-disk-empty = Nothing on disk yet.
settings-disk-parts-heading = Parts ({ $count })
settings-disk-sort-size = Size
settings-disk-sort-files = Files
settings-disk-sort-name = Name
settings-disk-button-refresh = Refresh
settings-disk-button-cancel = Cancel
settings-disk-button-clear-cache = Clear cache
settings-disk-button-clear-cache-size = Clear cache ({ $size })
settings-disk-button-delete-logs = Delete old logs
settings-disk-button-delete-logs-size = Delete old logs ({ $size })
settings-disk-confirm-clear-cache = Click again to clear the cache
settings-disk-confirm-delete-logs = Click again to delete old logs
settings-disk-warning-clear-cache = Empties the cache folder: model lists, marketplace and MCP caches. Pled Harness fetches them again when needed. Refused while a turn or task is running.
settings-disk-warning-delete-logs = Deletes the rotated logs (daemon.log.1, client.log.1, acp.log.1). The logs in use stay.
settings-disk-category-program = Program
settings-disk-category-sessions = Sessions and history
settings-disk-category-images = Images
settings-disk-category-memory = Memory
settings-disk-category-plugins = Plugins
settings-disk-category-skills = Skills
settings-disk-category-cache = Cache
settings-disk-category-logs = Logs
settings-disk-category-task-output = Task output
settings-disk-category-providers = Provider data
settings-disk-category-state = State
settings-disk-category-config = Config
settings-disk-category-other = Other
settings-disk-files-count = { $count ->
    [one] { $grouped } file
   *[other] { $grouped } files
}
settings-disk-total-line = { $size } in { $files }
settings-disk-free-of-total = { $free } free of { $total } ({ $percent }% used)
settings-disk-free-only = { $free } free
settings-disk-partial-hint = The scan hit its size or time limit, so the marked numbers are lower bounds.
settings-disk-scanned-line = Scanned { $when }

## Privacy
settings-privacy-about-heading = About the usage stats
settings-privacy-blurb = Send anonymous usage stats: which models and tools you use, how often they succeed, crashes and your system type. Never your code, prompts, paths or commands.
settings-privacy-button-hide-what = Hide what is sent
settings-privacy-button-show-what = What is sent
settings-privacy-field-models = Models and providers you used, with turn and failure counts (custom providers, custom models and custom endpoints are redacted as "custom")
settings-privacy-field-tools = Per tool: calls and failures (MCP and plugin tools only as "mcp" and "plugin"); never arguments
settings-privacy-field-bash = Bash: runs and failures; never the commands
settings-privacy-field-errors = Error kinds with counts; never error messages
settings-privacy-field-crashes = Crash locations in Pled Harness's own source (file and line); never the panic message
settings-privacy-field-system = System: OS, kernel release, distro, libc, display server, CPU level and features, cores, RAM
settings-privacy-field-version = Pled Harness version, commit and build variant
settings-privacy-field-frontends = Frontend types used (GUI, embedded panel, CLI or remote client); only with usage stats enabled
settings-privacy-id-heading = Your id
settings-privacy-label-id = Your id
settings-privacy-label-page = Your page
settings-privacy-id-making = Making one…
settings-privacy-id-none = None yet: made when you turn this on
settings-privacy-last-sent = Last report { $when }
settings-privacy-no-report-yet = No report sent yet; the first goes out after a day
settings-privacy-nothing-sent = Nothing is counted or sent
settings-privacy-button-copy-id = Copy ID
settings-privacy-button-copied-id = ID copied
settings-privacy-button-copy-page = Copy link
settings-privacy-button-copied-page = Link copied
settings-cli-err-bad-utf8 = the path of the app is not valid UTF-8
settings-cli-err-no-home = no home directory
settings-cli-err-links-unsupported = links are not supported here
settings-cli-err-macos-only = administrator rights are asked for on macOS only
settings-cli-err-admin-required = System install requires admin password; use user install below.
settings-privacy-button-open-page = Open page
settings-privacy-danger-hint = Delete my data removes every report stored under this id. A new id starts over; what the old one sent stays on the server until you delete it, so delete first.
settings-privacy-button-delete = Delete my data
settings-privacy-confirm-delete = Click again to delete
settings-privacy-button-new-id = New id
settings-privacy-confirm-new-id = Keep old data, new id

## Model profiles
settings-profiles-match-tier = models in the { $tier } tier
settings-profiles-label-edit-format = Edit format
settings-profiles-label-system-prompt = System prompt
settings-profiles-label-history-pruning = History pruning
settings-profiles-label-compact-at = Compact at
settings-profiles-label-default-effort = Default effort
settings-profiles-label-counter-line = Counter line
settings-profiles-compact-value = { $percent }% of window
settings-profiles-compact-global-note = context.compaction_threshold sets it for every tier
settings-profiles-prompt-full-note = Full tool guidance; rarely used tools on demand
settings-profiles-prompt-standard-note = Tool guidance without long examples; the code map on demand too
settings-profiles-prompt-compact-note = A short list of rules; only the core tools in full
settings-profiles-prompt-minimal-note = Core rules only; only read, search, write and shell in full
settings-profiles-prompt-freehand-note = For frontier models: only shell and context, the model manages the context, compaction only on overflow; shell edits skip conflict checks and the Changes panel
settings-profiles-edit-str-replace-note = Exact old/new blocks
settings-profiles-edit-str-replace-then-whole-note = Whole-file rewrite after a failed match
settings-profiles-edit-whole-file-under-value = whole file for < { $lines } lines
settings-profiles-edit-whole-file-under-note = Fewer malformed edits
settings-profiles-edit-whole-file-note = No partial edits
settings-profiles-pruning-model-marks-note = Applied at cold cache or next batch
settings-profiles-pruning-aggressive-rules-note = { $count ->
    [one] Keeps the last turn verbatim
   *[other] Keeps the last { $count } turns verbatim
}
settings-profiles-pruning-note-old-reads = Old search output and superseded reads
settings-profiles-customized = customized
settings-profiles-editor-title = { $tier } profile
settings-profiles-editor-reset = Reset to built-in
settings-profiles-editor-done = Done
settings-profiles-frontier-blurb = Large models that plan well. Full system prompt, the model marks stale history itself.
settings-profiles-standard-blurb = Capable all-rounders for everyday coding. Trimmed prompt, history pruned by rule with the model's hints.
settings-profiles-flash-blurb = Fast, cheap models. Shorter prompt, stricter output caps, harness prunes by rule.
settings-profiles-nano-blurb = Smallest and cheapest models, for titles and small calls. Minimal prompt, tight caps, aggressive pruning.

## Updates
settings-update-heading = Release
settings-update-label-running = Running
settings-update-label-latest = Latest
settings-update-running-dev = { $version } (development build)
settings-update-running-dev-nightly = { $version } (development build, nightly)
settings-update-latest-unchecked = Not checked yet
settings-update-latest-none = No release for this system yet
settings-update-latest-available = { $version } is available
settings-update-latest-switch-nightly = Nightly { $version } ready to install
settings-update-latest-rollback-stable = Stable { $version } ready for rollback
settings-update-latest-up-to-date = { $version } (up to date)
settings-update-checked-at = Checked { $when }
settings-update-checked-never = Never checked
settings-update-phase-checking = Checking for updates…
settings-update-phase-installing = Downloading and verifying the update…
settings-update-phase-installed = Updated to { $version }. Restart Pled Harness to use it.
settings-update-phase-failed = Failed: { $message }
settings-update-button-check = Check now
settings-update-button-install = Update now
settings-update-button-switch-nightly = Switch to nightly
settings-update-button-rollback-stable = Roll back to stable
settings-update-button-copied = Copied
settings-update-button-copy-command = Copy command
settings-update-manual-hint-dev = This is a development build; update it by building from source or with the installer:
settings-update-manual-hint-readonly = This Pled Harness cannot replace itself here. Update it with the installer:
settings-update-chip-restart = Restart · { $version }
settings-update-chip-available = Update { $version }
settings-update-chip-nightly = Nightly { $version }
settings-update-chip-rollback = Stable { $version }

## Provider privacy and model overrides
settings-provider-error-empty-key = API key cannot be empty
settings-provider-error-multiline-key = API key must be a single line
settings-provider-error-missing-id = Provider ID is required
settings-provider-error-long-id = Provider ID must be at most { $max } characters
settings-provider-error-invalid-id = Provider ID may only contain letters, digits, "-" and "_"
settings-provider-error-reserved-id = This ID is reserved for a built-in provider
settings-provider-error-changed-id = An existing provider's ID cannot be changed
settings-provider-error-existing-id = This provider already exists; edit its card instead
settings-provider-error-missing-url = Base URL is required
settings-provider-error-url-scheme = Base URL must start with http:// or https://
settings-provider-error-url-host = Base URL must include a valid host without spaces
settings-provider-auth-field-api-key-unchanged = API key (leave empty to keep the stored key)
settings-provider-overrides-open = Model & privacy…
settings-provider-overrides-model-placeholder = Type or select a model ID
settings-provider-overrides-auto = Auto
settings-provider-overrides-zdr-yes = Yes
settings-provider-overrides-zdr-no = No
settings-provider-overrides-provider-zdr = Manual provider ZDR (Auto = unknown)
settings-provider-overrides-model = Model ID (exact ID, not a display name)
settings-provider-overrides-tier = Model tier override
settings-provider-overrides-model-zdr = Model ZDR pin (Auto = provider/catalog policy)
settings-provider-overrides-policy-hint = ZDR follows the channel's policy: subscriptions and coding/token plans are not ZDR; local endpoints, OpenRouter and Go/Zen have fixed or catalog policies. Manual flags affect regular metered APIs only.
settings-provider-overrides-save-hint = Save applies the provider flag and selected model's pins. Reset clears only these overrides, not other models.
settings-provider-overrides-fixed-policy = This channel's ZDR policy cannot be overridden manually. Model tier remains editable.
settings-provider-overrides-reset = Reset these overrides

## Provider proxy
settings-proxy-mode-inherit = Inherit
settings-proxy-mode-direct = Direct
settings-proxy-mode-custom = Custom
settings-proxy-error-url-required = enter a proxy URL (http, https, socks5 or socks5h)
settings-proxy-summary-direct = Proxy: direct
settings-proxy-summary-custom = Proxy: { $proxy }
settings-proxy-summary-inherit-env = Proxy: inherit (env)
settings-proxy-summary-inherit-direct = Proxy: inherit (direct)
settings-proxy-summary-inherit-proxy = Proxy: inherit ({ $proxy })
settings-proxy-invalid = invalid
settings-proxy-button-edit = Proxy…
settings-proxy-button-save = Save
settings-proxy-button-cancel = Cancel

## Network
settings-network-field-name-placeholder = Name (e.g. Home)
settings-network-field-url-placeholder = e.g. https://dns.example/dns-query · tls://host · udp://ip
settings-network-field-ips-placeholder = Bootstrap IPs, comma-separated (optional)
settings-network-status-not-loaded = Status not loaded
settings-network-resolver-title = Resolver in use
settings-network-button-retest = Re-test
settings-network-measurement-title = Last measurement
settings-network-trusted-title = Trusted resolvers
settings-network-trusted-hint-auto = Raced against each other in auto mode.
settings-network-trusted-hint-other = Used only in auto mode.
settings-network-custom-title = Custom resolvers
settings-network-custom-empty = No custom resolvers.
settings-network-custom-skipped = skipped: encrypted only
settings-network-measuring = Measuring…
settings-network-measured = Measured { $ago }
settings-network-not-measured = Not measured yet
settings-network-detail-failed = failed · { $error }
settings-network-detail-intercepted = intercepted · { $reason }
settings-network-system-resolver = System resolver
settings-network-validate-max-resolvers = at most { $max } custom resolvers
settings-network-validate-name-required = name is required
settings-network-validate-name-exists = a resolver named '{ $name }' already exists
settings-network-validate-plain-refused = plain DNS is refused while "Encrypted only" is on
settings-network-validate-bad-ip = '{ $ip }' is not an IP address
settings-network-validate-max-ips = at most { $max } bootstrap addresses
settings-network-button-remove = Remove
settings-network-button-add-resolver = Add resolver
settings-network-button-add = Add
settings-network-button-cancel = Cancel
settings-network-http1-title = HTTP/1.1-only hosts
settings-network-http1-hint = HTTP/2 stalled on these hosts; requests use HTTP/1.1 for 24 h.

## Remote
settings-remote-device-name-placeholder = Device name
settings-remote-pair-title = Pair a device
settings-remote-button-pair = Pair a device
settings-remote-offer-hint = Scan this with the Pled Harness app, or paste the code into it. One device, one use.
settings-remote-button-copied = Copied
settings-remote-button-copy = Copy code
settings-remote-button-cancel = Cancel
settings-remote-button-save = Save
settings-remote-button-rename = Rename
settings-remote-button-revoke-confirm = Confirm revoke
settings-remote-button-revoke = Revoke
settings-remote-devices-title = Paired devices
settings-remote-devices-empty = No devices are paired.
settings-remote-revoke-hint = Revoking ends that device's session at once; it must pair again.
settings-remote-link-starting = Starting…
settings-remote-link-off = Off
settings-remote-connecting = Connecting to the relay…
settings-remote-link-connected = Connected to the relay
settings-remote-link-retrying-detail = Relay unreachable ({ $detail }); retrying
settings-remote-link-retrying = Relay unreachable; retrying
settings-remote-not-loaded = Waiting for the daemon…
settings-remote-expires-minutes = Expires in { $count } min
settings-remote-expires-seconds = Expires in { $count } s
settings-remote-device-connected = paired { $paired } · connected now
settings-remote-device-seen = paired { $paired } · last seen { $seen }
settings-remote-device-never = paired { $paired } · never connected
settings-remote-pair-unreachable-detail = Could not reach the relay ({ $detail }). Check the connection and try again.
settings-remote-pair-unreachable = Could not reach the relay. Check the connection and try again.
settings-remote-pair-hint-enabled = Pair the Pled Harness app on your phone.
settings-remote-pair-hint-disabled = Pairing turns Remote control on and connects to the relay, then shows a code for the Pled Harness app on your phone.

## Provider auth forms (Settings & First-run)
settings-provider-auth-api-key-placeholder = Paste API key…
settings-provider-auth-custom-id-placeholder = e.g. my-gateway
settings-provider-auth-custom-url-placeholder = e.g. https://api.example.com/v1
settings-provider-auth-custom-model-placeholder = Optional default model (e.g. gpt-4o)
settings-provider-auth-button-save = Save
settings-provider-auth-button-validating = Validating…
settings-provider-auth-button-cancel = Cancel
settings-provider-auth-custom-edit-title = Edit custom provider · { $id }
settings-provider-auth-custom-add-title = Add OpenAI-compatible provider
settings-provider-auth-field-provider-id = Provider ID
settings-provider-auth-field-base-url = Base URL
settings-provider-auth-field-api-key = API Key
settings-provider-auth-field-default-model = Default model (optional)
settings-provider-auth-local-no-sign-in = Local · no sign-in
settings-provider-auth-button-edit = Edit
settings-provider-auth-button-sign-out = Sign out
settings-provider-auth-button-add-api-key = Add API key
settings-provider-auth-button-sign-in = Sign in

## External CLI provider cards
settings-external-cli-via-claude-code = via Claude Code CLI
settings-external-cli-via-agy = via agy CLI
settings-external-cli-via-generic = via external CLI
settings-external-cli-login-hint-generic = sign in using the external CLI
settings-external-cli-install-hint-claude = Install the Claude Code CLI (`claude`) and run `claude auth login`
settings-external-cli-install-hint-agy = Install the Antigravity CLI (`agy`) and run `agy acp --login`
settings-external-cli-install-hint-generic = Install the external CLI and sign in
settings-external-cli-status-signed-in = signed in
settings-external-cli-status-not-signed-in = not signed in
settings-external-cli-status-not-installed = CLI not installed
settings-external-cli-button-check-again = Check again
settings-external-cli-button-copied = Copied
settings-external-cli-button-copy = Copy

## First-run inline provider auth
settings-first-run-auth-api-key-heading = API key for { $provider }

## First-run Step 1: Connect a model provider
settings-first-run-provider-fewer-button = Fewer providers
settings-first-run-provider-more-button = More providers ({ $count })…
settings-first-run-provider-title = Connect a model provider (optional)
settings-first-run-provider-models-available = { $count ->
    [one] { $count } model available.
   *[other] { $count } models available.
}
settings-first-run-provider-status-using = Using { $provider }.
settings-first-run-provider-status-external-cli = Using { $provider } ({ $via }) · { $status }.
settings-first-run-provider-status-signed-in = Signed in to { $provider }.
settings-first-run-provider-add-button = Add provider
settings-first-run-provider-hide-button = Hide providers
settings-first-run-provider-change-button = Change
settings-first-run-provider-privacy-note = Pled Harness talks to providers directly; keys are stored in Pled Harness's auth file (mode 0600).

## First-run onboarding: welcome screen (crates/pled-harness-gui/src/views/first_run.rs)
settings-first-run-welcome-tagline = A coding agent that keeps working in the background. Sessions live in a local daemon, so closing this window does not stop them.
settings-first-run-welcome-status-skipped = Without a provider you can look around, but not run the agent.
settings-first-run-welcome-status-ready = You can change all of this later in settings.
settings-first-run-welcome-status-incomplete = Choose a folder to start in. A provider is optional: connect one now or later in Settings → Providers.
settings-first-run-welcome-start-without-provider-button = Continue without a provider
settings-first-run-welcome-start-button = Start a session
settings-first-run-welcome-commands-label = commands
settings-first-run-welcome-shortcuts-label = shortcuts
settings-first-run-welcome-palette-hint = Shift Shift also opens the command palette

## First-run onboarding: provider options (crates/pled-harness-gui/src/views/first_run_input.rs)
settings-first-run-input-provider-free-button = Use free models
# { $provider } is the provider's display name (e.g. OpenRouter).
settings-first-run-input-provider-api-key-button = Add API key · { $provider }
# { $provider } is the provider's display name (e.g. OpenAI).
settings-first-run-input-provider-sign-in-button = Sign in with { $provider }
settings-first-run-input-provider-custom-endpoint-button = OpenAI-compatible endpoint…

## First-run onboarding: folder and import steps (crates/pled-harness-gui/src/views/first_run_steps.rs)
settings-first-run-steps-folder-title = Open a project folder
settings-first-run-steps-folder-change-button = Change
settings-first-run-steps-folder-browse-row = Choose another folder…
settings-first-run-steps-folder-hint = The agent works inside it. Git repositories get checkpoints per turn.
settings-first-run-steps-import-title = Bring settings from another agent
settings-first-run-steps-optional-hint = (optional)
settings-first-run-steps-import-button = Import…
settings-first-run-steps-import-none-hint = No other agent configs detected. You can import MCP servers and skills anytime with /import.
settings-first-run-steps-import-done-label = Imported
settings-first-run-steps-import-review-button = Review import
# { $name } is the detected agent name, { $summary } describes what was found.
settings-first-run-steps-import-found-hint = Found { $name }: { $summary }. They are copied, never linked.

## First-run onboarding: telemetry step (crates/pled-harness-gui/src/views/first_run_telemetry.rs)
settings-first-run-telemetry-title = Help improve Pled Harness
settings-first-run-telemetry-optional-hint = (optional)
settings-first-run-telemetry-blurb = Send anonymous usage stats: which models and tools you use, how often they succeed, crashes and your system type. Never your code, prompts, paths or commands.
settings-first-run-telemetry-switch-label = Send anonymous usage stats
settings-first-run-telemetry-details-show-button = What is sent
settings-first-run-telemetry-details-hide-button = Hide what is sent
settings-first-run-telemetry-field-models = Models and providers you used, with turn and failure counts (custom providers, custom models and custom endpoints are redacted as "custom")
settings-first-run-telemetry-field-tools = Per tool: calls and failures (MCP and plugin tools only as "mcp" and "plugin"); never arguments
settings-first-run-telemetry-field-bash = Bash: runs and failures; never the commands
settings-first-run-telemetry-field-errors = Error kinds with counts; never error messages
settings-first-run-telemetry-field-crashes = Crash locations in Pled Harness's own source (file and line); never the panic message
settings-first-run-telemetry-field-system = System: OS, kernel release, distro, libc, display server, CPU level and features, cores, RAM
settings-first-run-telemetry-field-version = Pled Harness version, commit and build variant
settings-first-run-telemetry-field-frontends = Frontend types used (GUI, embedded panel, CLI or remote client); only with usage stats enabled
settings-first-run-telemetry-open-page = Open your personal report page
settings-first-run-heartbeat-switch-label = Count this install as active
settings-first-run-heartbeat-blurb = At most once an hour while you use Pled Harness it tells pled.sh "an install is active": one random token that changes every UTC day. No OS, app version or frontend type is sent. It feeds the "active today" count on pled.sh. Separate from the stats above; Settings › Privacy turns it off.
settings-first-run-telemetry-details-hint = Sent once a day under a random id. Enable usage stats to open your personal report page below, where you can see and delete it all; it is also in Settings › Privacy.

## Empty session view (crates/pled-harness-gui/src/views/empty_session*.rs)
# { $project } is the project directory name.
settings-empty-session-title = New session in { $project }
settings-empty-session-project-default = project
settings-empty-session-model-none = No model selected
settings-empty-session-git-dirty = dirty
settings-empty-session-git-clean = clean
# { $model } is the model name, { $effort } is the reasoning effort level.
settings-empty-session-subtitle-model-effort = { $model }, effort { $effort }
settings-empty-session-age-now = now
# Short relative timestamp in minutes (e.g. "5m").
settings-empty-session-age-minutes = { $count }m
# Short relative timestamp in hours (e.g. "3h").
settings-empty-session-age-hours = { $count }h
settings-empty-session-age-yesterday = yesterday
# Short relative timestamp in days (e.g. "4d").
settings-empty-session-age-days = { $count }d
# Short relative timestamp in months (e.g. "2mo").
settings-empty-session-age-months = { $count }mo
settings-empty-session-shortcut-commands = commands
settings-empty-session-shortcut-files = files
settings-empty-session-shortcut-model = model
settings-empty-session-shortcut-effort = effort
settings-empty-session-shortcut-mode = mode
settings-empty-session-shortcut-palette = palette
settings-empty-session-shortcut-shortcuts = shortcuts
settings-empty-session-context-heading = The agent starts with
settings-empty-session-context-none-hint = No AGENTS.md, PLED.md, or memory files detected yet.
settings-empty-session-recent-heading = Recent in this project
settings-empty-session-recent-all-button = All sessions
settings-empty-session-shortcuts-heading = Shortcuts

## Settings sections: Providers, MCP, Profiles, Keybindings, Daemon
settings-sections-button-edit = Edit

settings-sections-providers-heading = Providers
settings-sections-providers-empty = No providers configured yet.
settings-sections-providers-button-add-endpoint = Add OpenAI-compatible endpoint
settings-sections-providers-button-share = Share setup…
settings-providers-group-connected = { $connected } of { $total } connected
settings-sections-provider-local-endpoint = local endpoint
settings-sections-provider-signed-in-active = signed in · { $kind } · { $active }
settings-sections-provider-signed-in = signed in · { $kind }
settings-sections-provider-signed-out = signed out
settings-sections-provider-configured = configured
settings-sections-provider-needs-attention = needs attention

settings-sections-mcp-heading = Configured MCP servers
settings-sections-mcp-hint = For MCP servers in CLI mode, the agent uses `pled mcp call <server> <tool>` in bash, keeping tool schemas out of the prompt until needed. Other servers expose tools directly.
settings-sections-mcp-configured-server = configured server
settings-sections-mcp-tools = { $count ->
    [one] { $count } tool
   *[other] { $count } tools
}
settings-sections-mcp-state-lazy = lazy, { $status }
settings-sections-mcp-state-disabled = disabled
settings-sections-mcp-state-lazy-not-started = lazy, not started
settings-sections-mcp-state-stopped = stopped
settings-sections-mcp-button-add = Add server
settings-sections-mcp-button-import = Import from Claude Code

settings-sections-profiles-hint = A profile tunes the harness for a tier of models: prompt size, edit format, and how history is pruned. The daemon rates every model into a tier; pin one model with `tier = "…"` in its `[[providers.<id>.models]]` entry.
settings-sections-profiles-applies-to = applies to { $pattern }

settings-sections-keys-heading = Keybindings reference
settings-sections-keys-empty = Use /keys or keybindings.toml to customize shortcuts.
settings-sections-keys-or = or

settings-sections-daemon-heading = Daemon status
settings-sections-daemon-idle-disabled = disabled
settings-sections-daemon-idle-after = after { $secs }s with no clients and nothing running
settings-sections-daemon-version-protocol = { $version } · protocol { $protocol }
settings-sections-daemon-not-connected = not connected
settings-sections-daemon-label-version = Version
settings-sections-daemon-label-socket = Socket
settings-sections-daemon-label-memory = Memory
settings-sections-daemon-label-idle = Idle shutdown
settings-sections-daemon-label-log = Log
settings-sections-daemon-button-restart = Restart when idle
settings-sections-daemon-button-log = Open log

## Settings: Share setup dialog
settings-share-title = Share setup
settings-share-intro = A pled-setup.toml with these API keys gets someone started right away: they run `pled setup <file or https link>`. Sign-ins (OAuth, CLI) stay personal.
settings-share-no-providers = No API-key provider is signed in yet; add an API key above first.
settings-share-include-defaults = Include default model · { $model }
settings-share-include-defaults-effort = Include default model · { $model } · { $effort }
settings-share-passphrase-label = Passphrase (optional)
settings-share-passphrase-placeholder = Optional passphrase (8+ characters)
settings-share-hint-encrypted = Encrypted with the passphrase (age). Send the passphrase separately.
settings-share-hint-plain = Without a passphrase the file holds live API keys in plain text.
settings-share-err-no-provider = Choose at least one provider.
settings-share-err-passphrase-short = { $min ->
    [one] The passphrase needs at least { $min } character.
   *[other] The passphrase needs at least { $min } characters.
}
settings-share-err-save-dialog = Save dialog: { $err }
settings-share-status-saved-encrypted = Saved to { $path }. Encrypted: send the passphrase separately.
settings-share-status-saved-plain = Saved to { $path }. It holds live API keys in plain text: send it privately.
settings-share-status-copied-encrypted = Copied to the clipboard. Encrypted: send the passphrase separately.
settings-share-status-copied-plain = Copied to the clipboard. It holds live API keys in plain text: send it privately.
settings-share-button-working = Working…
settings-share-button-save = Save to file…
settings-share-button-copy = Copy
settings-share-button-close = Close

## Settings pane
settings-pane-toast-edit-config = Edit config.toml directly for advanced entries

## Context view (views/context*.rs)

settings-context-title = Context
settings-context-default-agent = main agent
settings-context-default-model = session model

## Segment kinds (legend)
settings-context-kind-system = System prompt
settings-context-kind-tools = Tools
settings-context-kind-files = Project files and memory
settings-context-kind-summary = Compaction summary
settings-context-kind-history = History
settings-context-kind-user = Your messages
settings-context-kind-assistant = Replies
settings-context-kind-tool-outputs = Tool outputs
settings-context-kind-agent = Subagent results

## Chunk sort
settings-context-sort-conversation = Order
settings-context-sort-largest = Largest
settings-context-sort-marked = Marked

## Header and gauge
# { $percent } is a number, e.g. 75.
settings-context-cache-percent = { $percent }% cached
settings-context-cache-unknown = — cached
settings-context-button-compact = Compact now
settings-context-window-heading = Window
# { $percent } is a number; { $tokens } is a short token count such as 850K.
settings-context-window-auto-compact = auto-compact at { $percent }% · { $tokens }

## Composition bar and legend
settings-context-bar-empty = No active context tokens yet
settings-context-legend-active = Active context
settings-context-legend-cached = Cached share
settings-context-legend-marked = Marked for pruning
settings-context-legend-cache-breakpoint = Cache breakpoint
# Short form of "Cache breakpoint" in the label above a breakpoint marker, e.g. "cache 1 · 42K".
settings-context-cache-breakpoint-short = cache

## Prune callout
# { $tokens } is a short token count such as 24K.
settings-context-callout-flagged = { $tokens } flagged as probably not needed any more.
settings-context-callout-heuristic = A heuristic guess, not a model's verdict: reads of files edited since, searches whose files were read in full, long passing test logs. Nothing is dropped unless you press Prune now.
# { $tokens } is a short token count such as 24K.
settings-context-callout-heuristic-rewrite = A heuristic guess, not a model's verdict: reads of files edited since, searches whose files were read in full, long passing test logs. Nothing is dropped unless you press Prune now. Dropping it now re-writes the prompt cache (~{ $tokens } tokens).
settings-context-callout-all-kept = All marked chunks are kept by you. Toggle any row below to allow pruning.
settings-context-callout-nothing-flagged = Nothing flagged. Pled Harness flags results that look stale by simple rules (no model call); you can keep any of them.
settings-context-callout-empty = Showing session context totals and cache hit ratio. Per-item breakdown and selective pruning appear once the conversation builds up.
settings-context-callout-pruned-earlier = Pruned earlier this session: { $note }
settings-context-button-prune-now = Prune now
settings-context-button-keep-all = Keep all
settings-context-button-allow-all-pruning = Allow all pruning

## Chunk table
settings-context-chunks-empty = No individual context items in this session yet.
# { $count } is the number of chunks.
settings-context-chunks-heading = Context chunks ({ $count })
settings-context-breakpoint-latest-hint = everything above is read from cache
settings-context-chunk-not-cached = not cached yet
settings-context-chunk-flagged-kept = Flagged, kept by you: { $reason }
settings-context-chunk-flagged-heuristic = Flagged (heuristic): { $reason }
settings-context-button-allow-pruning = Allow pruning
settings-context-button-keep = Keep

## Command line tool (macOS app only: the pled command for Terminal)
settings-cli-heading = Command line tool
settings-cli-checking = Checking…
# { $path } is where the pled link is.
settings-cli-state-installed = Installed: { $path }
settings-cli-state-missing = Not installed. After installing, the pled command works in Terminal.
# { $path } is the other pled that is already there.
settings-cli-state-other = Another pled is already at { $path }; it is left as it is.
settings-cli-button-install = Install
settings-cli-button-remove = Remove
settings-cli-removed = Removed.

## Beginner Mode & Setup import
settings-beginner-exit-button = Full mode
settings-empty-session-beginner-hint = Write your request below or use the microphone button to dictate.
settings-first-run-beginner-title = Interface mode
settings-first-run-beginner-desc = Beginner Mode hides technical panels and complex settings, and locks reasoning effort to xhigh.
settings-first-run-mode-standard = Standard
settings-first-run-mode-beginner = Beginner
settings-first-run-setup-hint = Have a setup .toml file? Drag and drop it anywhere into this window to apply it automatically.
settings-first-run-setup-import-button = Import setup…
settings-sections-providers-button-import = Import setup…
settings-share-include-beginner = Enable Beginner Mode

## Navigation, MCP OAuth, agent memory, and permission rules
settings-nav-memory = Memory

settings-mcp-auth-in-progress = Signing in…
settings-mcp-auth-required = Auth required
settings-mcp-auth-signed-in = Signed in

settings-memory-button-delete-confirm = Confirm delete
settings-memory-button-new = New memory
settings-memory-button-pin = Pin
settings-memory-button-unpin = Unpin
settings-memory-empty = No memories match the current filter.
settings-memory-error-empty = Enter a title or note text.
settings-memory-filter-all = All
settings-memory-heading = Agent memory
settings-memory-hint = Pinned notes are injected into every prompt; other notes are recalled on demand. New memories default to your configured scope.
settings-memory-kind-decision = Decision
settings-memory-kind-fact = Fact
settings-memory-kind-gotcha = Gotcha
settings-memory-kind-lesson = Lesson
settings-memory-kind-preference = Preference
settings-memory-label-pinned = Pinned
settings-memory-loading = Loading memories…
settings-memory-meta = { $recalls } recalls · updated { $updated }
settings-memory-scope-global = Global
settings-memory-scope-project = Project
settings-memory-search-placeholder = Search memories…
settings-memory-tags-placeholder = Tags (comma-separated)
settings-memory-text-placeholder = Memory content
settings-memory-title-placeholder = Title
settings-memory-untitled = Untitled memory

settings-rules-button-add = Add rule
settings-rules-clear-session = Clear session grants
settings-rules-clear-session-count = Clear session grants ({ $count })
settings-rules-error-empty = Enter a rule pattern (for example, bash:cargo test *).
settings-rules-group-global-allow = Global allow
settings-rules-group-global-deny = Global deny
settings-rules-group-other = Other rules
settings-rules-group-project-allow = Project allow
settings-rules-group-project-deny = Project deny
settings-rules-group-session-allow = Session grants
settings-rules-pattern-placeholder = tool or tool:pattern
