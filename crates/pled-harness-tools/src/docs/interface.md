# Interface

Tell the user which GUI controls or slash commands to use; you cannot run them.

## CLI
- `pled` — desktop GUI (requires a display); `pled "<prompt>"` sets the first prompt.
- `pled -s <id>` resumes a session; `pled -c` continues the latest session of this directory (or a new one).
- Flags: `--model provider/model`, `--effort <level>`, `--mode build|auto|plan|bypass`, `-C <dir>`.
- `pled run "<prompt>"` — headless, one turn; no display required. Takes `-s`, `-c`, `--model`, `--effort`, `--mode`, `-C`; `--json` prints events as NDJSON. With `-` or no prompt it reads stdin: `git diff | pled run -c`.
- `pled login [--list | --provider <id>]` — list providers or sign in.
- `pled import` — MCP servers and skills from other agents (`--from`, `--mcp`, `--skills`); a dry run unless `--apply`; `--force` overwrites.
- `pled doc check <in.xml>` / `pled doc build <in.xml> -o out.docx|pptx|xlsx` — make Office files from an XML description (skill `office-documents`).
- `pled mcp list|add|remove`, `pled plugins list`, `pled sessions list|delete <id>`.
- `pled daemon status|stop [--force]`, `pled stats [--json]`, `pled serve [--detach]`.
- `pled remote pair|devices|revoke` (`remote.allowed_roots`). `pled service install|uninstall|status`: user service or logon task.
- `pled bugreport [--dry-run]`, `pled feedback [--dry-run]` — privacy-checked anonymous reports.
- `pled acp` — an ACP agent over stdio.

## Sessions
Sessions survive closing the GUI. Select them from the sidebar or session picker; open folders to start work in another directory.

## Slash commands
- `/model` — model palette: model, effort, sign-in; `~$` = a plan model's API price.
- `/effort` — reasoning effort.
- `/mode` — permission mode (pled://docs/permissions).
- `/login` — sign in to a provider (pled://docs/providers).
- `/config` (alias `/settings`) — settings (pled://docs/settings).
- `/keys`, `/help` — keyboard shortcuts.
- `/theme` — appearance settings.
- `/menu` — command palette.
- `/sessions` — pick a session.
- `/remote` — pair a phone.
- `/telemetry` — opt-in usage stats.
- `/bug [text]` — anonymous bug report with privacy check.
- `/feedback [text]` — anonymous suggestion or improvement.
- `/reset-usage` — saved ChatGPT usage resets; `confirm` spends one.
- `/new` — fresh session.
- `/clear` — forget the conversation, keep the session.
- `/compact` — compact the context now (pled://docs/context).
- `/instructions` — instruction files; `enable` adds CLAUDE.md etc.
- `/mcp` — MCP servers (pled://docs/mcp).
- `/plugins` — plugins (pled://docs/extending).
- `/import` — import MCP servers and skills.
- `/export [path]` — transcript as markdown.
- `/quit` — exit the client.
Prompt templates and skills also run as `/<name>` (pled://docs/skills); MCP prompts as `/mcp:<server>:<prompt>`.

## GUI keys
Ctrl below means Cmd on macOS. `/keys` shows the full shortcut sheet.
- `ctrl+k` or double Shift — command palette.
- `alt+m` — model picker; `alt+e` — cycle reasoning effort.
- `ctrl+n` — new session; `ctrl+p` — session picker; `ctrl+o` — open folder.
- `ctrl+1` … `ctrl+9` — session slot; `ctrl+tab` / `ctrl+shift+tab` — next / previous session.
- `ctrl+,` — settings; `ctrl+/` — keyboard shortcuts.
- `ctrl+b` — sidebar; `ctrl+alt+b` — plan and agents rail.
- `ctrl+alt+c` — context view and token breakdown.
- `ctrl+f` — transcript search; `ctrl+g` — go to message.
- `ctrl+shift+o` — expand the latest tool output.
- `ctrl+r` — retry the turn; `ctrl+l` — clear the conversation.
- `ctrl+v` or drag-and-drop — attach images, files or folders; the model gets a reference and reads the file itself. A remote window uploads files (100 MB each). `shift+enter` — newline.
- `esc` — close overlays; twice stops the turn.
- `ctrl+q` — quit the standalone desktop app.
