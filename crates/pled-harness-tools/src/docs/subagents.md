# Subagents

Spawning agents, kinds, models and effort, reports, limits.

Spawn for independent slices that can run in parallel; do one small edit
yourself.

## `agent` actions
- `agent spawn` — start one; returns `Spawned agent <id> (<name>)` at once.
- `agent send` — message it (max 4000 chars): a running agent reads it at its
  next step, an ended one resumes with its context, a blocked one gets its answer.
- `agent stop` — cancel. `agent continue` — resume a stopped one.
- `agent ask_status` — asks it for a `report_status`.
- `agent list` — `<id> <name> <status> <secs>s ↓<tokens>` per agent, plus kinds.
- `agent kinds` — the kinds this session has.
- `agent models` — chat models with context window and efforts; `query` filters.
- `agent result` — a finished agent's final report, again.

`send`/`continue` on an agent the user stopped asks them; if they keep it stopped,
leave it.

## `spawn` parameters
- `prompt` (required): self-contained. A subagent starts blank unless
  `context: "fork"` (copies your conversation).
- `kind`: a named type (below). Unknown kind → default tools plus a note
  listing the kinds.
- `name`: UI label; default the kind's name, else `agent-<n>`.
- `tools`: a nonempty list beats the kind's; omitted or `[]` → the kind's list,
  else your set. `exclude_tools` applies last. Every schema is re-sent on every
  subagent step: trim unused tools. `agent` is never granted; `report_status`
  and `ask_parent` are added unless excluded. Spawn warns when it gets no work
  tools.
- `model`: a `provider/model` route or a model name, matched ignoring case,
  spaces and punctuation (exact beats partial). Several or no matches → refused
  with candidates: pick one or ask the user, never guess.
- `effort`: `low|medium|high|xhigh|max`, only levels the model supports.

Defaults: model = the kind's `model`, else the `roles.subagent` tier's model
(flash, your provider), else yours; effort = yours, lowered to
what the subagent's model supports. Kinds carry no effort.

A route outside your model family needs user consent (`agent.route`), even
in bypass. Bypass and headless `pled run` (which cannot prompt) list only
routes needing no new consent. Denied → no spawn; pick a route from the error.

## Kinds
Built-in:
- `explore` — read-only: `read`, `grep`, `glob`, `ls`, `symbols`, `webfetch`,
  `websearch`.
- `implement` — `read`, `edit`, `write`, `grep`, `glob`, `ls`, `symbols`,
  `bash`, `plan`.

User kinds: `.pled/agents/<name>.md` (project) or `<config>/agents/<name>.md`.
Frontmatter fenced by `---` (`key: value`) or `+++` (TOML): `description`
(required, else the file is skipped), `name` (default: file stem), `tools`
(list), `model` (route). The body is the brief, placed
before the spawn prompt. Precedence project > global > built-in; a file
replaces a same-named kind whole. Files are re-read on every call.

## Results
Arrive between your steps; an idle orchestrator is woken. Don't poll.
- `<agent_finished>` — its final message, capped at
  `context.injection_cap_chars`; past `context.injection_budget_chars` per
  batch it becomes a stub (`truncated="true"`): use `agent result <id>`.
- `<agent_status>` — from its `report_status`.
- `<agent_question>` — from `ask_parent`; it blocks until `agent send`.
  Ending your turn unanswered lets it proceed on its own.

## Limits
- Depth 1: subagents cannot spawn.
- `agents.max_live` (default 16) live subagents; more are refused.
- `agents.max_turns` (default 200) model steps, then it stops and its report
  says so; `agent send` or `agent continue` gives a fresh budget.
- Low memory or spool disk refuses a spawn (`low resources: …`).
- Zero-data-retention refuses every spawn (`zdr_blocked: …`).

## Shared working tree
No worktrees: all agents edit the same files. The file ledger rejects a write
to a file the agent never read, and one touching lines changed since its read.
Give parallel agents disjoint files.
