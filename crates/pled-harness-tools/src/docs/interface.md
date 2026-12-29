# Interface

Tell the user which GUI controls or slash commands to use; you cannot run them.

## CLI
- `pled [prompt]` — desktop GUI (needs display); `-s <id>` resumes, `-c` continues cwd's latest. Flags: `--model provider/model`, `--effort`, `--mode build|auto|plan|bypass`, `-C <dir>`.
- `pled run [prompt|-]` — headless (omitted/`-` reads stdin). Adds `--json`, `--max-turns`, `--max-budget-usd`, `--timeout`, `--attach`, `--output-schema`, `--profile`, `--freehand`.
- `pled image|video "<prompt>"` — generate media (`--model`, `--size`, `--aspect-ratio`, `--count`/`--duration`, `--ref`, `--out`, `--json`).
- `pled login [--list | --provider <id>]` — sign in or list providers.
- `pled import [--from ...] [--mcp] [--skills] [--apply] [--force]` — import MCP servers and skills (dry run by default).
- `pled doc check|build <in.xml> [-o out.docx|pptx|xlsx]` (skill `office-documents`).
- `pled mcp list|add|remove|auth|logout`, `pled plugins list|check [DIR]`, `pled sessions list|delete <id>`.
- `pled daemon status|stop [--force]`, `pled stats [--json]`, `pled serve [--detach]`, `pled acp`.
- `pled remote pair|devices|revoke` (`remote.allowed_roots`). `pled service install|uninstall|status`.
- `pled bugreport|feedback [--dry-run]` — privacy-checked anonymous reports.

## Sessions
Sessions survive closing the GUI; pick them from the sidebar or picker, or open another folder.

## Slash commands
- `/model`, `/effort`, `/mode` (pled://docs/permissions), `/login` (pled://docs/providers), `/config` (`/settings`, pled://docs/settings).
- `/keys`, `/help`, `/theme`, `/menu`, `/sessions`, `/remote`, `/telemetry`.
- `/usage` — cost and quota overview; `/reset-usage` — ChatGPT usage resets (`confirm` spends one).
- `/copy` — copy last reply or selection.
- `/bug [text]`, `/feedback [text]` — anonymous reports with privacy check.
- `/new`, `/clear`, `/compact` (pled://docs/context), `/instructions` (`enable` adds CLAUDE.md etc.).
- `/mcp` (pled://docs/mcp), `/plugins [adapt]` (pled://docs/extending, pled://docs/lua-plugins), `/import`, `/export [path]`, `/quit`.
Skills/templates run as `/<name>` (pled://docs/skills); MCP prompts as `/mcp:<server>:<prompt>`.

## GUI keys
Ctrl = Cmd on macOS; `/keys` lists all.
- `ctrl+k` / double Shift: palette. `alt+m`: model. `alt+e`: effort.
- `ctrl+n`: new; `ctrl+p`: sessions; `ctrl+o`: folder; `ctrl+1..9` / `ctrl+tab`: switch.
- `ctrl+,`: settings; `ctrl+/`: keys; `ctrl+b`: sidebar; `ctrl+alt+b`: rail; `ctrl+alt+c`: context.
- `ctrl+f`: search; `ctrl+g`: jump; `ctrl+shift+o`: expand output; `ctrl+r`: retry; `ctrl+l`: clear.
- `ctrl+v` / drop: attach files (100 MB remote). `shift+enter`: newline. `esc`: close (2x stops). `ctrl+q`: quit.
