---
name: adapt-plugin
description: Port external or legacy plugins to Pled's tightened Lua 5.4 sandbox and validate with `pled plugins check`.
---

# Adapt a Plugin to Pled's Lua Sandbox

Use `"$PLED_EXE"` (`pled` may not be on `PATH`). Pled runs Lua 5.4 plugins in a least-privilege sandbox; scripts that assume `io`, `os`, `require`, `load`, or unrestricted shell access fail validation or error at runtime.

## 1. Check the plugin directory first
```bash
"$PLED_EXE" plugins check path/to/plugin
```
Fix every `error` and review every `warning` before loading the plugin. The check compiles all `.lua` files statically without executing them.

## 2. Manifest (`plugin.toml`)
Declare `name`, `version`, `kind = "lua"`, optional `entry` (default `main.lua`), and minimal `[permissions]`:

```toml
name = "my-plugin"
version = "0.1.0"
kind = "lua"
entry = "main.lua"

[permissions]
read_file = true
glob = false
config = false
exec = false
allowed_paths = []
allowed_commands = []
allowed_config_keys = []
```
- All flags default to `false`. Do not set `network` or `env` — no Lua API is exposed for them.
- Keep `allowed_paths` relative to `cwd` (empty restricts to `cwd`).
- When `exec = true`, list exact command names in `allowed_commands` (no whitespace or shell pipelines).

## 3. Port Lua API calls
Removed globals: `dofile`, `loadfile`, `load`, `loadstring`, `require`, `io`, `os`, `package`, `debug`, `collectgarbage`, `module`, `getfenv`, `setfenv`, `string.dump`.
Safe stdlibs kept: `coroutine`, `table`, `string` (minus `dump`), `utf8`, `math`.

Replacements:
- `io.open(p):read("*a")` -> `pled.read_file(p)` (requires `read_file = true`, max 256 KiB UTF-8, bounded to `allowed_paths`/`cwd`).
- Directory scans -> `pled.glob("src/**/*.lua")` (requires `glob = true`, relative only, no `..`, max 512 matches).
- `os.execute(...)` / `io.popen(...)` -> `pled.exec(cmd, { "arg1", "arg2" })` (requires `exec = true`, no shell, minimal env, timeout, max 64 KiB/stream). Returns `{ ok, code, stdout, stderr, truncated }`.
- `require("json")` -> `pled.json.encode(v)` / `pled.json.decode(s)` (1 MiB cap).
- Logging/UI -> `pled.toast(msg)`, `pled.status(msg)`, `pled.log([level,] msg)` (secrets redacted), `pled.cwd()`.
- Config reads -> `pled.config("section.key")` or `pled.config()` (requires `config = true`, secrets redacted, scoped by `allowed_config_keys`).
- Multi-file `require`: inline modules into `main.lua` (stay under 1 MiB per file, 64 `.lua` files, 16 MiB / 256 files total).

## 4. Update hooks
`hooks.pre_tool_call(name, input, targets)` receives `targets.paths` (absolute normalized paths), `targets.globs`, and `targets.cwd`. Always judge `targets.paths` and `targets.globs` instead of assuming `input.path`. Return `"continue"`, `{ deny = "reason" }`, or `{ modify_input = tbl }`.

## 5. Limits & re-check
Keep scripts fast (instruction-count hook enforces `plugins.hook_timeout_ms`) and small (`plugins.lua_memory_mb`). Avoid symlinks escaping the plugin dir. Re-run:
```bash
"$PLED_EXE" plugins check path/to/plugin
```
Finish only when exit code is `0` with no unintended warnings.
