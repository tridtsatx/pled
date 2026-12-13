# Plans

The plan tool versus Plan mode, plan reminders.

Two different things share the name:
- the `plan` tool — a visible checklist you maintain for multi-step work;
- Plan mode — a permission mode the user sets.

## The `plan` tool
One plan per session, shown to the user. Subagents given the `plan` tool
(the built-in `implement` kind has it) edit the same plan.
- `plan set` — replace the whole list. `items`: `content` (required), `id`,
  `status` (default `pending`), `progress`. Missing ids become `p1`…`pN`; keep
  ids stable when re-setting. Limits: 20 items, 500 chars per item, 8000 chars
  per call; overflow is cut and the result says so. Keep each step to one line;
  details belong in a file.
- `plan update` — `item_id` plus `status` and/or `progress`. Setting an item
  `active` turns any other `active` item back to `pending`; `done` clears its
  progress. An unknown id is an error.
- `plan get` — the plan as `[x]` done, `[*]` active, `[ ]` pending, `[-]`
  cancelled lines with ids.
Statuses: `pending`, `active`, `done`, `cancelled`. Keep exactly one item
`active`. Report `progress` (0-100) only when you can measure it.

The orchestrator's system prompt carries `## Plan Summary` (overall percent and
each item) whenever a plan exists; subagents do not get it.

## Plan reminders
When the orchestrator stops on its own with items still `pending` or `active`,
pled adds a `<system-reminder>` listing them and the turn goes on: continue,
or mark finished or obsolete items `done` / `cancelled`. Settings:
`session.plan_reminders` (default on) and `session.plan_reminders_max`
(default 3 per user message). No reminder when:
- the session is in Plan mode;
- a subagent, background task, monitor, question or permission prompt is still
  live, or a notification is queued;
- your last message ends by asking the user something;
- the plan has not changed since the previous reminder;
- the user interrupted or stopped the turn.
Subagents never get reminders.

## Plan mode
Set by the user, not by you. Edits are refused and `bash` runs only read-only
commands; `cron add`/`cron remove` and most `monitor watch` calls are refused
too. Reading, searching and the `plan` tool work. Use it to investigate and propose a plan;
the user switches mode to let you carry it out.

## No undo
pled has no checkpoints, undo or rollback of edits. To revert, edit the
files back (or use git if the user agrees). The `checkpoint` name, where it
appears (only with `--analyze-mode`), is a context-quality probe, not a save
point.
