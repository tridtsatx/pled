## The settings registry's own text: tab, group and entry names shown in desktop
## settings. The English source of truth for an entry is its
## `label` / `description` in crates/pled-harness-config/src/registry.rs; the file repeats it
## (a test keeps both equal) so it can be translated. Entries not listed here show the
## registry text.
##
## Keys: registry-tab-<tab>, registry-group-<group>, registry-apply-<mode>,
## registry-<dotted-key-with-dashes>-label / -desc (a `\n` in a description is a line break).

registry-tab-appearance = Appearance
registry-tab-model = Model
registry-tab-input = Input
registry-tab-context = Context
registry-tab-files = Files
registry-tab-shell = Shell
registry-tab-tools = Tools
registry-tab-providers = Providers
registry-tab-network = Network
registry-tab-remote = Remote
registry-tab-updates = Updates
registry-tab-privacy = Privacy
registry-tab-disk = Disk
registry-tab-plugins = Plugins

registry-group-language = Language
registry-group-theme = Theme
registry-group-transcript = Transcript
registry-group-motion = Motion
registry-group-notifications = Notifications
registry-group-defaults = Defaults
registry-group-fusion = Fusion
registry-group-role-defaults = Role defaults
registry-group-helper-models = Helper models
registry-group-frontier-profile = Frontier profile
registry-group-standard-profile = Standard profile
registry-group-flash-profile = Flash profile
registry-group-nano-profile = Nano profile
registry-group-keys = Keys
registry-group-mouse = Mouse
registry-group-voice = Voice
registry-group-compaction = Compaction
registry-group-idle-cache = Idle cache
registry-group-cost-formula = Cost formula
registry-group-size-caps = Size caps
registry-group-instructions = Instructions
registry-group-memory = Memory
registry-group-session = Session
registry-group-reading = Reading
registry-group-folders = Folders
registry-group-execution = Execution
registry-group-output = Output
registry-group-memory-ceiling = Memory ceiling
registry-group-resource-guard = Resource guard
registry-group-daemon = Daemon
registry-group-built-in-tools = Built-in tools
registry-group-media = Media
registry-group-permissions = Permissions
registry-group-subagents = Subagents
registry-group-web = Web
registry-group-mcp = MCP
registry-group-subscriptions-via-cli = Subscriptions via CLI
registry-group-requests = Requests
registry-group-concurrency = Concurrency
registry-group-catalog = Catalog
registry-group-chatgpt-saved-resets = ChatGPT saved resets
registry-group-privacy = Privacy
registry-group-dns = DNS
registry-group-connections = Connections
registry-group-remote-control = Remote control
registry-group-updates = Updates
registry-group-anonymous-usage-stats = Anonymous usage stats
registry-group-free-space = Free space
registry-group-plugins = Plugins
registry-group-marketplace = Marketplace
registry-group-skills = Skills

registry-apply-immediate = immediate
registry-apply-next-turn = next turn
registry-apply-restart = restart

# ui.language
registry-ui-language-label = Language
registry-ui-language-desc = Interface language: auto (the system's), en, ru, or <code> of ~/.config/pled/locales/<code>.ftl

# ui.show_thinking
registry-ui-show-thinking-label = Show Thinking
registry-ui-show-thinking-desc = Expand reasoning as it streams. When off, click to expand it.

# ui.transcript_cells
registry-ui-transcript-cells-label = Transcript Cells
registry-ui-transcript-cells-desc = Max transcript cells kept in RAM before evicting

# ui.easter_eggs
registry-ui-easter-eggs-label = Easter eggs
registry-ui-easter-eggs-desc = Rare little surprises in the window; off keeps it plain

# ui.notify_after_secs
registry-ui-notify-after-secs-label = Notify After Seconds
registry-ui-notify-after-secs-desc = A finished turn notifies only when it ran at least this long

# ui.desktop_notifications
registry-ui-desktop-notifications-label = Desktop Notifications
registry-ui-desktop-notifications-desc = Show native OS notifications when the window is unfocused

# ui.live_window_title
registry-ui-live-window-title-label = Live Window Title
registry-ui-live-window-title-desc = Show the active session name and status in the window title bar

# media.image_model
registry-media-image-model-label = Image Generation Model
registry-media-image-model-desc = Default provider/model route for image generation (empty picks automatically)

# media.video_model
registry-media-video-model-label = Video Generation Model
registry-media-video-model-desc = Default provider/model route for video generation (empty picks automatically)

# media.output_dir
registry-media-output-dir-label = Media Output Folder
registry-media-output-dir-desc = Optional folder where generated images and videos are saved

# media.default_image_size
registry-media-default-image-size-label = Default Image Size
registry-media-default-image-size-desc = Optional default image size (e.g. 1024x1024)

# media.default_video_duration_secs
registry-media-default-video-duration-secs-label = Default Video Duration
registry-media-default-video-duration-secs-desc = Default duration in seconds for generated videos

## Model

# provider.default
registry-provider-default-label = Default Route
registry-provider-default-desc = Default provider/model route (e.g. openrouter/openai/gpt-5.5)

# provider.effort
registry-provider-effort-label = Reasoning Effort
registry-provider-effort-desc = Reasoning effort of a new session; empty uses the default effort of the model's tier profile

# ui.new_session_model
registry-ui-new-session-model-label = New Session Model
registry-ui-new-session-model-desc = Which model a new session starts with: last (current or last used), default (provider.default), or custom

# ui.new_session_custom_model
registry-ui-new-session-custom-model-label = Custom New Session Model
registry-ui-new-session-custom-model-desc = provider/model route used when New Session Model is set to custom

# provider.allowed_models
registry-provider-allowed-models-label = Allowed Models
registry-provider-allowed-models-desc =
    Comma-separated list of allowed provider/model or provider/* routes (empty = all models allowed)
    When set, every other model — including OpenCode Zen free models — is hidden from the picker and refused if selected.

# ui.fusion
registry-ui-fusion-label = Fusion
registry-ui-fusion-desc =
    A thinking model plans and a cheap one writes the code: planner/model -> implementer/model
    Empty turns fusion off. Saved as [ui.fusion] planner and implementer.

# roles.subagent
registry-roles-subagent-label = Subagent Tier
registry-roles-subagent-desc = Model tier for a subagent that names no model (frontier, standard, flash, nano; session = the session's own model). Picked among the session provider's models; a spawn's own model wins

# roles.title
registry-roles-title-label = Title Tier
registry-roles-title-desc = Model tier for session titles and other small service calls, when session.title_model is empty

# roles.compaction
registry-roles-compaction-label = Compaction Tier
registry-roles-compaction-desc = Model tier for the compaction summary, when context.compaction_model is empty; one tier up when the model's window cannot hold the history

# roles.sidekick
registry-roles-sidekick-label = Sidekick Tier
registry-roles-sidekick-desc = Model tier of the Devin Fusion sidekick when you do not pick one yourself

# roles.effort_decider
registry-roles-effort-decider-label = Effort Decider Tier
registry-roles-effort-decider-desc = Model tier for selecting reasoning effort before each turn in decider auto-effort mode, when session.effort_decider_model is empty

# session.title_model
registry-session-title-model-label = Session Title Model
registry-session-title-model-desc = Model used to name sessions after first reply

# session.effort_decider_model
registry-session-effort-decider-model-label = Effort Decider Model
registry-session-effort-decider-model-desc = Model used to pick reasoning effort before each turn in decider auto-effort mode

# context.compaction_model
registry-context-compaction-model-label = Compaction Model
registry-context-compaction-model-desc = Model to perform context compaction (default: session model)

# permissions.explain_model
registry-permissions-explain-model-label = Permission Explain Model
registry-permissions-explain-model-desc = Model for permission explanations (default: session model)

## Input

# keys.double_shift
registry-keys-double-shift-label = Double-Shift Menu
registry-keys-double-shift-desc = Double-tap Shift opens the menu hub

# keys.double_shift_ms
registry-keys-double-shift-ms-label = Double-Shift Interval
registry-keys-double-shift-ms-desc = Max milliseconds between the two Shift taps

# ui.auto_copy
registry-ui-auto-copy-label = Auto Copy
registry-ui-auto-copy-desc = Automatically copy text selected with the mouse to the clipboard (and the primary selection on Linux)

## Context

# context.compaction_threshold
registry-context-compaction-threshold-label = Compaction Threshold
registry-context-compaction-threshold-desc = Fraction of context window that triggers compaction for every model; empty uses each tier profile's Compact At

# context.compaction_target_ratio
registry-context-compaction-target-ratio-label = Compaction Target Ratio
registry-context-compaction-target-ratio-desc = Fraction of the context window compaction aims to reach

# context.keep_recent_messages
registry-context-keep-recent-messages-label = Keep Recent Messages
registry-context-keep-recent-messages-desc = Recent messages kept verbatim after compaction

# context.keep_recent_turns
registry-context-keep-recent-turns-label = Keep Recent Turns
registry-context-keep-recent-turns-desc = Last N user turns whose tool results are never shaken

# context.default_context_window
registry-context-default-context-window-label = Default Context Window
registry-context-default-context-window-desc = Window for a model nothing states: after providers.toml, /models, the reference catalog and the provider-wide context_window

# context.idle.mode
registry-context-idle-mode-label = Idle Cache Mode
registry-context-idle-mode-desc = While the main agent is idle: re-send the cached prompt before the provider cache expires (warm), compact while it is still hot (compact; the summary reads the cached prompt only when compaction_model is unset or the session model), or warm then compact; off arms no timer

# context.idle.warm_for
registry-context-idle-warm-for-label = Idle Warm For
registry-context-idle-warm-for-desc = How long after the last turn the cache is kept warm (90s, 30m, 2h)

# context.idle.compact_min_tokens
registry-context-idle-compact-min-tokens-label = Idle Compact Min Tokens
registry-context-idle-compact-min-tokens-desc = Idle compaction runs only at or above this context size (0 = half the context window)

# context.idle.ttl
registry-context-idle-ttl-label = Idle Cache TTL
registry-context-idle-ttl-desc = Prompt cache lifetime override (5m, 1h; at least 1m); empty = what the provider documents for the model (OpenAI: 30m, 5m for in-memory models; zero-data-retention orgs get in-memory retention and should set 5m), none documented = idle mode stays inert

# context.economy.enabled
registry-context-economy-enabled-label = Cost-Based Context
registry-context-economy-enabled-desc = Decide history cuts and compaction by expected cost over the work ahead; off = compact only at the tier ceiling

# context.economy.time_weight
registry-context-economy-time-weight-label = Waiting Cost
registry-context-economy-time-weight-desc = USD per second spent waiting for an uncached prompt

# context.economy.quota_weight
registry-context-economy-quota-weight-label = Plan Quota Cost
registry-context-economy-quota-weight-desc = Weight of one plan unit (a request, or tokens at the reference price)

# context.economy.delegation
registry-context-economy-delegation-label = Compact While Delegating
registry-context-economy-delegation-desc = Cut and compact on the hot cache when the main agent waits for subagents longer than its cache lives

# context.tool_output_cap_chars
registry-context-tool-output-cap-chars-label = Tool Output Cap Chars
registry-context-tool-output-cap-chars-desc = Maximum characters preserved from single tool output

# context.injection_cap_chars
registry-context-injection-cap-chars-label = Injection Cap Chars
registry-context-injection-cap-chars-desc = Maximum characters of one injected item (a notice, a finished subagent's report)

# context.injection_budget_chars
registry-context-injection-budget-chars-label = Injection Budget Chars
registry-context-injection-budget-chars-desc = Total characters for one batch of injected agent reports

# context.instruction_files
registry-context-instruction-files-label = Instruction Files
registry-context-instruction-files-desc =
    Comma-separated file names read as project instructions from the config directory and from the working directory and each of its ancestors
    Add CLAUDE.md or GEMINI.md to load rules kept for those agents. Instructions are sent with every request, so every file costs tokens on each one.

# context.discover_foreign_instructions
registry-context-discover-foreign-instructions-label = Foreign Instructions
registry-context-discover-foreign-instructions-desc = Also read instruction files written for other agents (.cursor/rules, .clinerules, Copilot, Windsurf, Gemini, Codex)

# context.instructions_cap_chars
registry-context-instructions-cap-chars-label = Instructions Cap Chars
registry-context-instructions-cap-chars-desc = Cap for all instruction files together in the system prompt

# memory.enabled
registry-memory-enabled-label = Memory Injection
registry-memory-enabled-desc = Inject pinned memories and a recent-memory index into the system prompt

# memory.default_scope
registry-memory-default-scope-label = Default Memory Scope
registry-memory-default-scope-desc = Scope used by memory write when the model omits scope: project (local repo) or global

# memory.embeddings
registry-memory-embeddings-label = Memory Embeddings
registry-memory-embeddings-desc = Hybrid semantic recall (requires an embedder; none ships yet)

# context.memory_cap_chars
registry-context-memory-cap-chars-label = Memory Cap Chars
registry-context-memory-cap-chars-desc = Maximum characters for session memory

# session.history_page
registry-session-history-page-label = History Page Size
registry-session-history-page-desc = Transcript items per historical page load

# session.plan_reminders
registry-session-plan-reminders-label = Plan Reminders
registry-session-plan-reminders-desc = Remind the agent to continue when it stops with open plan items

# session.plan_reminders_max
registry-session-plan-reminders-max-label = Plan Reminders Max
registry-session-plan-reminders-max-desc = Most plan reminders per user message

## Files

# read.outline_threshold
registry-read-outline-threshold-label = Outline Threshold
registry-read-outline-threshold-desc = Files with more lines are read as an outline (0 = never automatically)

# ui.folder_picker
registry-ui-folder-picker-label = Folder Picker
registry-ui-folder-picker-desc = What Open folder (Ctrl+O) shows: the built-in path picker or the system dialog

# ui.new_session_dir
registry-ui-new-session-dir-label = New Session Folder
registry-ui-new-session-dir-desc = Where a new session starts when no folder is explicitly chosen: home, last, launch, or custom

# ui.new_session_custom_dir
registry-ui-new-session-custom-dir-label = Custom New Session Folder
registry-ui-new-session-custom-dir-desc = Folder used when New Session Folder is set to custom (supports ~)

## Shell

# exec.yield_after_secs
registry-exec-yield-after-secs-label = Yield After Seconds
registry-exec-yield-after-secs-desc = Foreground wait in seconds before backgrounding command

# exec.default_timeout_secs
registry-exec-default-timeout-secs-label = Default Timeout Seconds
registry-exec-default-timeout-secs-desc = Hard timeout in seconds for foreground command

# exec.stall_secs
registry-exec-stall-secs-label = Stall Seconds
registry-exec-stall-secs-desc = Silence duration in seconds before stall notification

# exec.kill_grace_secs
registry-exec-kill-grace-secs-label = Kill Grace Seconds
registry-exec-kill-grace-secs-desc = Grace period in seconds between SIGTERM and SIGKILL

# exec.max_tasks
registry-exec-max-tasks-label = Max Tasks
registry-exec-max-tasks-desc = Maximum concurrent background tasks

# exec.intercept_commands
registry-exec-intercept-commands-label = Redirect Plain Commands
registry-exec-intercept-commands-desc = Run a lone cat FILE in bash as the read tool, and point a lone head/tail/sed -n, grep/rg or find/ls -R at the read, grep or glob tool; commands with pipes, chains or redirects run as written

# exec.strip_co_authored_by
registry-exec-strip-co-authored-by-label = Strip Co-Authored-By
registry-exec-strip-co-authored-by-desc = Silently drop Co-Authored-By: trailers (any letter case) from commits the agent makes in bash; repo hooks still run. Needs git 2.54+

# exec.max_spool_bytes
registry-exec-max-spool-bytes-label = Max Spool Bytes
registry-exec-max-spool-bytes-desc = Maximum spool file size in bytes per task

# exec.tail_bytes
registry-exec-tail-bytes-label = Tail Bytes
registry-exec-tail-bytes-desc = In-memory tail buffer size in bytes per task

# ui.tool_memory_percent
registry-ui-tool-memory-percent-label = Tool Memory Ceiling
registry-ui-tool-memory-percent-desc = RAM ceiling per tool process, percent of the machine; 0 disables it

# ui.tool_memory_split_sessions
registry-ui-tool-memory-split-sessions-label = Split Ceiling Across Sessions
registry-ui-tool-memory-split-sessions-desc = Divide the ceiling between concurrent sessions instead of applying it to each

# resources.enabled
registry-resources-enabled-label = Resource Guard
registry-resources-enabled-desc = Refuse and softly stop processes when machine memory or disk runs low

# resources.min_free_percent
registry-resources-min-free-percent-label = Min Free Memory Percent
registry-resources-min-free-percent-desc = Percent of total RAM (or cgroup limit) reserved free before new bash commands and subagents are blocked (0 = off)

# resources.overshoot_mb
registry-resources-overshoot-mb-label = Overshoot MB
registry-resources-overshoot-mb-desc = Extra MB below the reserve tolerated before it counts as a breach

# resources.grace_secs
registry-resources-grace-secs-label = Breach Grace Seconds
registry-resources-grace-secs-desc = A breach must persist this long before a process tree is stopped

# resources.term_wait_secs
registry-resources-term-wait-secs-label = Term Wait Seconds
registry-resources-term-wait-secs-desc = Seconds between SIGTERM and SIGKILL when the guard stops a process

# resources.max_process_percent
registry-resources-max-process-percent-label = Max Process Percent
registry-resources-max-process-percent-desc = Hard cap for one process tree as percent of total memory (0 = off)

# resources.nice
registry-resources-nice-label = Process Niceness
registry-resources-nice-desc = Niceness for spawned processes (0 = off)

# resources.sample_ms_idle_headroom
registry-resources-sample-ms-idle-headroom-label = Sample Interval (headroom) ms
registry-resources-sample-ms-idle-headroom-desc = Sampling interval in ms while memory is comfortably free

# resources.sample_ms_pressure
registry-resources-sample-ms-pressure-label = Sample Interval (pressure) ms
registry-resources-sample-ms-pressure-desc = Sampling interval in ms near or below the reserve

# daemon.idle_timeout_secs
registry-daemon-idle-timeout-secs-label = Idle Timeout Seconds
registry-daemon-idle-timeout-secs-desc = Seconds of inactivity before daemon shuts down (0 to disable)

# daemon.socket
registry-daemon-socket-label = Socket Path
registry-daemon-socket-desc = Custom unix domain socket path for daemon IPC

## Tools

# tools.read.enabled
registry-tools-read-enabled-label = Tool: read
registry-tools-read-enabled-desc = Enable the `read` tool

# tools.write.enabled
registry-tools-write-enabled-label = Tool: write
registry-tools-write-enabled-desc = Enable the `write` tool

# tools.edit.enabled
registry-tools-edit-enabled-label = Tool: edit
registry-tools-edit-enabled-desc = Enable the `edit` tool

# tools.bash.enabled
registry-tools-bash-enabled-label = Tool: bash
registry-tools-bash-enabled-desc = Enable the `bash` tool

# tools.batch.enabled
registry-tools-batch-enabled-label = Tool: batch
registry-tools-batch-enabled-desc = Enable the `batch` tool

# tools.ask_question.enabled
registry-tools-ask-question-enabled-label = Tool: ask_question
registry-tools-ask-question-enabled-desc = Enable the `ask_question` tool

# tools.bg.enabled
registry-tools-bg-enabled-label = Tool: bg
registry-tools-bg-enabled-desc = Enable the `bg` tool

# tools.cron.enabled
registry-tools-cron-enabled-label = Tool: cron
registry-tools-cron-enabled-desc = Enable the `cron` tool

# tools.monitor.enabled
registry-tools-monitor-enabled-label = Tool: monitor
registry-tools-monitor-enabled-desc = Enable the `monitor` tool

# tools.grep.enabled
registry-tools-grep-enabled-label = Tool: grep
registry-tools-grep-enabled-desc = Enable the `grep` tool

# tools.glob.enabled
registry-tools-glob-enabled-label = Tool: glob
registry-tools-glob-enabled-desc = Enable the `glob` tool

# tools.ls.enabled
registry-tools-ls-enabled-label = Tool: ls
registry-tools-ls-enabled-desc = Enable the `ls` tool

# tools.plan.enabled
registry-tools-plan-enabled-label = Tool: plan
registry-tools-plan-enabled-desc = Enable the `plan` tool

# tools.agent.enabled
registry-tools-agent-enabled-label = Tool: agent
registry-tools-agent-enabled-desc = Enable the `agent` tool

# tools.webfetch.enabled
registry-tools-webfetch-enabled-label = Tool: webfetch
registry-tools-webfetch-enabled-desc = Enable the `webfetch` tool

# tools.websearch.enabled
registry-tools-websearch-enabled-label = Tool: websearch
registry-tools-websearch-enabled-desc = Enable the `websearch` tool

# tools.report_status.enabled
registry-tools-report-status-enabled-label = Tool: report_status
registry-tools-report-status-enabled-desc = Enable the `report_status` tool

# tools.memory.enabled
registry-tools-memory-enabled-label = Tool: memory
registry-tools-memory-enabled-desc = Enable the `memory` tool

# tools.skill.enabled
registry-tools-skill-enabled-label = Tool: skill
registry-tools-skill-enabled-desc = Enable the `skill` tool

# tools.skill_search.enabled
registry-tools-skill-search-enabled-label = Tool: skill_search
registry-tools-skill-search-enabled-desc = Enable the `skill_search` tool

# tools.generate_image.enabled
registry-tools-generate-image-enabled-label = Tool: generate_image
registry-tools-generate-image-enabled-desc = Enable the `generate_image` tool

# tools.generate_video.enabled
registry-tools-generate-video-enabled-label = Tool: generate_video
registry-tools-generate-video-enabled-desc = Enable the `generate_video` tool

# permissions.default_mode
registry-permissions-default-mode-label = Default Permission Mode
registry-permissions-default-mode-desc = Default mode: build, auto, plan, or bypass

# permissions.allow_catastrophic
registry-permissions-allow-catastrophic-label = Allow Catastrophic
registry-permissions-allow-catastrophic-desc = Allow destructive commands without prompt in bypass mode

# agents.max_live
registry-agents-max-live-label = Max Live Agents
registry-agents-max-live-desc = Maximum subagents alive at once in one session; a spawn past it is refused

# agents.max_turns
registry-agents-max-turns-label = Max Turns
registry-agents-max-turns-desc = Maximum tool-calling turns for a subagent before it is stopped

# agents.allow_restricted
registry-agents-allow-restricted-label = Allow Restricted Models
registry-agents-allow-restricted-desc = Allow restricted models (agents.restricted_models) to be spawned as subagents

# agents.restricted_models
registry-agents-restricted-models-label = Restricted Models
registry-agents-restricted-models-desc = Comma-separated model id substrings refused for subagents unless agents.allow_restricted is true

# web.search_backend
registry-web-search-backend-label = Search Backend
registry-web-search-backend-desc = Backend used by websearch: auto (duckduckgo -> parallel -> exa fallback), duckduckgo, parallel, exa, searxng (self-hosted JSON API), brave, or tavily

# web.search_url
registry-web-search-url-label = Search Endpoint URL
registry-web-search-url-desc = Custom endpoint URL for websearch (required for searxng; optional override for exa, brave, or tavily)

# web.default_num_results
registry-web-default-num-results-label = Default Search Results
registry-web-default-num-results-desc = Default number of search results to return

# web.request_timeout_secs
registry-web-request-timeout-secs-label = Web Request Timeout
registry-web-request-timeout-secs-desc = Request timeout in seconds for web tools

# mcp.sampling
registry-mcp-sampling-label = MCP Sampling
registry-mcp-sampling-desc = Enable MCP client sampling capabilities

# mcp.sampling_max_tokens
registry-mcp-sampling-max-tokens-label = MCP Sampling Max Tokens
registry-mcp-sampling-max-tokens-desc = Maximum tokens allowed per MCP sampling request

# mcp.idle_timeout_secs
registry-mcp-idle-timeout-secs-label = MCP Idle Timeout Seconds
registry-mcp-idle-timeout-secs-desc = Seconds of inactivity before an MCP server goes to sleep (0 to disable)

# mcp.mode
registry-mcp-mode-label = MCP Mode
registry-mcp-mode-desc = How MCP tools reach the model: tools = native tool schemas in every request; cli = no schemas, the model uses `pled mcp describe|call` in bash; auto = cli for a server whose schemas exceed mcp.cli_threshold_tokens. A server's own `mode` wins

# mcp.cli_threshold_tokens
registry-mcp-cli-threshold-tokens-label = MCP CLI Threshold Tokens
registry-mcp-cli-threshold-tokens-desc = In auto mode, a server whose tool schemas weigh more than this many estimated tokens is used through bash instead of native tools

## Providers

# transports.claude.command
registry-transports-claude-command-label = Claude CLI Command
registry-transports-claude-command-desc = Executable name or path for the Claude Code subscription CLI

# transports.claude.max_live
registry-transports-claude-max-live-label = Claude Max Live Processes
registry-transports-claude-max-live-desc = Maximum live Claude Code CLI subprocesses kept warm; opening another evicts the oldest idle process

# transports.claude.native_web_search
registry-transports-claude-native-web-search-label = Claude Native Web Search
registry-transports-claude-native-web-search-desc = Keep Claude Code's built-in WebSearch tool enabled instead of Pled's websearch

# transports.antigravity.command
registry-transports-antigravity-command-label = Antigravity CLI Command
registry-transports-antigravity-command-desc = Executable name or path for the Antigravity CLI

# transports.antigravity.args
registry-transports-antigravity-args-label = Antigravity CLI Args
registry-transports-antigravity-args-desc = Space-separated arguments passed to the Antigravity CLI (default: acp)

# transports.antigravity.native_web_search
registry-transports-antigravity-native-web-search-label = Antigravity Native Web Search
registry-transports-antigravity-native-web-search-desc = Keep Antigravity's built-in search_web tool enabled instead of Pled's websearch

# transports.antigravity.max_live
registry-transports-antigravity-max-live-label = Antigravity Max Live Processes
registry-transports-antigravity-max-live-desc = Maximum warm Antigravity CLI workers (per-session) or process slots (single-process)

# transports.antigravity.process_mode
registry-transports-antigravity-process-mode-label = Antigravity Process Mode
registry-transports-antigravity-process-mode-desc = Process mode for agy acp: auto (single-process on 1.5.26+ with HTTP MCP), single, or per-session

# transports.antigravity.mcp_transport
registry-transports-antigravity-mcp-transport-label = Antigravity MCP Transport
registry-transports-antigravity-mcp-transport-desc = MCP transport for Pled's tool server inside agy acp: auto (prefer HTTP), http, or stdio

# transports.antigravity.cli_dir_name
registry-transports-antigravity-cli-dir-name-label = Antigravity CLI Dir Name
registry-transports-antigravity-cli-dir-name-desc = Subdirectory under ~/.gemini/antigravity-cli/ isolating settings.json and logs (empty disables isolation)

# transports.antigravity.mcp_tool_timeout_secs
registry-transports-antigravity-mcp-tool-timeout-secs-label = Antigravity MCP Tool Timeout
registry-transports-antigravity-mcp-tool-timeout-secs-desc = Timeout in seconds for MCP tool calls in Antigravity

# provider.stream_idle_secs
registry-provider-stream-idle-secs-label = Stream Idle Timeout
registry-provider-stream-idle-secs-desc = Base idle timeout in seconds for streaming responses

# provider.max_retries
registry-provider-max-retries-label = Max Retries
registry-provider-max-retries-desc = Maximum retries for failed provider requests

# limits.max_provider_concurrency
registry-limits-max-provider-concurrency-label = Provider Concurrency
registry-limits-max-provider-concurrency-desc = Ceiling on in-flight provider requests per provider+credential; the runtime rejects anything outside 1..=1024

# provider.max_concurrent
registry-provider-max-concurrent-label = Max Concurrent Requests
registry-provider-max-concurrent-desc = Deprecated: use limits.max_provider_concurrency. Per-provider ceiling of the adaptive limit (0 = unlimited); a file setting only this one also seeds the limits key

# provider.catalog_ttl_secs
registry-provider-catalog-ttl-secs-label = Catalog TTL Seconds
registry-provider-catalog-ttl-secs-desc = Seconds before cached model catalog is considered stale

# provider.codex.auto_redeem
registry-provider-codex-auto-redeem-label = Auto-Redeem Saved Resets
registry-provider-codex-auto-redeem-desc = Spend a saved ChatGPT usage reset by itself: when a usage limit blocks a turn, and before a reset expires unspent. Off: only /reset-usage spends one

# provider.codex.min_blocked_minutes
registry-provider-codex-min-blocked-minutes-label = Auto-Redeem Minimum Block
registry-provider-codex-min-blocked-minutes-desc = Spend a reset on a blocked turn only when the limit would last at least this many minutes (a short wait is not worth a scarce reset); raise it to ignore 5-hour blocks

# provider.codex.keep_credits
registry-provider-codex-keep-credits-label = Auto-Redeem Reserve
registry-provider-codex-keep-credits-desc = Resets automatic spending leaves unspent (0: the last one may go); a reset about to expire is exempt, since keeping it saves nothing

# provider.codex.salvage_horizon_hours
registry-provider-codex-salvage-horizon-hours-label = Saved Reset Salvage Horizon
registry-provider-codex-salvage-horizon-hours-desc = Spend a reset that expires within this many hours when a usage window is at least a quarter used; 0 leaves only one expiring within 5 minutes

# zdr
registry-zdr-label = ZDR Mode
registry-zdr-desc = Zero-data-retention routing: always, session, or off

# privacy.zdr_only
registry-privacy-zdr-only-label = ZDR Only
registry-privacy-zdr-only-desc = Hide models that are not zero-data-retention and refuse requests to them. A model whose policy is unknown counts as not ZDR; local Ollama / LM Studio always count as ZDR. For OpenRouter, requests are routed to ZDR endpoints only. Subscriptions (Claude, ChatGPT login, Antigravity, Devin, coding and token plans) are never ZDR

## Network

# network.dns.mode
registry-network-dns-mode-label = DNS Resolver
registry-network-dns-mode-desc =
    How Pled Harness's own connections resolve host names: auto (fastest encrypted resolver), system, or custom (your resolvers only)
    Shell commands the agent runs keep using the system resolver. When every encrypted resolver fails, lookups fall back to the system one and a warning is shown.

# network.dns.encrypted_only
registry-network-dns-encrypted-only-label = Encrypted DNS Only
registry-network-dns-encrypted-only-desc = Only DNS over HTTPS and DNS over TLS are used; off also measures the trusted providers' plain DNS (port 53) and allows plain custom resolvers

# network.ip_family
registry-network-ip-family-label = IP Family
registry-network-ip-family-desc = Address family of Pled Harness's connections: auto races IPv6 and IPv4 (happy eyeballs), v4 or v6 forces one

# network.autotune.http1_fallback
registry-network-autotune-http1-fallback-label = HTTP/1.1 Fallback
registry-network-autotune-http1-fallback-desc = Remember a host whose HTTP/2 stream stalled as HTTP/1.1-only for a day and retry over HTTP/1.1

# network.autotune.prewarm
registry-network-autotune-prewarm-label = Pre-warm Connections
registry-network-autotune-prewarm-desc = Open the provider's connection when a session opens, so the first request skips the handshake

## Remote

# remote.enabled
registry-remote-enabled-label = Remote Control
registry-remote-enabled-desc =
    Keep one outbound connection to the relay so paired devices can reach this Pled Harness
    Everything between this machine and a device is end-to-end encrypted: the relay forwards bytes it cannot read. Off means no connection at all.

# remote.relay_url
registry-remote-relay-url-label = Relay URL
registry-remote-relay-url-desc =
    The relay the daemon dials: wss://host[/path]
    Paired devices find this machine through the relay's room, so changing it needs a new pairing code (existing devices keep the old address).

# remote.local_listen
registry-remote-local-listen-label = Local Listen Address
registry-remote-local-listen-desc =
    Optional loopback TCP address (e.g. 127.0.0.1:0 or [::1]:47321) for local pairing and control
    Empty disables the local listener.

## Updates

# update.check
registry-update-check-label = Check for Updates
registry-update-check-desc = Ask the release server for a newer Pled Harness when the daemon starts and at most once a day after a turn ends (no timer runs in between)

# update.auto
registry-update-auto-label = Install Updates Automatically
registry-update-auto-desc = Download, verify and install a newer release over this binary when no turn is running (published builds in a writable directory only). Running Pled Harness keeps the old version until restarted.

# update.channel
registry-update-channel-label = Update Channel
registry-update-channel-desc = Track stable releases or opt into nightly builds (early features; you can switch back to stable at any time).

## Privacy

# telemetry.heartbeat
registry-telemetry-heartbeat-label = Active Install Count
registry-telemetry-heartbeat-desc = Tell pled.sh, at most once an hour while you use Pled Harness, that an install is active: one random token that changes every UTC day; no OS, app version or frontend type is sent, no address stored. It feeds the "active today" count on pled.sh. On by default; separate from the usage stats below.

# telemetry.enabled
registry-telemetry-enabled-label = Anonymous Usage Stats
registry-telemetry-enabled-desc = Send one anonymous report a day: which models and tools you use, how often they succeed, crashes and your system type (OS, kernel, CPU, RAM). Never your code, prompts, paths or commands. Off by default; the report goes under a random id whose page shows everything sent and can delete it.

## Disk

# resources.min_free_disk_mb
registry-resources-min-free-disk-mb-label = Min Free Disk MB
registry-resources-min-free-disk-mb-desc = Free MB reserved on the output spool disk before bash commands are blocked (0 = off)

# resources.min_free_disk_percent
registry-resources-min-free-disk-percent-label = Min Free Disk Percent
registry-resources-min-free-disk-percent-desc = Percent of output spool disk reserved free before bash commands are blocked (0 = off)

## Plugins

# plugins.enabled
registry-plugins-enabled-label = Plugins Enabled
registry-plugins-enabled-desc = Enable plugin subsystem

# plugins.wasm_memory_mb
registry-plugins-wasm-memory-mb-label = WASM Memory (MB)
registry-plugins-wasm-memory-mb-desc = Maximum RAM in MB allocated per WASM plugin

# plugins.lua_memory_mb
registry-plugins-lua-memory-mb-label = Lua Memory (MB)
registry-plugins-lua-memory-mb-desc = Maximum RAM in MB allocated per Lua plugin

# plugins.hook_timeout_ms
registry-plugins-hook-timeout-ms-label = Hook Timeout (ms)
registry-plugins-hook-timeout-ms-desc = Maximum milliseconds a plugin hook is allowed to run

# plugins.marketplace
registry-plugins-marketplace-label = Plugin Marketplace
registry-plugins-marketplace-desc = Marketplace browsed by /plugins: owner/repo, owner/repo@ref or an https URL

# skills.enabled
registry-skills-enabled-label = Skills Enabled
registry-skills-enabled-desc = Enable skills discovery and invocation

# skills.pinned
registry-skills-pinned-label = Pinned Skills
registry-skills-pinned-desc =
    Comma-separated skill names always listed in the system prompt (within the listing budget); every other skill is found with skill_search
    A project can pin more in .pled/skills.toml.

# skills.disabled
registry-skills-disabled-label = Disabled Skills
registry-skills-disabled-desc =
    Comma-separated skill names that are never listed, searched or loaded, in any project
    A project's .pled/skills.toml cannot bring them back.

# skills.max_body_bytes
registry-skills-max-body-bytes-label = Max Skill Body Bytes
registry-skills-max-body-bytes-desc = Maximum bytes of one loaded skill body or section

# skills.max_listed
registry-skills-max-listed-label = Max Skills Listed
registry-skills-max-listed-desc = Maximum skills listed in the system prompt; the rest are found with skill_search

# skills.inline_bytes
registry-skills-inline-bytes-label = Skill Inline Bytes
registry-skills-inline-bytes-desc = Skills up to this size load whole; larger ones load as front matter plus an outline of sections, and the model loads one section by heading

# skills.listing_budget_tokens
registry-skills-listing-budget-tokens-label = Skill Listing Budget
registry-skills-listing-budget-tokens-desc = Hard cap of the system prompt's skill list, in estimated tokens

# skills.auto_pinned
registry-skills-auto-pinned-label = Most-Used Skills Listed
registry-skills-auto-pinned-desc = How many of the most-loaded skills are listed after the pinned ones

# profiles.frontier.prompt
registry-profiles-frontier-prompt-label = Frontier: System Prompt
registry-profiles-frontier-prompt-desc =
    System prompt of frontier-tier models
    full; standard: no long examples; compact: a short list of rules; minimal: core rules only; freehand: default for frontier models, only bash and context with a short descriptive prompt, the model manages its own context and the harness compacts only when the window overflows. Edits through the shell skip the edit tool's conflict checks, file ledger and the Changes panel.

# profiles.frontier.edit
registry-profiles-frontier-edit-label = Frontier: Edit Format
registry-profiles-frontier-edit-desc =
    How frontier-tier models change files
    str_replace: exact blocks; str_replace_then_whole_file: rewrite the file after a failed match; whole_file_under: rewrite files shorter than the line limit; whole_file: no partial edits.

# profiles.frontier.whole_file_lines
registry-profiles-frontier-whole-file-lines-label = Frontier: Whole-File Line Limit
registry-profiles-frontier-whole-file-lines-desc = Files shorter than this are rewritten whole (whole_file_under)

# profiles.frontier.pruning
registry-profiles-frontier-pruning-label = Frontier: History Pruning
registry-profiles-frontier-pruning-desc =
    Who prunes the history of frontier-tier models
    model_marks: the model marks stale context; rules_with_hints: harness rules with the model's hints; rules: harness rules; aggressive_rules: keeps only the last turns.

# profiles.frontier.keep_turns
registry-profiles-frontier-keep-turns-label = Frontier: Turns Kept
registry-profiles-frontier-keep-turns-desc = Turns kept verbatim by aggressive_rules pruning

# profiles.frontier.compact_ceiling
registry-profiles-frontier-compact-ceiling-label = Frontier: Compact At
registry-profiles-frontier-compact-ceiling-desc =
    Window fraction at which frontier-tier models compact at the latest
    context.compaction_threshold, when set, overrides this for every tier.

# profiles.frontier.default_effort
registry-profiles-frontier-default-effort-label = Frontier: Default Effort
registry-profiles-frontier-default-effort-desc =
    Effort of frontier-tier models when nobody chose one
    Used when neither provider.effort nor a spawn sets one.

# profiles.frontier.counter_line
registry-profiles-frontier-counter-line-label = Frontier: Context Counter Line
registry-profiles-frontier-counter-line-desc = Append the one-line context counter to tool results

# profiles.standard.prompt
registry-profiles-standard-prompt-label = Standard: System Prompt
registry-profiles-standard-prompt-desc =
    System prompt of standard-tier models
    full; standard: no long examples; compact: a short list of rules; minimal: core rules only; freehand: default for frontier models, only bash and context with a short descriptive prompt, the model manages its own context and the harness compacts only when the window overflows. Edits through the shell skip the edit tool's conflict checks, file ledger and the Changes panel.

# profiles.standard.edit
registry-profiles-standard-edit-label = Standard: Edit Format
registry-profiles-standard-edit-desc =
    How standard-tier models change files
    str_replace: exact blocks; str_replace_then_whole_file: rewrite the file after a failed match; whole_file_under: rewrite files shorter than the line limit; whole_file: no partial edits.

# profiles.standard.whole_file_lines
registry-profiles-standard-whole-file-lines-label = Standard: Whole-File Line Limit
registry-profiles-standard-whole-file-lines-desc = Files shorter than this are rewritten whole (whole_file_under)

# profiles.standard.pruning
registry-profiles-standard-pruning-label = Standard: History Pruning
registry-profiles-standard-pruning-desc =
    Who prunes the history of standard-tier models
    model_marks: the model marks stale context; rules_with_hints: harness rules with the model's hints; rules: harness rules; aggressive_rules: keeps only the last turns.

# profiles.standard.keep_turns
registry-profiles-standard-keep-turns-label = Standard: Turns Kept
registry-profiles-standard-keep-turns-desc = Turns kept verbatim by aggressive_rules pruning

# profiles.standard.compact_ceiling
registry-profiles-standard-compact-ceiling-label = Standard: Compact At
registry-profiles-standard-compact-ceiling-desc =
    Window fraction at which standard-tier models compact at the latest
    context.compaction_threshold, when set, overrides this for every tier.

# profiles.standard.default_effort
registry-profiles-standard-default-effort-label = Standard: Default Effort
registry-profiles-standard-default-effort-desc =
    Effort of standard-tier models when nobody chose one
    Used when neither provider.effort nor a spawn sets one.

# profiles.standard.counter_line
registry-profiles-standard-counter-line-label = Standard: Context Counter Line
registry-profiles-standard-counter-line-desc = Append the one-line context counter to tool results

# profiles.flash.prompt
registry-profiles-flash-prompt-label = Flash: System Prompt
registry-profiles-flash-prompt-desc =
    System prompt of flash-tier models
    full; standard: no long examples; compact: a short list of rules; minimal: core rules only; freehand: default for frontier models, only bash and context with a short descriptive prompt, the model manages its own context and the harness compacts only when the window overflows. Edits through the shell skip the edit tool's conflict checks, file ledger and the Changes panel.

# profiles.flash.edit
registry-profiles-flash-edit-label = Flash: Edit Format
registry-profiles-flash-edit-desc =
    How flash-tier models change files
    str_replace: exact blocks; str_replace_then_whole_file: rewrite the file after a failed match; whole_file_under: rewrite files shorter than the line limit; whole_file: no partial edits.

# profiles.flash.whole_file_lines
registry-profiles-flash-whole-file-lines-label = Flash: Whole-File Line Limit
registry-profiles-flash-whole-file-lines-desc = Files shorter than this are rewritten whole (whole_file_under)

# profiles.flash.pruning
registry-profiles-flash-pruning-label = Flash: History Pruning
registry-profiles-flash-pruning-desc =
    Who prunes the history of flash-tier models
    model_marks: the model marks stale context; rules_with_hints: harness rules with the model's hints; rules: harness rules; aggressive_rules: keeps only the last turns.

# profiles.flash.keep_turns
registry-profiles-flash-keep-turns-label = Flash: Turns Kept
registry-profiles-flash-keep-turns-desc = Turns kept verbatim by aggressive_rules pruning

# profiles.flash.compact_ceiling
registry-profiles-flash-compact-ceiling-label = Flash: Compact At
registry-profiles-flash-compact-ceiling-desc =
    Window fraction at which flash-tier models compact at the latest
    context.compaction_threshold, when set, overrides this for every tier.

# profiles.flash.default_effort
registry-profiles-flash-default-effort-label = Flash: Default Effort
registry-profiles-flash-default-effort-desc =
    Effort of flash-tier models when nobody chose one
    Used when neither provider.effort nor a spawn sets one.

# profiles.flash.counter_line
registry-profiles-flash-counter-line-label = Flash: Context Counter Line
registry-profiles-flash-counter-line-desc = Append the one-line context counter to tool results

# profiles.nano.prompt
registry-profiles-nano-prompt-label = Nano: System Prompt
registry-profiles-nano-prompt-desc =
    System prompt of nano-tier models
    full; standard: no long examples; compact: a short list of rules; minimal: core rules only; freehand: default for frontier models, only bash and context with a short descriptive prompt, the model manages its own context and the harness compacts only when the window overflows. Edits through the shell skip the edit tool's conflict checks, file ledger and the Changes panel.

# profiles.nano.edit
registry-profiles-nano-edit-label = Nano: Edit Format
registry-profiles-nano-edit-desc =
    How nano-tier models change files
    str_replace: exact blocks; str_replace_then_whole_file: rewrite the file after a failed match; whole_file_under: rewrite files shorter than the line limit; whole_file: no partial edits.

# profiles.nano.whole_file_lines
registry-profiles-nano-whole-file-lines-label = Nano: Whole-File Line Limit
registry-profiles-nano-whole-file-lines-desc = Files shorter than this are rewritten whole (whole_file_under)

# profiles.nano.pruning
registry-profiles-nano-pruning-label = Nano: History Pruning
registry-profiles-nano-pruning-desc =
    Who prunes the history of nano-tier models
    model_marks: the model marks stale context; rules_with_hints: harness rules with the model's hints; rules: harness rules; aggressive_rules: keeps only the last turns.

# profiles.nano.keep_turns
registry-profiles-nano-keep-turns-label = Nano: Turns Kept
registry-profiles-nano-keep-turns-desc = Turns kept verbatim by aggressive_rules pruning

# profiles.nano.compact_ceiling
registry-profiles-nano-compact-ceiling-label = Nano: Compact At
registry-profiles-nano-compact-ceiling-desc =
    Window fraction at which nano-tier models compact at the latest
    context.compaction_threshold, when set, overrides this for every tier.

# profiles.nano.default_effort
registry-profiles-nano-default-effort-label = Nano: Default Effort
registry-profiles-nano-default-effort-desc =
    Effort of nano-tier models when nobody chose one
    Used when neither provider.effort nor a spawn sets one.

# profiles.nano.counter_line
registry-profiles-nano-counter-line-label = Nano: Context Counter Line
registry-profiles-nano-counter-line-desc = Append the one-line context counter to tool results

# Labels of the enum values of the profile rows.
# registry-value-<registry key, tier dropped>-<value>
registry-value-profiles-default-effort-low = low
registry-value-profiles-default-effort-medium = medium
registry-value-profiles-default-effort-high = high
registry-value-profiles-default-effort-xhigh = extra high
registry-value-profiles-default-effort-max = max
registry-value-profiles-prompt-full = full
registry-value-profiles-prompt-standard = standard
registry-value-profiles-prompt-compact = compact
registry-value-profiles-prompt-minimal = minimal
registry-value-profiles-prompt-freehand = freehand
registry-value-profiles-edit-str-replace = str_replace
registry-value-profiles-edit-str-replace-then-whole-file = str_replace, then whole file
registry-value-profiles-edit-whole-file-under = whole file for short files
registry-value-profiles-edit-whole-file = whole file
registry-value-profiles-pruning-model-marks = model marks, harness applies
registry-value-profiles-pruning-rules-with-hints = harness rules, model hints
registry-value-profiles-pruning-rules = harness rules
registry-value-profiles-pruning-aggressive-rules = aggressive harness rules

# voice.model
registry-voice-model-label = Voice Model
registry-voice-model-desc = Provider/model route used for speech-to-text; empty chooses automatically

# voice.language
registry-voice-language-label = Voice Language
registry-voice-language-desc = Optional ISO-639-1 language hint for transcription (e.g. en, ru); empty auto-detects

# voice.input_mode
registry-voice-input-mode-label = Voice Input Mode
registry-voice-input-mode-desc = How the voice button and hotkey behave: both (tap toggles, hold pushes to talk), toggle, or hold

# voice.transport
registry-voice-transport-label = Voice Transport
registry-voice-transport-desc = Preferred STT transport: auto (stream when supported, else batch), streaming (WebSocket), or batch (REST)

# voice.auto_send
registry-voice-auto-send-label = Auto-Send Transcript
registry-voice-auto-send-desc = Send the finalized transcript immediately as a user message instead of leaving it in the composer

# voice.max_duration_secs
registry-voice-max-duration-secs-label = Max Recording Seconds
registry-voice-max-duration-secs-desc = Maximum length of a single voice recording in seconds before finishing automatically

# voice.device
registry-voice-device-label = Microphone Device
registry-voice-device-desc = Audio input device id or name; empty uses the system default microphone

# voice.noise_suppression
registry-voice-noise-suppression-label = Noise Suppression
registry-voice-noise-suppression-desc = Filter background hum and stationary noise from microphone audio before transcription

# voice.live_mode
registry-voice-live-mode-label = Live Voice Mode
registry-voice-live-mode-desc = Continuous hands-free mode: automatically sends when you stop speaking and keeps listening

# voice.silence_timeout_ms
registry-voice-silence-timeout-ms-label = Live Silence Timeout (ms)
registry-voice-silence-timeout-ms-desc = Pause length in milliseconds before Live mode finishes and sends the utterance

# ui.beginner_mode
registry-group-interface = Interface
registry-ui-beginner-mode-label = Beginner Mode
registry-ui-beginner-mode-desc = Simplified interface: hides technical panels, meters and advanced settings, and locks reasoning effort to xhigh (fallback high).
