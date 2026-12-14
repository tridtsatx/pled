# Freehand profile

An opt-in model profile that gives a model almost no scaffolding. It follows the idea of
Microsoft's FreeHand harness: frontier models do better and cheaper when they get one shell,
a short descriptive prompt and the job of managing their own context. Weaker models do worse
that way, so no tier uses it by default.

## Turn it on

Settings › Model › the tier's **System Prompt** row (`freehand`), or in `config.toml`:

```toml
[profiles.frontier]
prompt = "freehand"
```

Any tier can be set; set it on the tiers whose models you trust with it (frontier). The setting
is read when an agent starts or switches model: a running agent keeps the prompt and tools it
began with, so open a new session or change the model to pick it up. Remove the key (or reset the row) to go back to the tier's built-in profile.

## What changes

| | default profile | freehand |
|---|---|---|
| Tools | the full set (rarely used ones behind the `tool` dispatcher) | `bash` and `context` only |
| System prompt | rule list (`full`, `standard`, `compact`, `minimal`) | about 200 words that describe the session and the two tools, no rules |
| Context | harness weighs keeping, cutting and compacting by cost; hard ceiling at `compact_ceiling` | the model marks results (`context mark`) and may ask for a compaction (`context compact`); both happen when the step ends; the harness compacts on its own only when the provider refuses a request for its size |
| Meter line | `[pled #cN] ctx … · cache … · $…` on every tool result | same |
| Permissions | modes `Build`, `Auto`, `Plan`, `Bypass` and the risk classifier | same, applied to `bash` |

The tier's `pruning`, `compact_ceiling`, `edit` and `whole_file_lines` rows, and
`context.compaction_threshold`, `context.idle` and `context.economy`, do not apply while the
profile is on. `/compact` still works. A subagent's channel back to its orchestrator
(`report_status`, `ask_parent`) is kept; a freehand model has no `agent`, `plan` or
`ask_question` tool (it asks in the conversation) and reaches MCP servers through `pled mcp` in
`bash`.

## Trade-off

Everything goes through the shell, so a file edit made with `sed`, `perl`, a heredoc or a script
skips what the native `edit` tool gives: the hash-anchored check that the file is still what the
model read, the file ledger, and the diff in the **Changes** panel (it shows nothing for shell
edits). Use git to see what a freehand session changed. Nothing snapshots the tree before and
after a command yet.

Not measured by us: the numbers behind the idea are FreeHand's own, on their benchmarks. Our
benchmark has not yet compared the profile with the default one.
