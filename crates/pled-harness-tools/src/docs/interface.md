# Interface

Tell the user which keys or slash commands to use; you cannot run them.

## CLI
- `pled` — desktop app if available, else TUI. `pled tui` forces the TUI. Both start or attach to the daemon. `pled "<prompt>"` sets the first prompt.
- `pled -s <id>` resumes a session; `pled -c` continues the latest session of this directory (or a new one).
- Flags: `--model provider/model`, `--effort <level>`, `--mode build|auto|plan|bypass`, `-C <dir>`, `--analyze-mode` (enables `/analyze`).
- `pled run "<prompt>"` — headless, one turn. Takes `-s`, `-c`, `--model`, `--effort`, `--mode`, `-C`; `--json` prints events as NDJSON. With `-` or no prompt it reads stdin: `git diff | pled run -c`.
- `pled login [--list | --provider <id>]` — list providers or sign in.
- `pled import` — MCP servers and skills from other agents (`--from`, `--mcp`, `--skills`); a dry run unless `--apply`; `--force` overwrites.
- `pled mcp list|add|remove`, `pled plugins list`, `pled sessions list|delete <id>`.
- `pled daemon status|stop [--force]`, `pled stats [--json]`, `pled serve [--detach]`.
- `pled remote pair|devices|revoke`: pair a phone without a GUI. `pled service install|uninstall|status`: systemd user service on Linux, logon task on Windows.
- `pled acp` — an ACP agent over stdio.

## Sessions
Sessions survive closing the TUI. Nine slots share one connection; an empty slot starts a session in the same directory.

## Slash commands
- `/model` — model palette: model, effort, sign-in; `~$` = a plan model's API price.
- `/effort` — reasoning effort.
- `/mode` — permission mode (pled://docs/permissions).
- `/login` — sign in to a provider (pled://docs/providers).
- `/config` (alias `/settings`) — settings (pled://docs/settings).
- `/keys` — rebind keys.
- `/theme` — color theme.
- `/menu` — the menu hub.
- `/sessions` — pick a session.
- `/remote` — pair a phone.
- `/telemetry` — opt-in usage stats.
- `/reset-usage` — saved ChatGPT usage resets; `confirm` spends one.
- `/new` — fresh session.
- `/clear` — forget the conversation, keep the session.
- `/compact` — compact the context now (pled://docs/context).
- `/instructions` — instruction files; `enable` adds CLAUDE.md etc.
- `/mcp` — MCP servers (pled://docs/mcp).
- `/plugins` — plugins (pled://docs/extending).
- `/import` — import MCP servers and skills.
- `/analyze` — token breakdown.
- `/editor` — edit the prompt in `$EDITOR`.
- `/export [path]` — transcript as markdown.
- `/copy` — the last answer; `/copy code` its last code block.
- `/help` — keys, commands.
- `/quit` — exit the client.
Prompt templates and skills also run as `/<name>` (pled://docs/skills); MCP prompts as `/mcp:<server>:<prompt>`.

## Keys
Defaults; rebind in `/keys` (`keybindings.toml`).
- `shift+tab` or `alt+m` — cycle permission mode (`cycle_mode`).
- `alt+1` … `alt+9` — select agent 1 (main) to 9 (`select_agent_1` … `select_agent_9`).
- `alt+up` / `alt+down` — previous / next agent or task (`prev_agent`, `next_agent`).
- `alt+b` — follow the selected agent (`follow_agent`).
- `ctrl+alt+1` … `ctrl+alt+9` — session slot 1 to 9 (`select_session_1` … `select_session_9`).
- `ctrl+p` — session picker (`session_picker`).
- `alt+p` — model picker (`model_picker`).
- `alt+f` — files touched this session (`files_overlay`).
- `alt+r` — plan and agents (`rail_overlay`).
- `.` on an empty prompt — background tasks (`bg_list`).
- `ctrl+v` — paste an image, else text (`paste_clipboard`).
- `shift+enter` or `alt+enter` — newline (`newline`).
- `ctrl+o` — expand the latest tool output (`expand_output`).
- `ctrl+,` — search (`menu`); `?` on an empty prompt — help (`help`).
- `esc` — close, unfollow; twice stops the turn (`cancel`).
- Not rebindable: `ctrl+c` clears the prompt or interrupts, twice quits when nothing runs; `ctrl+d` on an empty prompt quits.
