# Context

## The system prompt
After the static rules, as applicable: subagent role, instructions with memory, skills (pled://docs/skills), MCP CLI index with `bash`, editing rules and subagent kinds with `agent`. Tool definitions are separate (pled://docs/tools).
Each agent snapshots instructions, memory and skills on its first request until compaction or `/clear`. Live recall, search and loads do not rewrite the prefix. The first `<state_update>` gives cwd, branch and date; later updates carry mode, plan and date changes and replacement MCP CLI indexes.

## Instruction files
Already in your prompt, each headed `# <path>`: do not re-read them.
- `context.instruction_files` defaults to `AGENTS.md`, `PLED.md`; `CLAUDE.md` requires opting in. Read from config dir, then root down to cwd; nearest wins.
- `context.discover_foreign_instructions` (default off) adds foreign-agent files in cwd and ancestors.
- Each file is cut head+tail to 16000 chars; combined cap: `context.instructions_cap_chars` (default 32000). Memory follows (pled://docs/memory).

## Tool output
- Results are cut head+tail once at `context.tool_output_cap_chars` (default 16000), with a truncation marker. Narrow or page the call; nothing lifts the cap.
- A call with truncated arguments is not run; split the work.
- `@file` references in the user's message are expanded under that cap.

## Injections
Task results, reports, questions and notices arrive between steps as tagged items in one user message.
- Per-item cap: `context.injection_cap_chars` (default 4000); batch cap: about `context.injection_budget_chars` (default 24000). Overflow becomes `truncated="true"` stubs; fetch more with `agent result <id>` or `bg tail <id>`.

## Compaction and cuts
Cancelled messages stay with a `Withdrawn` note. After each step the harness weighs keeping history, cutting stale results or compacting by cost, time and quota (`context.economy.enabled`). It prefers cold caches, plan checkpoints and subagent waits. `context.compaction_threshold` overrides `profiles.<tier>.compact_ceiling`; model quality limits still cap the ceiling.
A tool result may end with `[pled #cN] …`; `cN` names it for the `context` tool. Cut results become stubs. Compaction aims at `context.compaction_target_ratio` (default 0.40) of the window:
1. Shake: old, large results become stubs, except those within the last `context.keep_recent_turns` (default 6) user turns, the latest result per file path, and `plan`, `ask_question`, `skill`, `report_status` results.
2. Summary folds older messages, usually keeping `context.keep_recent_messages` (default 6), the active request and recent mutation evidence. `context.compaction_model` overrides `roles.compaction`. Route choice respects ZDR, model limits and cache cost. If summarization fails, optional compaction keeps history; a hard ceiling can force a local digest.
3. Pinned, re-attached verbatim: the plan, background tasks, instruction file pointers, a digest of files you read or wrote. The mode is re-announced.
Still over the target, kept turns halve and the shake repeats, down to 1.

## Idle cache
`context.idle.mode` defaults to `off`: `warm` pings only with expected savings and stops on a miss; `compact` compacts while hot above `context.idle.compact_min_tokens`; `warm-then-compact` does both. Main agent only; no ping history.

## Resetting
`/compact` compacts now; `/clear` forgets history, keeping the session; `/new` opens a fresh session. Suggest these user commands when needed; do not run them yourself.
