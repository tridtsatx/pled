## TUI menus, settings screen, pickers, search, history search, and overlays.
## Keys start with `tui-`.

## Relative time and sizes

tui-age-just-now = just now
tui-age-minutes = { $count }m ago
tui-age-hours = { $count }h ago
tui-age-days = { $count }d ago
tui-duration-ago = { $duration } ago

tui-size-b = { $count } B
tui-size-kb = { $value } KB

## Overlays and transcript scroll indicator

tui-overlay-title-loading = { $title } — loading…
tui-overlay-title-offline = { $title } — offline copy
tui-rail-overlay-title = Plan & Agents
tui-rail-overlay-hint = esc close

tui-dialog-more-below = { $count ->
    [one] ↓ { $count } more line below
   *[other] ↓ { $count } more lines below
}

tui-popup-queued = queued #{ $index }

## Pickers (effort, mode, theme, question)

tui-picker-effort-title = Effort
tui-picker-effort-faster = Faster
tui-picker-effort-smarter = Smarter
tui-picker-effort-desc-low = low: fastest, minimal reasoning
tui-picker-effort-desc-medium = medium: balanced
tui-picker-effort-desc-high = high: deep reasoning for hard tasks
tui-picker-effort-desc-xhigh = xhigh: extra reasoning; sent as `high` unless the provider maps it
tui-picker-effort-desc-max = max: maximum reasoning, slow and expensive
tui-picker-effort-unsupported = not supported by the current model

tui-picker-mode-title = Mode
tui-picker-mode-safer = Safer
tui-picker-mode-freer = Freer
tui-picker-mode-desc-build = ask before edits and commands
tui-picker-mode-desc-auto = accept workspace edits, ask for commands
tui-picker-mode-desc-plan = read-only, plan mode
tui-picker-mode-desc-bypass = bypass permissions on

tui-picker-hint = { $arrows } adjust{ $sep }enter confirm{ $sep }esc cancel

tui-theme-picker-title-select = Color Theme
tui-theme-picker-title-base = Select Base Theme
tui-theme-picker-tag-builtin-light = built-in · light
tui-theme-picker-tag-builtin = built-in
tui-theme-picker-tag-user = user
tui-theme-picker-tag-light = light
tui-theme-picker-create = Create new one{ $ellipsis }
tui-theme-picker-hint = { $arrows } select{ $sep }enter confirm{ $sep }esc cancel

tui-question-recommended = recommended
tui-question-type-something = { $num }. Type something.
tui-question-placeholder = enter your answer
tui-question-hint-typing = type an answer{ $sep }enter send{ $sep }esc back
tui-question-hint-select = { $arrows } select
tui-question-hint-pick = 1-{ $max } pick
tui-question-hint-toggle = space toggle
tui-question-hint-question = { $side } question
tui-question-hint-type = t type
tui-question-hint-dismiss = esc dismiss

## Search and History Search

tui-search-title = Search
tui-search-no-matches = no matches
tui-search-results = { $count ->
    [one] { $count } result
   *[other] { $count } results
}
tui-search-chip-all = all
tui-search-current = current
tui-search-hint = { $arrows } move   enter open   tab category   ctrl+u clear   esc close

tui-search-cat-command = command
tui-search-cat-commands = commands
tui-search-cat-setting = setting
tui-search-cat-settings = settings
tui-search-cat-theme = theme
tui-search-cat-themes = themes
tui-search-cat-model = model
tui-search-cat-models = models
tui-search-cat-session = session
tui-search-cat-sessions = sessions
tui-search-cat-file = file
tui-search-cat-files = files
tui-search-cat-key = key
tui-search-cat-keys = keys
tui-search-cat-menu = menu

tui-search-cmd-insert = enter puts /{ $name } in the prompt { $args }
tui-search-cmd-run = enter runs it · { $help }
tui-search-theme-apply = enter applies the theme
tui-search-model-detail = { $ctx } context · enter switches the session to it
tui-search-session-detail = { $place } · enter resumes it
tui-search-session-message-detail = { $path } · found in its messages · enter resumes it
tui-search-file-detail = enter inserts @{ $path } into the prompt
tui-search-key-detail = { $scope } scope · enter opens it in Keybindings
tui-search-menu-detail = enter opens { $title }

tui-history-title = History
tui-history-no-matches = no matches
tui-history-empty = no history yet
tui-history-kind-prompt = prompt
tui-history-kind-prompts = prompts
tui-history-detail = { $count ->
    [one] enter puts it in the prompt
   *[other] { $count } lines · enter puts it in the prompt
}
tui-history-hint = { $arrows } move   enter use   tab kind   ctrl+u clear   esc close
tui-history-hint-with-key = { $arrows } move   enter use   tab kind   { $key } older   ctrl+u clear   esc close

## Settings screen

tui-settings-title = Settings
tui-settings-no-match-hint = no settings match: backspace edits the search, esc clears it
tui-settings-hint-editing = enter save   esc cancel   ctrl+u clear
tui-settings-hint-searching = enter change   { $vertical } move   { $horizontal } tabs   tab groups   esc clear search
tui-settings-hint-normal = enter/space change   { $horizontal } tabs   tab groups   type to search   esc close
tui-settings-match-none = no match
tui-settings-match-count = { $count ->
    [one] { $count } match
   *[other] { $count } matches
}
tui-settings-row-default = (default: { $value })
tui-settings-unset = unset
tui-settings-kind-bool = on or off
tui-settings-kind-integer = a whole number, { $min } to { $max }
tui-settings-kind-float = a number, { $min } to { $max }
tui-settings-kind-string = text
tui-settings-kind-enum = one of: { $options }
tui-settings-kind-action = enter opens { $command }
tui-settings-footer-default = default: { $value }
tui-settings-footer-key = config key: { $key }
tui-settings-apply-next-turn = applies on the next turn
tui-settings-apply-restart = applies after a daemon restart
tui-settings-apply-restart-client = applies after restarting Pled Harness
tui-settings-origin-env = overridden by an environment variable

## Shared menu chrome, titles, and detail field labels

tui-key-unbound = unbound

tui-menu-title-root = Menu
tui-menu-title-plugins = Plugins
tui-menu-title-keys = Keys
tui-menu-title-files = Files
tui-menu-title-sessions = Sessions
tui-menu-title-import = Import
tui-menu-title-help = Help
tui-menu-title-background = Background
tui-menu-title-git-branches = Branches
tui-menu-title-skills = Skills

tui-menu-status-loading = loading
tui-menu-status-loading-more = loading more
tui-menu-status-offline-copy = offline copy
tui-menu-empty-loading = loading…

tui-menu-esc-back = esc back
tui-menu-enter-import = enter import
tui-menu-enter-output = enter output
tui-menu-enter-diff = enter diff
tui-menu-filter-count = { $shown } of { $total }
tui-menu-capture-prompt = Press a key for
tui-menu-capture-cancel = esc cancels
tui-menu-hint-edit = enter confirm{ $sep }esc cancel
tui-menu-hint-capture = press a key{ $sep }esc cancel

tui-menu-field-args = args
tui-menu-field-author = author
tui-menu-field-binding = binding
tui-menu-field-branch = branch
tui-menu-field-capabilities = capabilities
tui-menu-field-category = category
tui-menu-field-command = command
tui-menu-field-contents = contents
tui-menu-field-current = current
tui-menu-field-cwd = cwd
tui-menu-field-date = date
tui-menu-field-default = default
tui-menu-field-description = description
tui-menu-field-diff = diff
tui-menu-field-duration = duration
tui-menu-field-error = error
tui-menu-field-exit-code = exit code
tui-menu-field-first-prompt = first prompt
tui-menu-field-from = from
tui-menu-field-id = id
tui-menu-field-installed = installed
tui-menu-field-key = key
tui-menu-field-kind = kind
tui-menu-field-last-touch = last touch
tui-menu-field-log = log
tui-menu-field-marketplace = marketplace
tui-menu-field-match = match
tui-menu-field-mode = mode
tui-menu-field-model = model
tui-menu-field-ops = ops
tui-menu-field-output = output
tui-menu-field-path = path
tui-menu-field-progress = progress
tui-menu-field-prompts = prompts
tui-menu-field-scope = scope
tui-menu-field-source = source
tui-menu-field-status = status
tui-menu-field-target = target
tui-menu-field-tip = tip
tui-menu-field-touches = touches
tui-menu-field-transport = transport
tui-menu-field-url = url
tui-menu-field-version = version
tui-menu-field-where = where

## Hub (root menu)

tui-menu-root-settings = Settings
tui-menu-root-settings-hint = opens the settings screen
tui-menu-root-plugins = Plugins
tui-menu-root-skills = Skills
tui-menu-root-keys = Keybindings
tui-menu-root-theme = Theme
tui-menu-root-theme-hint = opens the theme picker
tui-menu-root-model = Model
tui-menu-root-model-hint = opens the model picker
tui-menu-root-sessions = Sessions
tui-menu-root-files = Files
tui-menu-root-background = Background
tui-menu-root-import = Import
tui-menu-root-help = Help

tui-menu-root-settings-summary = { $total } fields
tui-menu-root-settings-summary-changed = { $total } fields · { $changed } changed
tui-menu-root-plugins-installed = { $count } installed
tui-menu-root-plugins-available = { $installed } installed · { $available } available
tui-menu-root-mcp-failed = { $total } · { $failed } failed
tui-menu-root-skills-summary = { $count } skill dirs
tui-menu-root-keys-summary = { $count } custom
tui-menu-root-sessions-summary = { $count } saved
tui-menu-root-files-summary = { $count } files
tui-menu-root-files-summary-diff = { $count } files · +{ $added } −{ $removed }
tui-menu-root-background-summary = { $count } running
tui-menu-root-git-summary = { $count } commits
tui-menu-root-git-summary-branch = { $count } commits · { $branch }

## Background tasks menu

tui-menu-background-action-kill = kill
tui-menu-background-empty = no background tasks
tui-menu-background-empty-hint = jobs the agent runs in the background land here
tui-menu-background-status-running = running
tui-menu-background-status-done = done
tui-menu-background-status-failed = failed
tui-menu-background-status-killed = killed
tui-menu-background-err = { $count } err
tui-menu-background-exit = exit { $code }
tui-menu-background-log-counts = { $warnings } warnings · { $errors } errors
tui-menu-background-no-output = (no output)
tui-menu-background-tail-cut = … output cut — last { $kb } KB shown
tui-menu-background-more-above = … { $count } more lines above
tui-menu-background-unreadable = (output unreadable)
tui-menu-background-loading-output = loading output…

## Files menu

tui-menu-files-action-editor = editor
tui-menu-files-empty = no files touched yet
tui-menu-files-empty-hint = files the agent reads or writes land here
tui-menu-files-status-new = new
tui-menu-files-status-deleted = deleted
tui-menu-files-status-renamed = renamed
tui-menu-files-status-modified = modified
tui-menu-files-status-touched = touched
tui-menu-files-op-read = read
tui-menu-files-op-write = write
tui-menu-files-op-edit = edit
tui-menu-files-op-search = search
tui-menu-files-preview-empty = (empty file)
tui-menu-files-preview-truncated = … truncated
tui-menu-files-preview-unavailable = no preview — image, binary, or unreadable
tui-menu-files-preview-loading = loading preview…

## Git and Branches menus

tui-menu-git-action-branches = branches
tui-menu-git-stat-unavailable = stat unavailable: { $error }
tui-menu-git-stat-none = no file changes
tui-menu-git-stat-loading = loading stat…
tui-menu-git-empty-filtered = no matches
tui-menu-git-empty-filtered-hint = the filter hides every loaded commit
tui-menu-git-not-repo = not a git repo
tui-menu-git-not-repo-hint = the session cwd is not a checkout
tui-menu-git-missing = git is not installed
tui-menu-git-missing-hint = the git binary could not be spawned
tui-menu-git-loading-hint = the first history page is on its way
tui-menu-git-empty = no commits yet
tui-menu-git-empty-hint = the history appears after the first commit

tui-menu-branches-empty = no refs in the loaded history
tui-menu-branches-empty-hint = branch and origin/… badges land here once a decorated commit is loaded
tui-menu-branches-empty-filtered = no matches
tui-menu-branches-empty-filtered-hint = the filter hides every ref
tui-menu-branches-local = local
tui-menu-branches-remote = remote
tui-menu-branches-readonly = read-only — checkout is not in this version

## Help menu

tui-menu-help-desc-plugins = installed plugins and the marketplace
tui-menu-help-desc-mcp = MCP servers, prompts and logs
tui-menu-help-desc-keys = rebindable key actions
tui-menu-help-desc-files = files touched this turn
tui-menu-help-desc-sessions = saved sessions to resume
tui-menu-help-desc-import = import MCP servers and skills
tui-menu-help-desc-background = running background tasks
tui-menu-help-desc-git = recent commits
tui-menu-help-desc-skills = skill directories shipped by plugins
tui-menu-help-desc-remote = remote control: pair a device, see the link and paired devices

tui-menu-help-empty = nothing matches
tui-menu-help-empty-hint = the index covers commands, menus, settings and key actions
tui-menu-help-kind-command = command
tui-menu-help-kind-menu = menu
tui-menu-help-prefix-menu = menu
tui-menu-help-prefix-set = set
tui-menu-help-prefix-key = key
tui-menu-help-section-commands = Commands
tui-menu-help-section-menus = Menus
tui-menu-help-section-settings = Settings
tui-menu-help-section-keys = Keys

## Import menu

tui-menu-import-empty = nothing to import
tui-menu-import-empty-hint = no MCP servers or skills in the supported agent configs
tui-menu-import-no-config = no config
tui-menu-import-nothing-selected = nothing selected — space marks an entry, a marks the group
tui-menu-import-toast-ok = imported { $servers } servers, { $skills } skills
tui-menu-import-toast-err = imported { $servers } servers, { $skills } skills · { $failed } failed
tui-menu-import-warn-same = already imported
tui-menu-import-warn-conflict = already exists
tui-menu-import-target-mcp = [mcp.servers] in { $path }
tui-menu-import-status-new = new — not in Pled Harness yet
tui-menu-import-status-same = identical entry already configured — importing rewrites it unchanged
tui-menu-import-status-conflict = differs from the configured entry — import overwrites it
tui-menu-import-kind-mcp = MCP server
tui-menu-import-kind-skill = skill
tui-menu-import-status-empty = nothing importable found
tui-menu-import-status-selected = { $marked } of { $total } selected
tui-menu-import-status-unreadable = { $count ->
    [one] { $count } file unreadable
   *[other] { $count } files unreadable
}
tui-menu-import-action-mark = mark
tui-menu-import-action-group = group

## Keybindings menu

tui-menu-keys-scope-global = global
tui-keymap-invalid-binding = invalid binding for '{ $action }': '{ $binding }' ({ $error })
tui-keymap-unknown-action = unknown key action: '{ $action }'
tui-menu-keys-scope-prompt = prompt
tui-menu-keys-scope-menu = menu
tui-menu-keys-scope-rail = rail
tui-menu-keys-scope-panel = panel
tui-menu-keys-scope-picker = picker

tui-menu-keys-action-reset = reset
tui-menu-keys-empty = no bindings match
tui-menu-keys-empty-hint = clear the filter to list every action
tui-menu-keys-custom = { $count } custom
tui-menu-keys-claim-fallback = { $sign } { $binding } { $reason } — { $fallback } still works
tui-menu-keys-claim-no-fallback = { $sign } { $binding } { $reason } — no fallback bound
tui-menu-keys-capture-invalid = that key cannot be bound — press another, esc cancels
tui-menu-keys-capture-conflict = { $binding } is held by { $owner } — press it again to take it over, esc cancels
tui-menu-keys-capture-bound = { $binding } bound to { $action }
tui-menu-keys-none = none

tui-menu-keys-claim-alt-arrows = may be claimed by the terminal for word jumps or pane moves
tui-menu-keys-claim-sigint = interrupts the foreground process (SIGINT)
tui-menu-keys-claim-copy-paste = is terminal copy/paste on most emulators
tui-menu-keys-claim-tabs-windows = drives terminal tabs and windows
tui-menu-keys-claim-ctrl-tab = switches terminal tabs
tui-menu-keys-claim-fullscreen = toggles terminal fullscreen
tui-menu-keys-claim-super = is usually claimed by the OS

## MCP menu

tui-menu-mcp-action-restart = restart
tui-menu-mcp-action-log = log
tui-menu-mcp-loading-hint = the server list is on its way
tui-menu-mcp-empty = no MCP servers
tui-menu-mcp-empty-hint = add mcp.servers to config, or /import to discover
tui-menu-mcp-status-ready = ready
tui-menu-mcp-status-failed = failed
tui-menu-mcp-status-disabled = disabled
tui-menu-mcp-status-starting = starting
tui-menu-mcp-status-stopped = stopped
tui-menu-mcp-ready-tail = { $tools } tools · { $resources } res · { $prompts } prompts
tui-menu-mcp-failed-reason = failed: { $reason }
tui-menu-mcp-source-plugin = plugin { $plugin }
tui-menu-mcp-source-external = external
tui-menu-mcp-capabilities = { $tools } tools · { $resources } resources · { $prompts } prompts
tui-menu-mcp-reenable = enter re-enables
tui-menu-mcp-error-cut = ... error cut: showing { $shown } of { $total } bytes (l opens the log)
tui-menu-mcp-log-not-found = daemon log not found: { $path }
tui-menu-mcp-log-unreadable = could not read the daemon log
tui-menu-mcp-log-cut = ... older lines cut: last { $count } shown
tui-menu-mcp-log-empty = no daemon-log lines for '{ $name }'
tui-menu-mcp-log-debug-hint = server stderr logs at debug level (PLED_LOG=debug)

## Plugins menu

tui-menu-plugins-tab-installed = Installed
tui-menu-plugins-tab-discover = Discover
tui-menu-plugins-action-uninstall = uninstall
tui-menu-plugins-empty-installed = no plugins installed
tui-menu-plugins-empty-installed-hint = tab Discover — browse the marketplace
tui-menu-plugins-no-marketplace = no marketplace configured
tui-menu-plugins-no-marketplace-hint = /plugins owner/repo to browse one
tui-menu-plugins-marketplace-empty = this marketplace lists no plugins
tui-menu-plugins-marketplace-empty-hint = try another source with /plugins owner/repo
tui-menu-plugins-no-matches = nothing matches that search
tui-menu-plugins-no-matches-hint = backspace to clear the filter
tui-menu-plugins-tools = { $count } tools
tui-menu-plugins-commands = { $count } commands
tui-menu-plugins-skills = { $count } skills
tui-menu-plugins-source-local = local (plugins dir)
tui-menu-plugins-unsupported = ! { $items } declared but not applied
tui-menu-plugins-update = update
tui-menu-plugins-installed-ver = installed { $version }
tui-menu-plugins-status-installed = installed
tui-menu-plugins-update-available = update available
tui-menu-plugins-enter-install = enter — install

## Sessions and Skills menus

tui-menu-sessions-name-too-long = a session name holds at most { $max } characters
tui-menu-sessions-group-today = today
tui-menu-sessions-group-week = this week
tui-menu-sessions-group-earlier = earlier
tui-menu-sessions-tab-project = this project
tui-menu-sessions-tab-all = all
tui-menu-sessions-in-messages = in messages
tui-menu-sessions-search-error = message search: { $reason }
tui-menu-sessions-loading-hint = the session list is on its way
tui-menu-sessions-empty-filtered = no sessions match
tui-menu-sessions-empty-filtered-hint = backspace to clear the filter
tui-menu-sessions-empty-project = no sessions in this project
tui-menu-sessions-empty-project-hint = tab lists every project
tui-menu-sessions-empty = no sessions yet
tui-menu-sessions-empty-hint = this is the first one
tui-menu-sessions-action-rename = rename
tui-menu-sessions-action-delete = delete
tui-menu-sessions-confirm-delete = { $key } again deletes "{ $title }" and its history for good
tui-menu-sessions-more = older sessions
tui-menu-sessions-more-hint = enter loads the next { $count }

tui-menu-skills-dirs = { $count } skill dirs
tui-menu-skills-empty = no skills installed
tui-menu-skills-empty-hint = skills ship with plugins — /plugins to browse the marketplace
tui-menu-skills-unavailable = no skills available in this session
tui-menu-skills-unavailable-hint = check skills settings and the project's .pled/skills directory

## Remote menu

tui-menu-title-remote = Remote
tui-menu-root-remote = Remote
tui-menu-remote-status = { $link } · { $devices } device(s)
tui-menu-remote-status-unloaded = waiting for the daemon…
tui-menu-remote-link-off = off
tui-menu-remote-link-connecting = connecting to the relay
tui-menu-remote-link-connected = connected to the relay
tui-menu-remote-link-retrying = relay unreachable, retrying
tui-menu-remote-action-pair = pair a device
tui-menu-remote-offer-title = Pairing code
tui-menu-remote-offer-hint = scan it in the Pled Harness app, or paste it into `pled --remote` on the other machine
tui-menu-remote-offer-wait = waiting for a device… esc cancels the code
tui-menu-remote-devices = Paired devices
tui-menu-remote-devices-empty = no devices are paired
tui-menu-remote-device-connected = connected now
tui-menu-remote-device-seen = last seen { $ago }
tui-menu-remote-device-revoke = revoke
tui-menu-remote-confirm-revoke = enter again revokes "{ $name }"
tui-menu-remote-enable = Remote control is off: enter turns it on
tui-menu-remote-enable-failed = could not turn remote control on: { $error }
tui-menu-remote-host-hint = this daemon's remote control; `pled --remote` on another machine pairs with it
