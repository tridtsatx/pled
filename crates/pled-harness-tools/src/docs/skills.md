# Skills

## What a skill is
A directory with `<root>/<name>/SKILL.md`. Optional `---` frontmatter reads only `name:` (default: directory name) and `description:` (default: empty).

## Where skills are found
- Global: `skills/` in the config dir, or `skills.dirs` instead; then marketplace plugins' `skills/` dirs. New global skills require a daemon restart.
- Project: `.pled/skills/`, then `.claude/skills/`, under the working directory. `skill_search` and `skill` see file changes on each call (no restart); the prompt listing stays frozen.
- Shadowing by name: project over global, `.pled/skills` over `.claude/skills`, earlier global dirs first. Within a root the first directory in sorted order wins.
- `skills.enabled = false` removes `skill`, `skill_search` and the list.

## Which skills the prompt lists
The list is a snapshot per agent, refreshed after compaction or `/clear`, not after each turn or skill load (pled://docs/context).
- If all skills fit, all are listed. Otherwise selection prioritises `skills.pinned`, project pins, then `skills.auto_pinned` most-loaded skills; displayed entries are sorted by name.
- `skills.listing_budget_tokens` (default 600) estimates characters / 4, including the omitted-count footer; `skills.max_listed` also applies. A tiny budget can suppress even the footer.
- The section appears only when `skill` is offered (directly or lazily); the search footer also needs `skill_search`.
- `skill_search` finds live matches by name, description and headings (lexical, with reasons); load one with `skill`.
- Bundled skills (e.g. `office-documents`) are not listed unless pinned; `skill_search` finds them.
- `skills.disabled` hides a skill everywhere, even a project's skill of that name.
- `.pled/skills.toml` accepts `pin`/`disable` lists for this project; it cannot undo global disables, raise budgets or add dirs. Unknown keys or over 16 KiB reject it with a warning.

## How you use them
- Load a matching skill with `skill` if available. A body up to `skills.inline_bytes` (default 4096), or without headings, comes whole, capped at `skills.max_body_bytes` (default 16384). Larger bodies give front matter and an outline: request a heading to load that section. Content is scanned and bounded, not made trustworthy.
- Shake never stubs a `skill` result, but a later summary can fold it. Use `skill`, not `read`, for `SKILL.md`.

## The user's side
- GUI `/<skill> [task]` asks you to load and follow it.
- `/name` precedence: built-in, plugin/MCP prompt, template, skill. Built-in names shadow skills.
- `pled import --skills` (or `/import`) imports other agents' skills; dry run without `--apply`.

## Prompt templates
Client-expanded Markdown slash commands; you see only the resulting message.
- `.pled/commands/`, `.claude/commands/`, then config-dir `commands/`: `/<file stem> [args]`. First name wins; whitespace in a stem is skipped.
- Popup: `description:` (else first body line) and `argument-hint:`.
- `$ARGUMENTS` expands all args; `$1`…`$9` individual words. Missing words are empty; unused args are appended.
- Over 64 KiB is refused. New templates work immediately; `init.md` overrides built-in `/init`.

## Writing a skill
When the user asks for one, write `.pled/skills/<name>/SKILL.md` in the project:
```
---
name: <name>
description: <one line: when to use it>
---
<instructions>
```
Use a specific description for discovery. The user manages global skills in the config dir; give the path rather than writing there.
