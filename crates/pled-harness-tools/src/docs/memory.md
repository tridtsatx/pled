# Memory

The memory stores and tools, and what enters the prompt.

## Two stores
- Global, shared by every project: `<config dir>/memory.db` (`~/.config/pled/memory.db` by default).
- Project, this working directory only: `.pled/memory.db`.
Both are SQLite with full-text search. A store is created by its first write; reads never create one. A legacy `<dir>/memory.md` next to a store is imported once when it opens. The project file lives in the repo: suggest the user add `.pled/memory.db*` to `.gitignore` (pled never edits it). Use the tools below, never `read` or `bash` on these files.

## The tool
One tool, `memory`, with an `action`. (Older sessions called `memory_write`, `memory_recall`, `memory_read`, `memory_list` and `memory_forget`; those calls still run as the matching action. `tools.memory_write.enabled = false` and the like switch off the whole tool.)
- `write` — save one durable item. `scope` is required (`global` or `project`); `kind` is fact (default), preference, decision, lesson or gotcha. Title up to 80 chars (taken from the text when omitted), text up to 2000, up to 8 tags; longer input is cut. A project write goes through the permission gate as a write to `.pled/memory.db`.
  - A near-duplicate (same normalised title, or a title+text word overlap of 80% or more with an existing entry in that scope) is updated in place: the reply says `updated <id>` instead of `stored <id>`.
  - `supersedes: <old id>` hides that older entry (same scope) behind the new one. Use it when a fact changed.
  - `pinned: true` prioritises the entry in the prompt snapshot, subject to the caps below. Use it sparingly. An update never unpins; to unpin, forget the entry and write it again.
- `recall` — search. Ranking is BM25 relevance (title weighs most, then tags, then text) times a recency boost (fresh 1.0, decaying toward 0.7 with a 60-day half-life), times 1.25 when pinned, times a small boost for entries recalled before. An empty query lists pinned, then most recent entries. `scope` defaults to both; `limit` defaults to 5, max 20. Each hit shows id, scope, kind, title, age and up to 600 chars of text, and counts as a recall.
- `list` — titles and ids only, pinned first, then most recently updated; `limit` defaults to 50, max 200.
- `forget` — `id`, in either scope. The entry is hidden at once and erased for good when the store is opened more than 90 days later. Superseded entries are erased on the same schedule.

## What enters the prompt
When an agent's prompt snapshot is created, per scope, under `# Memory (global)` / `# Memory (project)` after the instruction files:
- every pinned entry, oldest first, up to 20 per scope, one line each (cut at 300 chars) with its id;
- `Recent (index only)`: title and id of the 10 most recently updated non-pinned entries per scope.
The section is capped at `context.memory_cap_chars` (default 8000): index lines drop first, then pinned lines, with an omission marker. It stays frozen until compaction or `/clear`, not the next turn. The `memory` tool sees writes immediately; use `memory` `recall` for current details.

## Settings
- `memory.enabled = false` drops the memory section from the prompt; the tools still work.
- `memory.embeddings` does nothing yet: no embedder ships, so recall is full-text only.

## What to store
- Store: user preferences, decisions and their reasons, project facts a future session needs and cannot cheaply rediscover, lessons and gotchas you confirmed.
- Do not store: secrets, keys, tokens or passwords; guesses or unverified claims; what the repo already says (`AGENTS.md`, the code); state of the current task (use the `plan` tool).
- Pick `project` for anything about this repo, `global` for the user and their machine.
- When a stored fact turns out wrong, supersede or forget it instead of adding a contradicting entry.
