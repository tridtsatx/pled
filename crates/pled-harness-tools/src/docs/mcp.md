# MCP servers

## Config
`[mcp.servers.<name>]` in `config.toml`:
- `command`, `args`, `env` — a stdio server.
- `url`, `headers` — a Streamable HTTP server; a non-empty `url` wins over
  `command`.
- `enabled` (default true).
- `lazy` (default true) — start on the first tool call; until then its tools
  come from the schema cache (`~/.cache/pled/mcp/<server>.json`). With no cache
  yet, or `lazy = false`, it starts when the tool list is built.
- `timeout_secs` (default 60, `0` = 60) — handshake and per-request timeout.
- `mode` (`auto`, `tools`, `cli`; default `mcp.mode`), `description` (its line
  in the cli index) — see "Servers in cli mode".

Pool-wide: `mcp.mode` (default `auto`), `mcp.cli_threshold_tokens` (2000),
`mcp.idle_timeout_secs` (default 300, `0` never) stops an idle server;
the next call restarts it. `mcp.sampling` (default true) lets a server ask the
session model for a completion, capped at `mcp.sampling_max_tokens` (2048).
Added or changed servers and `mcp.*` settings apply after a daemon restart.

Plugin servers: `<plugin>/<server>` (pled://docs/extending). Shared stdio
servers inherit the daemon's cwd, not the session's: pass absolute paths.
HTTP has no local server cwd.

## Tools you get
- `<server>__<tool>` per server tool. Characters outside `A-Za-z0-9_.:-` become
  `_` (a plugin server `gh/github` gives `gh_github__<tool>`); a leading digit,
  dot, colon or dash gets a `_` prefix.
- `<server>__resource` (`uri`) for a server that has resources.
- Server prompts are not tools: the user runs them as `/mcp:<server>:<prompt>`.

A server tool asks permission like a Confirm command: Build and Auto ask, Plan
denies, Bypass allows; a rule naming the tool (`github__create_issue`) can
allow or deny it (pled://docs/permissions). Reading a resource does not ask.
Output is capped like any tool output. Secret-named `env` and `headers` values
of configured servers are redacted from all output. Zero-data-retention denies
every MCP tool (`zdr_blocked: …`).

The user removes one tool from your schema with `[tools.<name>] enabled = false`
in `config.toml` (the full `server__tool` name; after a restart).

## Servers in cli mode
CLI mode omits schemas; with `bash`, the prompt can list servers and tool counts.
`auto` switches above `mcp.cli_threshold_tokens`. For any enabled server:
- `pled mcp list` — servers and tool counts.
- `pled mcp describe <server>` lists its tools; `describe <server> <tool>` gives
  the parameters, types and a call line. Describe before the first call.
- `pled mcp call <server> <tool> --json '{...}'`; for long arguments the JSON
  goes through a quoted heredoc (`<<'EOF'`). No arguments means `{}`.
Run each call as its own command: alone it asks permission as the native
`server__tool` does (rules, Plan, ZDR above); in a chain, pipe or script it is
one Confirm shell command. `list` and `describe` ask nothing. Text prints,
capped like any output (longer text is also saved whole). Images, audio and
resources are saved to files in a per-session directory and their paths printed:
`read` them.
A tool error prints its text and exits 1.

## Managing
The user manages servers, not you:
- `/mcp` — status; enable, disable or restart a server (immediate).
- `pled mcp list` (outside a session), `pled mcp remove <name>`, and
  `pled mcp add <name> --cmd "<command line>"` or `--url <url>`, with
  `--header K=V`, `--env K=V`, `--lazy` / `--no-lazy` — edit `config.toml`.
- `/import`, or `pled import` with `--from <source>` (claude, codex, opencode,
  cursor, gemini, vscode, all; default all), `--mcp` or `--skills` only,
  `--apply` (else dry run), `--force` (overwrite conflicts).

Never read `config.toml` for env or headers: they may hold tokens. Give the
user the TOML or `pled mcp add` command.
