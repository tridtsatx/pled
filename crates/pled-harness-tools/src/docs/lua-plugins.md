# Lua plugins

Tightened Lua 5.4 sandbox (`plugin.toml` with `kind = "lua"`, default `main.lua`).

## Sandbox
Only safe stdlibs load (`coroutine`, `table`, `string` without `dump`, `utf8`, `math`). Removed globals: `dofile`, `loadfile`, `load`, `require`, `io`, `os`, `package`, `debug`, `collectgarbage`, `module`, `getfenv`, `setfenv`, `loadstring`. Calls enforce memory limits (`plugins.lua_memory_mb`) and an instruction-count deadline hook (`plugins.hook_timeout_ms`).

## `[permissions]`
All flags default to `false`: `read_file`, `glob`, `config`, `exec`, plus reserved `network`/`env` (no Lua API exposed). Narrowing lists: `allowed_commands` (empty allows any command when `exec = true`), `allowed_paths` (empty restricts to `cwd`), `allowed_config_keys` (empty allows non-secret keys).

## `pled` API
- Always allowed: `pled.toast(msg)`, `pled.status(msg)`, `pled.log([lvl,] msg)` (redacted), `pled.cwd()`, `pled.json.encode(v)` / `decode(s)` (1 MiB cap).
- Permission-gated: `pled.read_file(path)` (256 KiB UTF-8, bounded), `pled.glob(pat)` (no `..`, 512 hits), `pled.config([key])` (secrets redacted), `pled.exec(cmd, args?)` (no shell, minimal env, timeout, 64 KiB/stream).

## Hooks and check
`hooks.pre_tool_call(name, input, targets)` receives `targets.paths` (absolute, normalized), `targets.globs`, and `targets.cwd`.
Validate statically without running Lua: `pled plugins check [DIR]` (skill `adapt-plugin`).
