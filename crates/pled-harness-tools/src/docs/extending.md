# Extending pled

Hooks, style-guard rules, plugins.

## Hooks
Shell commands in `config.toml`:
```toml
[[hooks.pre_tool_use]]
matcher = "^(edit|write)$" # regex on tool name; empty or .* = all
command = "./scripts/guard.sh" # runs in session cwd
timeout_secs = 10 # default 10
```
Unix uses `sh -c`; Windows uses `%COMSPEC%` (default `cmd.exe`) `/s /c`.
Events: `hooks.pre_tool_use` (exit 2 blocks, stderr is tool error; other nonzero warns; timeout/spawn fails open), `hooks.post_tool_use` (notice only), `hooks.session_start`, `hooks.session_end`, `hooks.notification` (fire-and-forget).
Env: `PLED_HOOK_EVENT`, `PLED_HOOK_SESSION`, `PLED_HOOK_CWD`, `PLED_HOOK_TOOL`. Stdin JSON: `event`, `session_id`, `cwd`, plus `tool`, `input`, `paths` (absolute), `globs`, `output` (post only). Stderr cap: 4,000 chars. Hook failures never abort turns. Legacy `memory` names (`memory_write`, `memory_recall`, `memory_read`, `memory_list`, `memory_forget`) still match under their old names.

## Style-guard rules
Checked on lines `write`/`edit` add. Hits append `<style-guard>` to the result; `block` also marks an error; `stream` cuts off before writing.
Rule file: `.pled/rules/<name>.md` (project) or `<config>/rules/<name>.md` (global); body is message. Frontmatter: `name`, `languages`, `match`, `unless`, `unless_above`, `scope` (`code`|`any`), `severity` (`warn`|`block`), `mode` (`after_write`|`stream`), `max_per_turn`, `exclude`, `skip_test_code`, `window` (1..=4). Precedence: built-in < global < project.
Built-in packs: Rust, TS/JS, Python, Java, Go (`block` for `dbg!`, `@ts-ignore`, bare `except:`; tests skipped). Rust `unwrap`/`expect` escape: `// INVARIANT: why`.
Keys: `rules.enabled`, `rules.builtin`, `rules.disable`, `rules.stream`.

## Plugins
Claude Code marketplace plugins (`/plugins`, `plugins.marketplace`): pled loads skills and MCP servers (`<plugin>/<server>`, pled://docs/mcp), not their commands/hooks/agents.
Lua/WASM plugins (`plugin.toml`: `name`, `version`, `kind` lua|wasm, `entry`) under `plugins.dirs`: add tools (Confirm-gated, pled://docs/permissions), slash commands, and hooks before `hooks.pre_tool_use`. Limits: `plugins.enabled`, `plugins.wasm_memory_mb`, `plugins.lua_memory_mb`, `plugins.hook_timeout_ms`. Lua sandbox, permissions, API, and `pled plugins check`: pled://docs/lua-plugins.

## Elsewhere
- Custom agent kinds: pled://docs/subagents. Skills/templates: pled://docs/skills.
You may write rule, kind, or skill files when asked; let the user edit `config.toml`.
