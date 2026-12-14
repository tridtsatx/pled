# Extending pled

Hooks, style-guard rules, plugins.

## Hooks
Shell commands in `config.toml`, one table per rule:
```toml
[[hooks.pre_tool_use]]
matcher = "^(edit|write|multi_edit)$"  # regex on the tool name; empty or .* = all
command = "./scripts/guard.sh"         # Unix example; runs in the session cwd
timeout_secs = 10                      # default 10
```
Commands use `sh -c` on Unix; Windows uses `%COMSPEC%` (default `cmd.exe`)
with `/s /c`, not the embedded shell. Use Windows syntax there.

Events:
- `hooks.pre_tool_use` — before a tool call. Exit 2 blocks the call; its stderr
  is your tool error. Another nonzero exit only warns; a timeout or spawn
  failure allows the call (fail-open).
- `hooks.post_tool_use` — after the call; a failure shows a notice, never blocks.
- `hooks.session_start` (on the session's first turn), `hooks.session_end`,
  `hooks.notification` (permission prompts and questions) — fire and forget.

Env: `PLED_HOOK_EVENT`, `PLED_HOOK_SESSION`, `PLED_HOOK_CWD`,
`PLED_HOOK_TOOL`. Stdin JSON: `event`, `session_id`, `cwd`, and for tool
events `tool`, `input`, `paths` (every file the call names, absolute), `globs`
(an `edit` across files), `output` (post only). Stderr is capped at 4,000 chars.
A hook failure never aborts a turn. The tool `memory` has `write`, `recall`, `list`
and `forget` actions that were separate tools (`memory_write`, `memory_recall`,
`memory_read`, `memory_list`, `memory_forget`): a matcher or a Lua/WASM hook written
for those names still sees the call under its old name.

## Style-guard rules
Checked on the lines `write`, `edit` and `multi_edit` add. A hit appends a
`<style-guard>` block with the fix to the tool result: the file is already
written, so fix it. Severity `block` also marks the result as an error. A
`stream` rule can cut a call short while it streams; then nothing is written and
the rule is your tool error.

A rule is a markdown file, `.pled/rules/<name>.md` (project) or
`<config>/rules/<name>.md` (global); the body is the message. Frontmatter:
`name` (same name overrides), `languages` (extensions), `match` (regex on each
added line), `unless`, `unless_above`, `scope` (code|any; code blanks comments
and strings), `severity` (warn|block), `mode` (after_write|stream),
`max_per_turn`, `exclude` (path patterns), `skip_test_code`, `window` (1..=4
lines). Precedence: built-in < global < project; edits apply within seconds.

Built-in packs by extension: Rust, TypeScript/JavaScript, Python, Java, Go;
`block` only for clear defects (`dbg!`, `@ts-ignore`, bare `except:`), test
files skipped. Rust's `unwrap`/`expect` rule is escaped with
`// INVARIANT: why`.

`[rules]` in `config.toml`: `rules.enabled`, `rules.builtin` (packs on),
`rules.disable` (rule names removed from every layer), `rules.stream` (allow
`stream` rules); all default on, `disable` empty.

## Plugins
Marketplace plugins in the Claude Code layout: the user runs `/plugins` to browse,
install and remove (`plugins.marketplace`). pled wires their skills
(`<plugin>/skills/*/SKILL.md`) and MCP servers (as `<plugin>/<server>`, see
pled://docs/mcp). Their commands, hooks and agents are not run; pled says so.

Lua and WASM plugins: a directory with `plugin.toml` (`name`, `version`,
`kind` lua|wasm, `entry`, default `main.lua` / `main.wasm`) under
`plugins.dirs` (default `~/.config/pled/plugins`). They can add tools
(gated like Confirm commands, see pled://docs/permissions), slash commands, and
hooks that deny or rewrite a tool call before `hooks.pre_tool_use` runs. Limits:
`plugins.enabled`, `plugins.wasm_memory_mb`, `plugins.lua_memory_mb`,
`plugins.hook_timeout_ms`.

## Elsewhere
- Custom agent kinds (`.pled/agents/<name>.md`): pled://docs/subagents.
- Skills and prompt templates: pled://docs/skills.

You may write a rule, kind or skill file when the user asks. `config.toml` is
the user's: name the keys and let them edit it.
