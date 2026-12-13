# MCP servers

## Config
User config: `[mcp.servers.<name>]` in `config.toml`; a non-empty URL selects
Streamable HTTP over stdio. Servers default enabled/lazy: cached schemas avoid
startup; missing cache triggers discovery. Request timeout: 60 s (`0` = 60).
Idle timeout: 300 s (`mcp.idle_timeout_secs = 0` disables it); next use restarts.
Sampling defaults on, capped at 2048 tokens (`mcp.sampling_max_tokens`).
Server definitions and `mcp.*` config changes need a daemon restart.
Plugins add `<plugin>/<server>` (pled://docs/extending).
Never read server env/headers: they may hold tokens.

## Sandbox and shared processes
Shared stdio servers inherit the daemon's cwd, not the session's; under an
enforced sandbox they use the cache's `mcp-work` instead. Pass absolute paths.
Policy uses global `[sandbox]` only; project grants cannot widen it.
Grant project/toolchain access via `sandbox.allow_read` / `sandbox.allow_write`.
Commands and stdio share OS support/degradation rules
(pled://docs/sandbox): unavailable runner means unconfined `default`, refused
`strict`. Allowlisted stdio uses its own proxy.
A live sandbox-policy change retires running stdio servers and cancels starts
under the old policy. Their next use starts under the new one; in-flight calls
can fail. Tool calls are not automatically replayed: a failed reply does not
prove no side effect occurred. Inspect the result before manually retrying.
HTTP servers run through the daemon's HTTP client, not the OS sandbox or its
network allowlist; changing the stdio sandbox leaves HTTP connections alone.
Permissions and ZDR still apply.

## Native tools
`<server>__<tool>` names replace non-`A-Za-z0-9_.:-` characters with `_`;
an initial digit, dot, colon or dash gets `_` prefixed.
Resources use `<server>__resource`; prompts run as `/mcp:<server>:<prompt>`.
Calls use Confirm: Build/Auto ask, Plan denies, Bypass allows; named rules
allow/deny (pled://docs/permissions). Resource reads do not ask.
ZDR denies MCP tools. Output is capped; configured secret env/header values
are redacted. `[tools.<name>] enabled = false` removes a native schema after
restart (use the full `server__tool` name).

## CLI access
`auto` switches a server to CLI when its schemas exceed
`mcp.cli_threshold_tokens` (default 2000); explicit server mode overrides
`mcp.mode`. CLI servers omit native schemas. Without `bash` they are listed
as unavailable. Discovery and availability changes replace the index in
`<state_update>` without rewriting the prefix. Use the latest update or
`pled mcp list`. Compaction and `/clear` refresh the prefix.

Run through `bash`, including inside a working sandbox:
- `pled mcp list` — enabled servers, modes and cached counts (unknown is possible).
- `pled mcp describe <server>` or `pled mcp describe <server> <tool>` — discover
  tools/parameters; describe before calling.
- `pled mcp call <server> <tool> --json '{...}'` — call; JSON can instead come
  from stdin via a quoted heredoc. Empty input means `{}`.

These session commands contact the existing daemon/pool using the inherited
session and endpoint, without loading config or starting another daemon.
Run a call alone for native-tool permission rules; a chain, pipe or script
is one Confirm shell command. List/describe ask no permission, but describe
may start a server. CLI access is not limited to CLI-mode servers.
Long text and binary results are saved to session files; paths print for `read`.
Tool errors exit 1.

## Managing
Only the user manages servers:
- `/mcp` — status; immediate enable, disable, restart.
- Outside a session, `pled mcp list` reads config.
- `pled mcp add <name> --cmd "<command line>"` (or `--url <url>`) and
  `pled mcp remove <name>` edit config.
- `/import` or `pled import` — see pled://docs/interface.
