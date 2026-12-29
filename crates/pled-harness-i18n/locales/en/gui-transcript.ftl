## GUI transcript: messages, tool cards, markdown, diffs. Keys start with `transcript-`.

## Timeline cells and turns
transcript-turn = Turn { $number }
transcript-turn-age = Turn { $number } · { $age }
transcript-notice-hide-details = Hide details
transcript-notice-show-details = Show details
transcript-notice-choose-model = Choose a model
transcript-history-loading = Loading earlier messages…
transcript-history-load = Load earlier messages
transcript-new-output = New output
transcript-find-placeholder = Find in conversation…
transcript-find-no-match = no match

## Relative timestamps and compact durations
transcript-time-just-now = just now
transcript-time-seconds-ago = { $count }s ago
transcript-time-minutes-ago = { $count }m ago
transcript-time-hours-ago = { $count }h ago
transcript-time-days-ago = { $count }d ago

transcript-duration-under-ms = <1ms
transcript-duration-ms = { $ms }ms
transcript-duration-s = { $secs }s
transcript-duration-s-frac = { $whole }.{ $frac }s
transcript-duration-m = { $mins }m
transcript-duration-m-s = { $mins }m { $secs }s
transcript-duration-h = { $hours }h
transcript-duration-h-m = { $hours }h { $mins }m

## Thinking and working indicators
transcript-phase-thinking = Thinking…
transcript-phase-responding = Responding…
transcript-thinking-live = Thinking
transcript-thinking-thought-for = Thought for { $duration }
transcript-thinking-thought = Thought
transcript-working-tokens = ↓ { $tokens } tokens
transcript-working-effort = { $effort } effort
transcript-working-waiting-approval = Waiting for approval
transcript-working-waiting-task = Waiting for background task: { $label }
transcript-working-waiting-tasks = Waiting for { $count } background tasks

## Subagents and questions
transcript-agent-to-subagent = To subagent { $name }
transcript-agent-question = Subagent { $name } asked
transcript-agent-replied = Replied: { $text }
transcript-agent-unanswered = Unanswered
transcript-agent-delivery-failed = Delivery failed
transcript-agent-cancelled = Cancelled
transcript-question-dismissed = Dismissed
transcript-question-answered = Answered
transcript-question-waiting = waiting for answer…

## Tool rows and exploration groups
transcript-tool-title-read = Read
transcript-tool-title-search = Search
transcript-tool-title-symbols = Symbols
transcript-tool-title-list = List
transcript-tool-title-create = Create
transcript-tool-title-edit = Edit
transcript-tool-title-web-search = Web search
transcript-tool-title-web-fetch = Web fetch
transcript-tool-title-web = Web
transcript-tool-title-subagent = Subagent
transcript-tool-title-ask-parent = Ask parent

transcript-group-title = Explored
transcript-group-searches = { $count ->
    [one] { $count } search
   *[other] { $count } searches
}
transcript-group-reads = { $count ->
    [one] { $count } read
   *[other] { $count } reads
}
transcript-group-lists = { $count ->
    [one] { $count } list
   *[other] { $count } lists
}
transcript-group-omitted = … { $count } more exploration calls omitted

transcript-tool-binary-file = binary file
transcript-tool-chip-background = background
transcript-tool-chip-denied = denied
transcript-tool-output-capped = Showing { $shown } of { $total } lines (capped at { $max_lines } lines / { $max_kb } KB)
transcript-tool-output-truncated-daemon = Output truncated by daemon
transcript-tool-output-show-all = Show full output
transcript-tool-running = Running…
transcript-tool-output-title = Output
transcript-tool-exit-label = exit
transcript-tool-cwd = cwd { $path }
transcript-tool-view-structured = Structured
transcript-tool-view-raw = Raw
transcript-tool-open-file = Open
transcript-tool-images-more = +{ $count } more
transcript-chip-truncated = truncated

## Background tasks
transcript-task-id = task { $id }
transcript-task-running = running
transcript-task-killed = killed
transcript-task-timed-out = timed out
transcript-task-exit = exit { $code }
transcript-task-done = done
transcript-task-failed = failed
transcript-task-open-log = Open log
transcript-task-live-headline = Running in background as { $task }. Result arrives as an event when complete.
transcript-task-ended-headline = Ran in background as { $task }: { $outcome }.
transcript-task-output-loading = Loading output…
transcript-task-output-empty = No output.
transcript-task-output-unavailable = Output is no longer available.
transcript-task-output-cut = Last lines of the output; Open log for the rest.

## Structured command outputs: diagnostics, git, tests
transcript-diagnostics-checked-crates = { $count ->
    [one] checked { $count } crate
   *[other] checked { $count } crates
}
transcript-diagnostics-errors = { $count ->
    [one] { $count } error
   *[other] { $count } errors
}
transcript-diagnostics-warnings = { $count ->
    [one] { $count } warning
   *[other] { $count } warnings
}
transcript-diagnostics-clean = clean
transcript-diagnostics-omitted = … { $count } more diagnostics omitted (output cap)
transcript-diagnostics-level-error = error
transcript-diagnostics-level-warning = warning
transcript-diagnostics-level-note = note
transcript-diagnostics-level-help = help
transcript-diagnostics-note = note: { $note }

transcript-git-ahead = { $count } ahead of { $upstream }
transcript-git-behind = { $count } behind { $upstream }
transcript-git-paths = { $count } paths
transcript-git-section-staged = Staged
transcript-git-section-unstaged = Not staged
transcript-git-section-untracked = Untracked
transcript-git-clean = Working tree clean
transcript-git-log-omitted = … { $count } more commits omitted (output cap)
transcript-git-log-truncated = … git log output truncated
transcript-git-binary-changed = binary file changed
transcript-git-diff-omitted = … { $count } more changed files omitted (output cap)
transcript-git-diff-truncated = … git diff output truncated

transcript-tests-passed = { $count } passed
transcript-tests-failed = { $count } failed
transcript-tests-ignored = { $count } ignored
transcript-tests-groups-omitted = … { $count } more test groups omitted (output cap)
transcript-tests-expected = expected
transcript-tests-received = received
transcript-tests-group-counts = { $failed } failed · { $passed } passed

## Images, lightbox, links, and web previews
transcript-image-default-name = image { $number }
transcript-image-loading = loading…
transcript-lightbox-unavailable = Preview unavailable
transcript-lightbox-esc-closes = Esc closes

transcript-link-open = Open
transcript-link-preview = Preview
transcript-link-on-host = on the host
transcript-preview-shooting = Taking a screenshot…
transcript-preview-open-browser = Open { $url } in the browser
transcript-preview-failed = Preview failed: { $error }
transcript-preview-decode-failed = the screenshot could not be decoded
transcript-preview-blocked-not-web = only web pages and HTML files have a preview
transcript-preview-blocked-remote-file = the file is on the host; this computer's browser cannot open it
transcript-preview-blocked-remote-loopback = this address is the host's own; it cannot be reached from this computer
transcript-preview-error-no-browser = no browser found for a preview: install Chromium, Chrome, Brave, Edge or Firefox
transcript-preview-error-timeout = the browser did not finish within { $secs } s
transcript-preview-error-no-screenshot = the browser wrote no screenshot

transcript-file-dir-items = { $count ->
    [one] { $count } item
   *[other] { $count } items
}
transcript-file-dir-items-capped = { $count }+ items

## Markdown, code blocks, diffs, and widgets
transcript-code-plain-text = text
transcript-code-copy = Copy
transcript-code-copied = Copied
transcript-diff-title = Diff
transcript-diff-mode-unified = Unified
transcript-diff-mode-split = Split
transcript-diff-hidden-lines = { $count ->
    [one] { $count } line
   *[other] { $count } lines
}

transcript-effort-off = Off
transcript-effort-minimal = Minimal
transcript-effort-low = Low
transcript-effort-medium = Medium
transcript-effort-high = High
transcript-effort-xhigh = xHigh
transcript-effort-max = Max

transcript-error-unknown = Unknown error
transcript-error-hide-details = Hide details ▾
transcript-error-show-details = Details ▸

## Formatting and slash command descriptions
transcript-select-model = Select model
transcript-slash-model = Switch the model for this session
transcript-slash-effort = Set reasoning effort
transcript-slash-mode = Build, Auto, Plan or Bypass
transcript-slash-theme = Switch dark or light theme
transcript-slash-compact = Summarise older turns now
transcript-slash-prune = Drop stale context chunks now
transcript-slash-undo = Restore files from before the last turn
transcript-slash-review = Review changes and checkpoints
transcript-slash-context = Open the context view
transcript-slash-sessions = Switch session
transcript-slash-new = New session in this project
transcript-slash-export = Write the transcript to a Markdown file
transcript-slash-import = Import MCP servers and skills from other agents
transcript-slash-settings = Open settings
transcript-slash-help = Keyboard shortcuts
transcript-slash-remote = Pair a phone for remote control
transcript-slash-bug = Report a bug anonymously with privacy check
transcript-slash-feedback = Send an anonymous suggestion or improvement
transcript-slash-clear = Clear the conversation history
transcript-slash-login = Sign in to a model provider
transcript-slash-mcp = Configure MCP servers
transcript-slash-plugins = Manage plugins
transcript-slash-init = Write an AGENTS.md for this repository
transcript-slash-quit = Close the client

## Branching and media generation
transcript-branch-from-here = Branch from here
transcript-branch-before-edit = Branch before & edit
transcript-tool-title-generate-image = Generate image
transcript-tool-title-generate-video = Generate video
transcript-media-generating-image = Generating image…
transcript-media-generating-video = Generating video…
transcript-media-revised-prompt = Revised prompt: { $prompt }
