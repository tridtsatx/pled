## Terminal UI transcript, tool cards, key descriptions, model palette, analyze, panel, rail, paste & clipboard.
## Keys start with `tui-`.

## Keybinding action descriptions

tui-key-follow-agent = Follow agent (auto-scroll)
tui-key-files-overlay = Show touched files overlay
tui-key-next-agent = Select next agent / task
tui-key-prev-agent = Select previous agent / task
tui-key-session-picker = Open session picker
tui-key-bg-list = Open background tasks list
tui-key-scroll-up = Scroll transcript up
tui-key-scroll-down = Scroll transcript down
tui-key-scroll-top = Scroll transcript to top
tui-key-scroll-bottom = Scroll transcript to bottom
tui-key-cancel = Cancel / close layer / unfollow; twice stops the turn
tui-key-submit = Submit prompt / open panel
tui-key-newline = Insert newline into prompt
tui-key-clear-input = Clear input prompt
tui-key-delete-word-forward = Delete word forward
tui-key-delete-word-back = Delete word backward
tui-key-stop-agent = Stop running agent
tui-key-kill-task = Kill background task
tui-key-cycle-mode = Cycle permission mode
tui-key-copy-selection = Copy selected text
tui-key-select-agent-main = Select agent 1 (main)
tui-key-select-agent-n = Select agent { $n }
tui-key-select-session-n = Select session slot { $n }
tui-key-submit-now = Submit immediately (run turn in background)
tui-key-remove-queued = Remove last queued prompt
tui-key-clear-queue = Clear prompt queue
tui-key-paste-image = Paste image from clipboard
tui-key-paste-clipboard = Paste from clipboard (image or text)
tui-key-rail-overlay = Show plan and agents
tui-key-toggle-zdr = Toggle ZDR mode
tui-key-toggle-lock = Toggle the notice lock (hold notifications)
tui-key-menu = Open the search
tui-key-help = Open help menu
tui-key-model-picker = Open the model picker
tui-key-model-picker-favorite = Model picker: mark model as favorite
tui-key-model-picker-zdr = Model picker: mark model ZDR-capable
tui-key-model-picker-refresh = Model picker: force-refresh the catalog
tui-key-model-picker-kind = Model picker: cycle the capability filter
tui-key-model-picker-account = Model picker: switch the provider's account
tui-key-model-picker-logout = Model picker: sign the provider out
tui-key-model-picker-compaction = Model picker: use the model for compaction
tui-key-expand-output = Expand/collapse the latest tool output
tui-key-move-word-left = Move cursor one word left
tui-key-move-word-right = Move cursor one word right
tui-key-move-start = Move cursor to input start
tui-key-move-end = Move cursor to input end
tui-key-delete-line = Delete current input line
tui-key-history-search = Search prompt history

## Slash command notices

tui-cmd-unknown-theme = Unknown theme '{ $name }'. Run /theme to pick one.
tui-cmd-theme-set = Theme set to { $name }

## Tool-call cells

tui-toolcell-timed-out = Timed out
tui-toolcell-exited-code = Exited with code { $code }
tui-toolcell-output-truncated = [output truncated]
tui-toolcell-running = running
tui-toolcell-denied = denied
tui-toolcell-explore = explore
tui-toolcell-more-calls = { $count ->
    [one] { $count } more call
   *[other] { $count } more calls
}
tui-toolcell-outcome-lines = { $count ->
    [one] { $count }{ $plus } line
   *[other] { $count }{ $plus } lines
}
tui-toolcell-outcome-matches = { $count ->
    [one] { $count }{ $plus } match
   *[other] { $count }{ $plus } matches
}
tui-toolcell-outcome-files = { $count ->
    [one] { $count }{ $plus } file
   *[other] { $count }{ $plus } files
}
tui-toolcell-outcome-entries = { $count ->
    [one] { $count }{ $plus } entry
   *[other] { $count }{ $plus } entries
}
tui-toolcell-outcome-rows = { $count ->
    [one] { $count }{ $plus } row
   *[other] { $count }{ $plus } rows
}
tui-toolcell-stream-cap = { $dropped } characters above the { $cap }-character streaming cap
tui-toolcell-earlier-output-cut = [earlier output cut]
tui-toolcell-task-running = task { $id } running
tui-toolcell-task-killed = task { $id } killed
tui-toolcell-task-timed-out = task { $id } timed out
tui-toolcell-task-exit = task { $id } exit { $code }
tui-toolcell-task-done = task { $id } done
tui-toolcell-task-failed = task { $id } failed

## Transcript cells

tui-cells-bg-task = Background
tui-cells-bg-agent = Agent
tui-cells-bg-done = done { $duration }
tui-cells-bg-failed = failed { $duration }
tui-cells-bg-killed = killed { $duration }
tui-cells-bg-exit = exit { $code }
tui-cells-reasoning-more = { $count ->
    [one] +{ $count } line
   *[other] +{ $count } lines
}
tui-cells-permission = permission:
tui-cells-permission-keys = y allow · a session · n deny · e explain
tui-cells-risk = risk: { $level }
tui-cells-risk-safe = safe
tui-cells-risk-low = low
tui-cells-risk-confirm = confirm
tui-cells-risk-catastrophic = catastrophic
tui-cells-explain-requested = explain requested…
tui-cells-explain-label = explain
tui-cells-explain-none = none
tui-cells-explain-low = low
tui-cells-explain-medium = medium
tui-cells-explain-high = high
tui-cells-explain-catastrophic = catastrophic
tui-cells-explain-more = { $count ->
    [one] { $count } more line
   *[other] { $count } more lines
}
tui-cells-question-waiting = waiting for your answer
tui-cells-question-dismissed = dismissed
tui-cells-question-recommended = (recommended)
tui-cells-output-truncated = output truncated

## Agent messages

tui-agent-msg-asks = asks:
tui-agent-msg-waiting = waiting for an answer
tui-agent-msg-unanswered = no answer: proceeding on its own judgment
tui-agent-msg-failed = no answer: the orchestrator's turn failed
tui-agent-msg-cancelled = cancelled
tui-agent-msg-answer = answer:

## Phrases of the day

tui-phrase-0 = eat the dots, dodge the ghosts
tui-phrase-1 = waka waka, ship it
tui-phrase-2 = one more turn and it compiles
tui-phrase-3 = the ghosts are just tests you skipped
tui-phrase-4 = power pellet: cargo clippy
tui-phrase-5 = no unwrap survives contact with prod
tui-phrase-6 = a warning today is a panic tomorrow
tui-phrase-7 = small diffs, big sleep
tui-phrase-8 = measure first, then optimise
tui-phrase-9 = the maze always has an exit
tui-phrase-10 = borrow, don't clone
tui-phrase-11 = idle means idle: no timers
tui-phrase-12 = read the error, it is telling you
tui-phrase-13 = fast is a feature
tui-phrase-14 = delete more than you add
tui-phrase-15 = every cache needs an owner
tui-phrase-16 = green tests, quiet mind
tui-phrase-17 = the bug is in the last place you looked
tui-phrase-18 = name it well and it explains itself
tui-phrase-19 = ship the boring version first
tui-phrase-20 = context is expensive, spend it wisely
tui-phrase-21 = a hack today is ten patches tomorrow
tui-phrase-22 = the terminal is the best UI
tui-phrase-23 = keep the maze tidy

## Analyze overlay

tui-analyze-title = analyze
tui-analyze-hint = ↑/↓ scroll · esc close
tui-analyze-spend-title = Token spend
tui-analyze-spend-caveat = est. chars/4, not a tokenizer; only the reply is a provider count
tui-analyze-provider-reported = provider reported
tui-analyze-provider-counts = in { $input } · out { $output } · cache read { $cache }
tui-analyze-no-requests = no requests recorded yet
tui-analyze-cat-instructions = instructions
tui-analyze-cat-tool-defs = tool defs
tui-analyze-cat-history = history
tui-analyze-cat-tool-results = tool results
tui-analyze-cat-reply = reply
tui-analyze-total = total
tui-analyze-over-requests = { $count ->
    [one] over { $count } request
   *[other] over { $count } requests
}
tui-analyze-tools-title = Tool results by tool
tui-analyze-no-tools = no tool results yet
tui-analyze-tool-calls = { $count ->
    [one] { $count } call
   *[other] { $count } calls
}
tui-analyze-more-tools = { $count ->
    [one] { $count } more tool row further down
   *[other] { $count } more tool rows further down
}
tui-analyze-tools-total = { $count ->
    [one] { $tokens } total across { $count } tool name
   *[other] { $tokens } total across { $count } tool names
}
tui-analyze-latency-title = Latency per request
tui-analyze-latency-note = log2 histogram, the same quantiles pled stats prints
tui-analyze-no-latency = no completed requests yet
tui-analyze-latency-ttft = first token
tui-analyze-latency-total = total
tui-analyze-quality-title = Context quality
tui-analyze-no-checkpoints = no checkpoints run yet
tui-analyze-checkpoints = { $count ->
    [one] { $count } checkpoint
   *[other] { $count } checkpoints
}
tui-analyze-passed = { $count } passed
tui-analyze-ignored-wrong = { $ignored } ignored · { $wrong } wrong
tui-analyze-lost-compaction = { $count } lost to compaction
tui-analyze-unscored = score: not scored, every checkpoint left the context first
tui-analyze-score-label = score
tui-analyze-score-detail = ({ $passed } correct of { $asked } asked, −2 ignored, −1 wrong)
tui-analyze-coverage-title = Coverage
tui-analyze-coverage-detailed = { $seen ->
    [one] { $detailed } of { $seen } request detailed
   *[other] { $detailed } of { $seen } requests detailed
}
tui-analyze-coverage-dropped = { $dropped } older dropped at the { $cap } cap
tui-analyze-coverage-totals = session totals above still cover every request
tui-analyze-coverage-all = { $count ->
    [one] all { $count } request detailed
   *[other] all { $count } requests detailed
}
tui-analyze-coverage-folded = { $count ->
    [one] { $count } tool call folded into one row at the { $cap }-name cap
   *[other] { $count } tool calls folded into one row at the { $cap }-name cap
}

## Model palette

tui-models-role-session = this session
tui-models-role-default = default
tui-models-role-compaction = compaction
tui-models-role-title = title
tui-models-role-explain = explain
tui-models-role-planner = planner
tui-models-role-implementer = implementer
tui-models-role-session-purpose = the model this session talks to
tui-models-role-default-purpose = new sessions start on it
tui-models-role-compaction-purpose = summarizes the context
tui-models-role-title-purpose = names sessions
tui-models-role-explain-purpose = explains permission prompts
tui-models-role-planner-purpose = fusion: plans the change
tui-models-role-implementer-purpose = fusion: writes the code
tui-models-role-session-unset = no session
tui-models-role-default-unset = the provider's default
tui-models-role-fallback-unset = the session model
tui-models-role-fusion-unset = fusion off (set ui.fusion)
tui-models-fusion-unset-notice = fusion is off: set both halves in /settings (ui.fusion)
tui-models-fusion-off = fusion is off
tui-models-zdr-unmark-active = can't unmark the active route while ZDR is on
tui-models-role-cleared = { $role } uses { $fallback } again
tui-models-scope-roles = Roles
tui-models-scope-all = All models
tui-models-scope-favourites = Favourites
tui-models-title = Models
tui-models-title-pick-zdr = pick a ZDR-capable model
tui-models-title-zdr-only = ZDR only
tui-models-cap-reasoning = reasoning
tui-models-cap-vision = vision
tui-models-assigning = Assigning { $role }{ $sep }{ $enter } assigns, { $esc } cancels
tui-models-count = { $count ->
    [one] { $count } model
   *[other] { $count } models
}
tui-models-scope-roles-desc = Roles{ $sep }what each model slot holds{ $sep }{ $enter } picks a model for one
tui-models-needs-signin = needs a sign-in
tui-models-kind-label = Kind:
tui-models-kind-all = all
tui-models-kind-chat = chat
tui-models-kind-image = image
tui-models-kind-embedding = embedding
tui-models-kind-rerank = rerank
tui-models-kind-video = video
tui-models-kind-other = other
tui-models-kind-tts = tts
tui-models-kind-stt = stt
tui-models-search-placeholder = type to search
tui-models-more-plain = more
tui-models-more-count = { $count } more
tui-models-provider-needs-signin = { $name } needs a sign-in
tui-models-action-signin = sign in
tui-models-catalog-count = { $count ->
    [one] { $count } model in its catalog:
   *[other] { $count } models in its catalog:
}
tui-models-load-failed = could not load the model list
tui-models-retry = F5 to retry
tui-models-loading = loading
tui-models-no-matches = no matches
tui-models-widen-search = backspace to widen the search
tui-models-no-favourites = no favourites yet{ $sep }{ $key } marks one
tui-models-nothing-filtered = nothing listed under these filters
tui-models-auth-api-key = api key
tui-models-auth-local = local
tui-models-auth-signin = sign-in
tui-models-context-overflow = context > { $window }
tui-models-role-hint-session = the session switches at once; the thinking level comes along
tui-models-role-hint-fusion = both halves live in ui.fusion; clearing one turns fusion off
tui-models-role-hint-config = written to the config file, like /settings does
tui-models-chip-current = current
tui-models-chip-favourite = favourite
tui-models-chip-trains = trains on data
tui-models-chip-limited-regions = limited regions
tui-models-chip-recent = recently used
tui-models-chip-thinking = thinking { $levels }
tui-models-hint-assigning = { $enter } assign { $role }{ $sep }{ $ud } models{ $sep }{ $left } providers{ $sep }type to search{ $sep }{ $kind } kind{ $sep }{ $esc } cancel
tui-models-hint-locked = { $enter } sign in{ $sep }{ $ud } providers{ $sep }type to search{ $sep }{ $esc } close
tui-models-hint-sidebar = { $ud } providers{ $sep }{ $right } models{ $sep }type to search{ $sep }{ $kind } kind{ $sep }F5 refresh{ $sep }{ $esc } close
tui-models-hint-roles = { $enter } pick a model{ $sep }{ $backspace } clear{ $sep }{ $ud } roles{ $sep }{ $left } providers{ $sep }{ $esc } close
tui-models-hint-list = { $enter } use or assign{ $sep }{ $ud } models{ $sep }{ $left } providers{ $sep }type to search{ $sep }{ $kind } kind{ $sep }F5 refresh{ $sep }{ $esc } close
tui-models-confirm-logout = { $key } again to sign out { $provider }
tui-models-chord-favourite = favourite
tui-models-chord-capabilities = reasoning/vision
tui-models-chord-compaction = compaction
tui-models-chord-account = account
tui-models-chord-logout = sign out
tui-models-chord-refresh = refresh
tui-models-strip-use-for = use for
tui-models-strip-hints = { $lr } choose{ $sep }{ $ud } row{ $sep }{ $enter } apply{ $sep }{ $esc } keep
tui-models-strip-thinking = thinking
tui-models-strip-not-adjustable = not adjustable
tui-models-strip-session-only = set for this session only
tui-models-fusion-hints = { $lr } model{ $sep }{ $ud } half{ $sep }{ $enter } apply{ $sep }{ $esc } keep
tui-models-fusion-hints-off = { $lr } model{ $sep }{ $ud } half{ $sep }{ $enter } apply{ $sep }{ $backspace } off{ $sep }{ $esc } keep
tui-models-fusion-not-a-role = fusion is a lead and a sidekick, not a model: it fills no role
tui-models-fact-ctx = { $size } ctx
tui-models-fact-out = { $size } out
tui-models-fact-cache = prompt cache
tui-models-fact-kind = { $kind } model

## Side panel

tui-panel-agent = agent
tui-panel-idle = idle
tui-panel-follow = FOLLOW
tui-panel-paused = paused
tui-panel-mcp-ready = ready
tui-panel-mcp-failed = failed
tui-panel-mcp-disabled = disabled
tui-panel-mcp-starting = starting
tui-panel-mcp-stopped = stopped
tui-panel-log-lines = { $count ->
    [one] { $count } log line
   *[other] { $count } log lines
}
tui-panel-file-new = new file
tui-panel-file-deleted = deleted
tui-panel-file-renamed = renamed
tui-panel-file-worktree = worktree
tui-panel-truncated = truncated
tui-panel-no-worktree-changes = no changes in the worktree
tui-panel-loading-diff = loading diff…
tui-panel-commit = commit
tui-panel-no-commit-changes = no changes in this commit
tui-panel-task = task

## Rail

tui-rail-plan = PLAN
tui-rail-agents = AGENTS
tui-rail-agents-compact = { $count ->
    [one] { $count } agent
   *[other] { $count } agents
}
tui-rail-agents-more = and { $count } more { $key }
tui-rail-agent-main = main
tui-rail-agent-active = active
tui-rail-session = SESSION
tui-rail-session-tokens = tokens
tui-rail-session-cost = cost
tui-rail-session-time = time
tui-rail-session-model = model
tui-rail-session-tokens-val = { $in_tok } in{ $sep }{ $out_tok } out
tui-rail-session-cost-warm = { $cost }{ $sep }{ $count } warm
tui-rail-background = BACKGROUND
tui-rail-and-more = and { $count } more
tui-rail-schedule = SCHEDULE
tui-rail-schedule-paused = paused
tui-rail-schedule-watching = watching
tui-rail-schedule-at-time = at { $time }
tui-rail-task-ok = ok
tui-rail-task-err = { $count } err
tui-rail-task-failed = failed
tui-rail-task-killed = killed

## Paste & clipboard

tui-paste-cannot-image = Cannot paste image
tui-paste-close-overlay = Close the open overlay before pasting images
tui-paste-clipboard-empty = Clipboard is empty
tui-paste-truncated = Pasted text truncated to { $limit } bytes
tui-paste-original-size = Original was { $size } bytes
tui-paste-not-added = Paste not added
tui-paste-prompt-full = The prompt already holds as much pasted text as it can send
tui-paste-no-image = No image found in clipboard
tui-paste-helper-missing = Clipboard helper missing
tui-paste-image-too-large = Pasted image is too large
tui-paste-image-max-size = Maximum image size is { $limit } bytes
tui-paste-image-pasted = Image pasted as { $token }
tui-paste-image-hint = Sent as an image attachment with the prompt; remove the token to discard.
tui-paste-image-save-failed = Failed to save pasted image
tui-clipboard-remote-hint = Copied via OSC52. In tmux run: set -g set-clipboard on. Over ssh your terminal must allow OSC52.
tui-clipboard-helper-linux = No clipboard helper found. Install wl-paste (wl-clipboard) for Wayland or xclip for X11 to paste images.
tui-clipboard-helper-macos = No clipboard helper found. Install pngpaste (brew install pngpaste) to paste images.
tui-clipboard-helper-unsupported = Pasting images is not supported on this platform.
tui-clipboard-image-too-large = image size { $size } bytes exceeds 20 MiB limit
tui-clipboard-storage-cap = { $files ->
    [one] pasted image storage cap reached ({ $files } file, { $bytes } bytes; submitted images are retained)
   *[other] pasted image storage cap reached ({ $files } files, { $bytes } bytes; submitted images are retained)
}

## State notices & login progress

tui-login-starting = starting
tui-login-finish-browser = finish in the browser
tui-login-open-url = open the URL from the notice
tui-login-waiting = waiting for authorization
tui-login-exchanging = exchanging the code
tui-copy-disable-autocopy = disable autocopy in /config
tui-copy-done = { $count ->
    [one] copied { $count } char
   *[other] copied { $count } chars
}
tui-toast-remote-clipboard-title = remote clipboard
tui-toast-font-unsupported = font: this terminal has no { $items } control
tui-toast-editor-error-title = Editor error
tui-toast-theme-created-title = Theme '{ $name }' created
tui-toast-theme-created-detail = Edit { $path }
tui-toast-theme-create-failed-title = Failed to create theme
tui-toast-config-failed-title = Failed to update config
tui-toast-images-downgraded-title = Inline images: { $protocol } does not pass through tmux/screen/zellij
tui-toast-images-downgraded-detail = Drawing half blocks instead
tui-panel-banner-main-chat = esc for the main chat
tui-header-byline = made by tridtsat
