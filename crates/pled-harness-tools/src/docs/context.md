# Context

## The system prompt
After the static prefix, as applicable: subagent role, instructions (including memory), skills (pled://docs/skills), MCP index, editing rules and subagent kinds. Tools are separate (pled://docs/tools). Each agent snapshots instructions, skills and the index until compaction or `/clear`. Live skill searches and loads do not rewrite the prefix. The first `<state_update>` per generation gives the environment; later updates report mode, plan and date changes.

## Instruction files
Already in your prompt, each headed `# <path>`: do not re-read them.
- `context.instruction_files` (default `AGENTS.md`, `PLED.md`; `CLAUDE.md` only if listed): from the config dir (`~/.config/pled`), then every directory from the root down to the working directory; the nearest comes last and wins.
- With `context.discover_foreign_instructions` (default off), other agents' files in the working directory and its ancestors (`.cursorrules`, `.clinerules`, …).
- Each file is cut head+tail to 16000 chars, all of them to `context.instructions_cap_chars` (default 32000). Memory follows (pled://docs/memory).

## Tool output
- Each tool result is cut head+tail to `context.tool_output_cap_chars` (default 16000 chars), once, whatever the tool, with a `[... N characters truncated ...]` marker in the middle. Nothing lifts the cut: narrow the call or page with `offset`.
- A call whose arguments the output limit cut off is not run; the result says so: split the work (create the file, then append).
- `@file` references in the user's message are expanded under that cap.

## Injections
Task results, subagent reports, questions and notices arrive between your steps as one user message of tagged items (`<task_finished>`, `<agent_finished>`, …).
- Each item is capped at `context.injection_cap_chars` (default 4000), a batch at about `context.injection_budget_chars` (default 24000); past it, one-line stubs with `truncated="true"`: fetch the rest with `agent result <id>` or `bg tail <id>`.

## Compaction and cuts
A cancelled message stays with a `Withdrawn` note. After each step the harness weighs keeping history against cutting stale results or compacting, by money, waiting and quota (`context.economy.enabled`); at `profiles.<tier>.compact_ceiling` (`context.compaction_threshold` wins) it compacts anyway. It prefers cheap moments: a cold cache, a done plan step, a subagent wait. `/compact` runs it now. A tier with `prompt = "freehand"` skips all of this: it compacts only on overflow or when its model asks.
A tool result may end with `[pled #cN] …`; `cN` names it for the `context` tool. Cut results become stubs. Compaction aims at `context.compaction_target_ratio` (default 0.40) of the window:
1. Shake: old, large results become stubs, except those within the last `context.keep_recent_turns` (default 6) user turns, the latest result per file path, and `plan`, `ask_question`, `skill`, `report_status` results.
2. Summary folds all but `context.keep_recent_messages` (default 6). `context.compaction_model` overrides `roles.compaction`. Otherwise the current model can win on cache cost or serve as fallback. ZDR and model restrictions apply. A failed or unavailable summary leaves a deterministic digest.
3. Pinned, re-attached verbatim: the plan, background tasks, instruction file pointers, a digest of files you read or wrote. The mode is re-announced.
Still over the target, kept turns halve and the shake repeats, down to 1.

## Idle cache
`context.idle.mode` (default `off`): `warm` re-sends the cached prompt before the provider's cache expires, `compact` compacts once while it is hot (from `context.idle.compact_min_tokens`), `warm-then-compact` does both. Main agent only; a warm ping adds nothing to the history.

## Resetting
`/compact` compacts now; `/clear` forgets the conversation, keeping the session; `/new` opens a fresh session. These are the user's commands, not yours: when the context is cluttered, suggest one.
