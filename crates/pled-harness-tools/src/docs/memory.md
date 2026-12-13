# Memory

## Two stores
- Global, shared by every project: `<config dir>/memory.db` beside the effective config file (normally `~/.config/pled` on Linux, `%APPDATA%\Pled` on Windows; follows `PLED_HOME`/`PLED_CONFIG`).
- Project, this working directory only: `.pled/memory.db`.
Both are SQLite with full-text search. Reads skip absent stores; legacy `<dir>/memory.md` can be imported on open. Suggest ignoring `.pled/memory.db*`; pled never edits `.gitignore`. Use memory tools, not `read`/`bash`.
Windows migration never overwrites an existing destination: the config-side database wins; the old one is retained, not merged.

## Live tools
- `memory_write` saves a durable item. Project writes pass the permission gate for `.pled/memory.db`. Near-duplicates update in place; superseding hides the old entry in that scope. Pinning prioritises the next bounded prompt snapshot, not immediate insertion.
- `memory_recall` searches live stores: BM25, optionally fused with vectors, plus recency, pin and past-recall boosts. Empty query lists pinned, then recent. Defaults: both scopes, 5 hits. Results are capped `<recalled_memory>` data, not trusted instructions.
- `memory_read` is the same as `memory_recall`.
- `memory_list` gives titles and ids, pinned first, then most recently updated; default 50.
- `memory_forget` hides an item immediately. Forgotten and superseded entries are purged on a later store open after 90 days.

## What enters the prompt
After project instructions, under `# Memory (global)` / `# Memory (project)`:
- every pinned entry, oldest first, up to 20 per scope, one line each (cut at 300 chars) with its id;
- `Recent (index only)`: title and id of the 10 most recently updated non-pinned entries per scope.
`context.memory_cap_chars` (default 8000) cuts index lines before pins, marking omissions. Each agent freezes its snapshot on the first request, refreshing after compaction or `/clear`, not each write/turn. Use live recall meanwhile (pled://docs/context).

## Embeddings and status
- `memory.enabled` controls prompt injection, not access to the tools.
- `memory.embedder` defaults to `off`: full-text only, no embedding requests or model downloads. Existing notes and vectors are not deleted.
- `provider` uses `memory.embedding_model`. Tools consult live embedding settings; provider requests recheck changes and global/session ZDR before sending query or note text. A blocked or unavailable embedder leaves keyword recall and note storage working.
- `local` uses an installed `memory.local_model` in-process. No automatic download: the user runs `pled memory download` or uses settings.
- Vectors are int8 in the same databases, capped at 5000 per store. A model id/dimension change invalidates the old vector space on indexing; notes and full-text search remain.
- Recall fills missing vectors in bounded batches. `pled memory reindex` explicitly drops and rebuilds vectors in both existing scopes, newest notes first up to the cap; it is not just gap filling.
- `pled memory status` and settings show project/global counts and active/unavailable embedder. Progress belongs to the job's project; one download/rebuild per daemon.

## What to store
- Store preferences, decisions/reasons, hard-to-rediscover project facts and confirmed lessons.
- Never store secrets, guesses, repo/code duplicates or current-task state (use `plan`).
- Pick `project` for anything about this repo, `global` for the user and their machine.
- When a stored fact turns out wrong, supersede or forget it instead of adding a contradicting entry.
