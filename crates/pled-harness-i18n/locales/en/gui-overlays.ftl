## GUI overlays and dialogs: palettes, model picker, prompts, permissions. Keys start with `overlay-<name>-`.

## Model picker overlay (crates/pled-harness-gui/src/overlays/models/*). Keys start with `overlay-models-`.

## Views, search, and empty states
overlay-models-view-simple = Simple
overlay-models-view-advanced = Advanced
overlay-models-search-placeholder = Search models, providers, profiles
overlay-models-empty-no-match = No model matches. Clear a filter or the search.
overlay-models-empty-loading = Loading models…
overlay-models-empty-no-models = No models available. Add a provider to get started.
overlay-models-empty-failed = Could not load the model list.
overlay-models-retry = Retry

## Scopes
overlay-models-scope-recent = Recent
overlay-models-scope-favourites = Favourites
overlay-models-scope-all = All models
overlay-models-scope-all-short = All
overlay-models-scope-providers-heading = Providers
overlay-models-scope-add-provider = Add provider

## Filters and tiers
overlay-models-tier-frontier = Frontier
overlay-models-tier-standard = Standard
overlay-models-tier-flash = Flash
overlay-models-tier-nano = Nano
overlay-models-tier-unrated = Unrated
overlay-models-tier-frontier-summary = Top intelligence index · the one for hard problems
overlay-models-tier-standard-summary = Capable all-rounder · everyday coding
overlay-models-tier-flash-summary = Fast and cheap · subagents and compaction
overlay-models-tier-nano-summary = Smallest and cheapest · titles and small calls
overlay-models-tier-unrated-summary = The catalogs do not rate this model
overlay-models-filter-vision = Vision
overlay-models-filter-fits-context = Fits context
# { $used } is the compact session token count (e.g. "182K").
overlay-models-filter-fits-tokens = Fits { $used }

## Kinds (tabs and section headers)
overlay-models-kind-heading = Kind
overlay-models-kind-all = all
overlay-models-kind-chat = chat
overlay-models-kind-image = image
overlay-models-kind-embedding = embedding
overlay-models-kind-rerank = rerank
overlay-models-kind-video = video
overlay-models-kind-other = other
overlay-models-kind-section-chat = Chat
overlay-models-kind-section-image = Image
overlay-models-kind-section-embedding = Embedding
overlay-models-kind-section-rerank = Rerank
overlay-models-kind-section-video = Video
overlay-models-kind-section-other = Other

## Sorting
overlay-models-sort-heading = Sort
overlay-models-sort-provider = Provider
overlay-models-sort-coding = Coding
overlay-models-sort-intelligence = Intelligence
overlay-models-sort-speed = Speed
overlay-models-sort-price = Price

## Keyboard footer
overlay-models-kbd-move = move
overlay-models-kbd-scope = scope
overlay-models-kbd-effort = effort
overlay-models-kbd-effort-or-group = effort / open group
overlay-models-kbd-fusion-roles = lead / sidekick
overlay-models-kbd-pick-model = pick model
overlay-models-kbd-favourite = favourite
overlay-models-kbd-apply = apply
overlay-models-kbd-close = close

## Row metrics, chips, and prices
overlay-models-metric-intel = intel
overlay-models-metric-tps = tok/s
overlay-models-metric-coding = coding
overlay-models-chip-current = current
overlay-models-chip-via-cli = via CLI
overlay-models-chip-reasoning = reasoning
overlay-models-chip-vision = vision
overlay-models-chip-audio = audio
overlay-models-chip-live-stt = live STT
overlay-models-chip-trains-on-data = trains on data
overlay-models-chip-limited-regions = limited regions
overlay-models-price-local = local
overlay-models-price-free = free
# { $value } is a formatted throughput number (e.g. "62" or "7.2").
overlay-models-unit-tps = { $value } tok/s
# { $value } is a formatted latency number in seconds (e.g. "1.9").
overlay-models-unit-seconds = { $value } s

## Provider auth status
overlay-models-auth-no-key = no key needed
overlay-models-auth-configured = configured
# { $detail } is the active account or auth method.
overlay-models-auth-signed-in = signed in · { $detail }
overlay-models-auth-needs-sign-in = needs sign in
overlay-models-auth-signed-out = signed out

## Detail pane: header, effort, target role
overlay-models-detail-empty = Select a model to view details
# { $model } is the model display name.
overlay-models-detail-use-model = Use { $model }

## Devin Fusion row: the Lead and Sidekick panel
overlay-models-fusion-intro = The lead plans, delegates and reviews; one persistent sidekick explores, implements and runs tests.
overlay-models-fusion-apply = Apply Fusion pair
overlay-models-fusion-use = Use Fusion
overlay-models-fusion-turn-off = Turn off Fusion
overlay-models-detail-subscription-quota = Subscription quota
# { $provider } is the provider name; { $auth } is its auth status text.
overlay-models-detail-provider-subtitle-recent = { $provider } · { $auth } · recent
overlay-models-detail-effort = Effort
overlay-models-detail-effort-not-configurable = Not configurable for this model
overlay-models-detail-effort-scale = Faster · Smarter
overlay-models-effort-low = Low
overlay-models-effort-medium = Medium
overlay-models-effort-high = High
overlay-models-effort-xhigh = xHigh
overlay-models-effort-max = Max
overlay-models-effort-short-low = low
overlay-models-effort-short-medium = med
overlay-models-effort-short-high = high
overlay-models-effort-short-xhigh = xhigh
overlay-models-effort-short-max = max
overlay-models-effort-low-desc = Light reasoning for routine edits
overlay-models-effort-medium-desc = Balanced
overlay-models-effort-high-desc = Careful; the frontier default
overlay-models-effort-xhigh-desc = Long reasoning for hard bugs
overlay-models-effort-max-desc = Slowest and deepest
overlay-models-detail-use-for = Use for
overlay-models-use-for-session = This session
overlay-models-use-for-subagents = Subagents
overlay-models-use-for-compaction = Compaction
overlay-models-use-for-voice = Voice
overlay-models-use-for-session-hint = Next turn runs on it
overlay-models-use-for-subagents-hint = Default for spawned agents
overlay-models-use-for-compaction-hint = Writes history summaries
overlay-models-use-for-voice-hint = Transcribes voice input

## Detail pane: stats and profile
overlay-models-stats-context-window = Context window
# { $used } is the compact session token count (e.g. "182K").
overlay-models-stats-context-in-use = { $used } in use
overlay-models-stats-context-overflow = Smaller than the current context. Pled Harness compacts the history to fit before the next turn.
overlay-models-stats-max-output = Max output
overlay-models-stats-price = Price per M, in / out
overlay-models-stats-plan-usage = Plan usage
# { $plan } is the plan name (e.g. "Go"); { $amount } is the monthly allowance.
overlay-models-stats-plan-per-month = { $plan } { $amount }/mo
# { $name } is the tier name (e.g. "Frontier").
overlay-models-profile-heading = { $name } profile
# { $name } is the tier name (e.g. "Frontier").
overlay-models-profile-heading-estimated = { $name } profile · estimated
# { $summary } is the tier's summary description.
overlay-models-profile-summary-estimated = { $summary } · the catalogs do not rate this model; placed by price, name and window
overlay-models-profile-edit = Edit
overlay-models-detail-back = Back to models
overlay-models-details-btn = Details

## Detail pane: benchmarks card
overlay-models-bench-title = Benchmarks
overlay-models-bench-coding = Coding Index
overlay-models-bench-intelligence = Intelligence Index
overlay-models-bench-agentic = Agentic Index
overlay-models-bench-output-speed = Output speed
overlay-models-bench-first-token = First token
overlay-models-bench-blended-price = Blended / M

## Command palette

overlay-palette-search-placeholder = Search commands, skills, and actions…
overlay-palette-result-count = { $count ->
    [one] { $count } result
   *[other] { $count } results
}
overlay-palette-empty = No commands available.
overlay-palette-no-matches = Nothing matches “{ $query }”.

overlay-palette-category-all = All
overlay-palette-category-actions = Actions
overlay-palette-category-commands = Commands
overlay-palette-category-skills = Skills
overlay-palette-category-settings = Settings
overlay-palette-category-models = Models
overlay-palette-category-sessions = Sessions
overlay-palette-category-files = Files
overlay-palette-category-keys = Keys

overlay-palette-badge-action = action
overlay-palette-badge-command = command
overlay-palette-badge-skill = skill
overlay-palette-badge-setting = setting
overlay-palette-badge-model = model
overlay-palette-badge-session = session
overlay-palette-badge-file = file
overlay-palette-badge-key = key

overlay-palette-footer-move = move
overlay-palette-footer-run = run
overlay-palette-footer-category = category
overlay-palette-footer-close = close

overlay-palette-action-new-session = New session
overlay-palette-action-new-session-desc = Start a fresh conversation in the current folder
overlay-palette-action-sessions = Switch session
overlay-palette-action-sessions-desc = Browse and resume recent sessions
overlay-palette-action-model-picker = Choose model
overlay-palette-action-model-picker-desc = Switch session model or reasoning effort
overlay-palette-action-cycle-mode = Cycle permission mode
overlay-palette-action-cycle-mode-desc = Switch between Build, Auto, Plan, and Bypass
overlay-palette-action-cycle-effort = Cycle reasoning effort
overlay-palette-action-cycle-effort-desc = Step to the next supported effort level
overlay-palette-action-voice = Toggle voice input
overlay-palette-action-voice-desc = Record speech and transcribe it into the composer
overlay-palette-action-context = Open context view
overlay-palette-action-context-desc = Inspect token utilization and compact context
overlay-palette-action-compact = Compact conversation
overlay-palette-action-compact-desc = Summarize older history to free context window
overlay-palette-action-clear = Clear context
overlay-palette-action-clear-desc = Reset the current session transcript
overlay-palette-action-settings = Open settings
overlay-palette-action-settings-desc = Configure appearance, models, providers, and daemon
overlay-palette-action-shortcuts = Keyboard shortcuts
overlay-palette-action-shortcuts-desc = Show all keyboard bindings
overlay-palette-action-toggle-sidebar = Toggle sidebar
overlay-palette-action-toggle-rail = Toggle activity panel
overlay-palette-action-stop = Stop running turn
overlay-palette-action-stop-desc = Interrupt the main agent
overlay-palette-action-switch-theme = Switch theme
overlay-palette-action-switch-theme-desc = Toggle dark or light theme

overlay-palette-session-current = current · { $path }
overlay-palette-settings-tab-title = Settings › { $tab }
overlay-palette-settings-tab-desc = Jump to settings section

## Shell overlay data builders

overlay-shell-daemon-not-connected = not connected
overlay-shell-daemon-memory-summary = { $count } resident session(s) · { $bytes }
overlay-shell-daemon-idle-shutdown = { $minutes } min
overlay-shell-context-no-model = No model selected
overlay-shell-context-main-agent = main agent

## Text-selection context menu

overlay-context-menu-copy = Copy
overlay-context-menu-copy-markdown = Copy as Markdown
overlay-context-menu-quote = Quote in reply
overlay-context-menu-ask = Ask about this
overlay-context-menu-explain = Explain
overlay-context-menu-search-project = Search in project

## Keyboard shortcuts sheet

overlay-shortcuts-title = Keyboard shortcuts
overlay-shortcuts-rebind-hint = Rebind in Settings › Input
overlay-shortcuts-filter-placeholder = Filter shortcuts or keys…
overlay-shortcuts-chord-or = or
overlay-shortcuts-count = { $count ->
    [one] { $count } shortcut
   *[other] { $count } shortcuts
}
overlay-shortcuts-empty = No shortcuts configured.
overlay-shortcuts-no-matches = No shortcuts match “{ $query }”.
overlay-shortcuts-footer-clear-filter = clear filter
overlay-shortcuts-footer-close = close

## Folder picker

overlay-folder-picker-placeholder-local = Path
overlay-folder-picker-placeholder-remote = A folder on { $host }, e.g. /home/you/project
overlay-folder-picker-no-such-dir = No such directory: { $path }
overlay-folder-picker-truncated = { $count ->
    [one] Showing the first { $count } entry
   *[other] Showing the first { $count } entries
}
overlay-folder-picker-open-local = open this directory
overlay-folder-picker-open-remote = open on { $host }
overlay-folder-picker-type-remote = type a full path on { $host }
overlay-folder-picker-footer-select = select
overlay-folder-picker-footer-complete = complete
overlay-folder-picker-footer-open = open
overlay-folder-picker-footer-open-or-enter = open / enter folder
overlay-folder-picker-footer-close = close

## Relative timestamps shared across overlays.

overlay-time-now = now
overlay-time-minutes-short = { $count }m
overlay-time-hours-short = { $count }h
overlay-time-yesterday = yesterday
overlay-time-days-short = { $count }d
overlay-time-months-short = { $count }mo
overlay-time-years-short = { $count }y

## Session switcher overlay.

overlay-sessions-search-placeholder = Search sessions by title, project, branch, or model…
overlay-sessions-rename-placeholder = Session name…
overlay-sessions-count = { $count ->
    [one] { $count } session
   *[other] { $count } sessions
}
overlay-sessions-button-new = New
overlay-sessions-empty = No sessions yet.
# { $query } is the user's trimmed search query.
overlay-sessions-no-match = No sessions match “{ $query }”.
overlay-sessions-turns = { $count ->
    [one] { $count } turn
   *[other] { $count } turns
}
overlay-sessions-chip-current = current
overlay-sessions-chip-confirm-delete = confirm delete

overlay-sessions-status-running = running a turn
overlay-sessions-status-waiting = waiting for input
overlay-sessions-status-failed = last turn failed
overlay-sessions-status-idle = idle
overlay-sessions-status-running-short = running
overlay-sessions-status-waiting-short = needs input
overlay-sessions-status-failed-short = failed

overlay-sessions-preview-none = No session selected.
overlay-sessions-preview-last-messages = Last messages
overlay-sessions-preview-no-messages = No messages yet.
overlay-sessions-preview-model = Model
overlay-sessions-preview-turns = Turns
overlay-sessions-preview-spent = Spent
overlay-sessions-preview-state = State
overlay-sessions-button-switch = Switch
overlay-sessions-button-rename = Rename
overlay-sessions-button-delete = Delete
overlay-sessions-button-confirm-delete = Confirm delete

overlay-sessions-hint-move = move
overlay-sessions-hint-switch = switch
overlay-sessions-hint-new = new
overlay-sessions-hint-rename = rename
overlay-sessions-hint-delete = delete
overlay-sessions-hint-close = close

## Subagent peek popover.

overlay-peek-steer-placeholder = Steer subagent…

overlay-peek-status-idle = idle
overlay-peek-status-thinking = thinking
overlay-peek-status-running = running
overlay-peek-status-waiting-approval = needs approval
overlay-peek-status-waiting-parent = waiting parent
overlay-peek-status-finished = done
overlay-peek-status-failed = failed
overlay-peek-status-stopped = stopped

# { $prompt } is the question text asked by the agent.
overlay-peek-question-answered = Asked: { $prompt } (answered)
# { $prompt } is the question text asked by the agent.
overlay-peek-question-asking = Asking: { $prompt }
overlay-peek-images = { $count ->
    [one] [{ $count } image]
   *[other] [{ $count } images]
}
# { $tokens } is a formatted token count such as "16k".
overlay-peek-tokens = { $tokens } tok
# { $task } is the subagent's assigned task prompt.
overlay-peek-task = Task { $task }
overlay-peek-earlier-rows = { $count ->
    [one] … { $count } earlier row
   *[other] … { $count } earlier rows
}
overlay-peek-empty = No transcript entries yet.
overlay-peek-working = Working
# { $summary } is the finished subagent's summary text.
overlay-peek-result = Result { $summary }
# { $error } is the failed subagent's error text.
overlay-peek-error = Error { $error }

overlay-peek-button-send = Send
overlay-peek-button-cancel = Cancel
overlay-peek-status-live = Live
overlay-peek-status-readonly = Read-only
overlay-peek-button-steer = Steer
overlay-peek-button-stop = Stop
overlay-peek-button-open = Open

## Prompt cards: risk badges, permission prompts, and model questions (crates/pled-harness-gui/src/prompts/*).

## Risk badge chips
overlay-prompts-risk-safe = Safe
overlay-prompts-risk-low = Low
overlay-prompts-risk-caution = Caution
overlay-prompts-risk-dangerous = Dangerous

## Permission prompt options and actions
overlay-permission-option-reject = Reject
overlay-permission-option-deny = Deny
overlay-permission-option-apply = Apply
overlay-permission-option-apply-anyway = Apply anyway
overlay-permission-option-allow-once = Allow once
overlay-permission-option-apply-session = Apply edits this session
overlay-permission-option-allow-session = Allow for session
# { $rule } is the project permission rule pattern.
overlay-permission-option-allow-project = Allow for project ({ $rule })
overlay-permission-note-placeholder = Tell Pled Harness what to do instead
overlay-permission-note-send = Send
overlay-permission-note-back = Back
overlay-permission-note-open-reject = Reject with a note…
overlay-permission-note-open-deny = Deny with a note…
overlay-permission-footer-dangerous = Dangerous commands are never remembered for the session.
# { $max } is the highest numeric shortcut digit (1..=4).
overlay-permission-footer-hints = Enter default · 1-{ $max } options · E explain · Esc deny
overlay-permission-explain = Explain
# { $agent } is the requesting agent's name.
overlay-permission-requested-by = requested by { $agent }

## Permission explanation box and resolved summary
overlay-permission-explain-requested = Explanation requested…
overlay-permission-explain-heading = Explanation
overlay-permission-explain-level-none = None
overlay-permission-explain-level-low = Low
overlay-permission-explain-level-medium = Medium
overlay-permission-explain-level-high = High
overlay-permission-explain-level-catastrophic = Catastrophic
overlay-permission-resolved-allow-once = Allowed once
overlay-permission-resolved-allow-session = Allowed for session
overlay-permission-resolved-allow-project = Allowed for project
overlay-permission-resolved-deny = Denied
# { $note } is the user's optional deny reason note.
overlay-permission-resolved-note = · "{ $note }"

## Question prompt card
overlay-question-free-text-placeholder = Something else…
# { $max } is the highest numeric shortcut digit (1..=9).
overlay-question-hint-multi-submit = 1-{ $max } or Space toggle · Enter to submit
# { $max } is the highest numeric shortcut digit (1..=9).
overlay-question-hint-multi-continue = 1-{ $max } or Space toggle · Enter to continue
# { $max } is the highest numeric shortcut digit (1..=9).
overlay-question-hint-single-submit = 1-{ $max } to pick · Enter to submit
# { $max } is the highest numeric shortcut digit (1..=9).
overlay-question-hint-single-continue = 1-{ $max } to pick · Enter to continue
# { $agent } is the asking agent's name.
overlay-question-asks = { $agent } asks
overlay-question-chip-multi-select = multi-select
overlay-question-button-submit = Submit
overlay-question-button-next = Next
overlay-question-button-back = Back
overlay-question-button-skip = Skip
# { $current } is the 1-based step index, { $total } is the total question count.
overlay-question-progress = { $current } of { $total }
overlay-question-chip-suggested = suggested
overlay-question-dismissed = Dismissed

## Beginner mode toggle
overlay-palette-action-toggle-beginner = Toggle Beginner Mode
overlay-palette-action-toggle-beginner-desc = Switch between simplified Beginner Mode and the full interface

## Bug reports and feedback
overlay-palette-action-report-bug = Report a Bug
overlay-palette-action-report-bug-desc = Send an anonymous, privacy-checked bug report
overlay-palette-action-send-feedback = Send Feedback
overlay-palette-action-send-feedback-desc = Suggest a feature or improvement anonymously

## Paste editor, prompt history, and media model roles
overlay-paste-editor-placeholder = Pasted text…
overlay-paste-editor-title = { $name }
overlay-paste-editor-remove = Remove
overlay-paste-editor-unwrap = Unwrap inline
overlay-paste-editor-cancel = Cancel
overlay-paste-editor-save = Save

overlay-history-search-placeholder = Search prompt history…
overlay-history-empty = No prompt history yet
overlay-history-no-match = No matching prompts
overlay-history-preview-heading = Preview
overlay-history-kbd-move = move
overlay-history-kbd-insert = insert
overlay-history-kbd-close = close

overlay-models-use-for-image = Image
overlay-models-use-for-image-hint = Default for image generation
overlay-models-use-for-video = Video
overlay-models-use-for-video-hint = Default for video generation
