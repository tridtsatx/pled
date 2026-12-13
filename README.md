<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/pled-wordmark-dark.svg">
  <img src="assets/pled-wordmark-light.svg" alt="Pled" height="72">
</picture>

<h1>Pled Harness</h1>

**Pled your case, not your wallet.**<br>
A coding agent written in Rust: a terminal UI and a desktop app share one background daemon.

[pled.sh](https://pled.sh) · [Docs](crates/pled-harness-tools/src/docs) · [Pled IDE](https://pled.sh/ide)

[![crates.io](https://img.shields.io/crates/v/pled-harness)](https://crates.io/crates/pled-harness)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)<br>
![Linux: preview](https://img.shields.io/badge/Linux-preview-d6dcaa?logo=linux&logoColor=white)
![macOS: preview](https://img.shields.io/badge/macOS-preview-d6dcaa?logo=apple&logoColor=white)
![Windows: beta](https://img.shields.io/badge/Windows-beta-a7b67f)

</div>

<br>

<img src="web/pled/public/shots/desktop-session.webp" alt="The Pled Harness desktop app: a finished turn with edits, a test run and the Activity panel with changes and context" width="100%">

## What it is

Pled Harness is the agent on its own. A background daemon owns every session; the terminal UI
(ratatui) and the desktop app (GPUI) are clients that attach to it. Close the window and the work
goes on. Reattach from either one and the transcript is still there.

It is one edition of Pled. The other, [Pled IDE](https://pled.sh/ide), is an
editor with the same agent built in, using the same daemon, keys and sessions.

Both are free, with no paid tier and no account. Pled talks to providers directly with your keys,
so you pay their price and nothing on top.

## Install

Linux (x86_64) and macOS (Apple Silicon), preview:

```sh
curl -fsSL https://pled.sh | sh
```

The script picks the build for your CPU and libc, checks its sha256 and adds a launcher entry. It
never asks for sudo. On macOS it installs `Pled Harness.app` from the published `.dmg` and links the
binary into your bin dir. Builds and checksums are also listed at
[pled.sh/download](https://pled.sh/download/).

```sh
curl -fsSL https://pled.sh | sh -s -- update      # newest build over the installed one
curl -fsSL https://pled.sh | sh -s -- --peek      # read the script first
curl -fsSL https://pled.sh | sh -s -- --build     # build from source instead
curl -fsSL https://pled.sh | sh -s -- uninstall   # remove it (--purge also deletes its data)
```

With Cargo, once the crates are published:

```sh
cargo install pled-harness
```

Windows (beta), in PowerShell, no admin:

```powershell
irm https://pled.sh | iex
```

It installs `%LOCALAPPDATA%\Programs\Pled\pled.exe`, adds it to your user PATH and the Start menu,
and registers it in Installed apps. The daemon, the desktop app, the terminal UI and the shell tool
all run natively. The shell uses rush-p, our bash-compatible brush fork, with common utilities built
in; no Git Bash or WSL is needed. It supports background jobs (`&`, `$!`, `jobs`, `disown`), `wait`
and process substitution (`<(…)`, `>(…)`). Signals are emulated within the shell: traps, one `CHLD`
notification per completed child, signals during a blocking `read`, and `kill 0` for its group
(distinct from the existence probe `kill -0 PID`). A builtin writing to a closed pipe raises
emulated `SIGPIPE`. Final output is capped at 1 MiB per stream per command, with a truncation marker;
pipeline data, file redirections and command substitution have separate handling. This is not full
Bash or POSIX job control: stop/resume signals are unsupported, and arbitrary native Windows
programs cannot receive Unix signals. Details and WSL2 setups are at [pled.sh/windows](https://pled.sh/windows).

The binary is `pled`, with a `pled-harness` link.

## Quick start

```sh
pled                      # the desktop app, or the TUI when there is no display
pled tui                  # the terminal UI
pled "fix the flaky test" # start with a prompt
pled -c                   # continue the latest session in this directory
pled -s ses_abc123        # resume a session
pled run --json "…"       # headless, one turn, events as NDJSON
git diff | pled run -c    # prompt from stdin, into the latest session
```

`/login` signs in to a provider, by OAuth or a pasted key, and `/model` picks the model. Free models
are in the list with no key at all. Settings live in `~/.config/pled/config.toml`; `/config` edits
them from inside the app.

To hand a working setup to a friend, `pled setup create` writes a file with your key (optionally
passphrase-encrypted), and `pled setup <file or https URL>` applies it on the other machine after
showing what will change.

## Features

**Sessions and agents**

- The daemon holds the sessions. Nine slots (`ctrl+alt+1`…`9`) switch conversations over one connection.
- Subagents run in parallel and show up in the rail with the plan and background tasks. The main
  agent can message a running one, and a blocked one can ask its parent.
- A file ledger tracks who read and wrote each path, so agents sharing one working tree do not
  silently overwrite each other's lines.
- Long commands move to the background on their own. `cron` runs a prompt on a schedule, `monitor`
  waits for a condition, and nothing blocks a turn.
- The model can ask you a question with real options, one marked as recommended.

**Editing and reading code**

- Hashline edits: `read` returns lines as `LINE#HASH| text`, and `edit` names those anchors instead
  of retyping text. A stale anchor rejects the edit with fresh context.
- Smart read: a long source file comes back as a tree-sitter outline; a single symbol or a line
  range can be read in full.
- Style guard rules for Rust, TypeScript and JavaScript, Python, Java and Go flag a bad pattern as
  it is written, and you can add your own as markdown files.
- Common text utilities (`wc`, `sort`, `sed`, `jq`, `diff`, `tree`, …) run in-process, with no shell.

**Control and safety**

- Four permission modes: build, auto, plan and bypass. A tool that cannot be classified asks; it
  never assumes.
- Every edit can be shown as the diff it will make, with a plain-language reason for the request.
- An OS sandbox for commands, tasks and MCP servers (bubblewrap on Linux, Seatbelt on macOS):
  writes stay in the project, secrets stay hidden, and the network can be cut to a domain
  allowlist (`/sandbox`, Settings › Sandbox).
- Resource limits keep the machine usable: a memory reserve, lower CPU priority for spawned
  commands, and a soft stop for the largest runaway process tree.
- An automatic, local content scanner cleans skill text and memory shown to the model: it removes
  hidden controls, defuses fake prompt wrappers, cuts overlong lines and visibly flags suspicious
  instructions rather than deleting them. These are heuristics, not a prompt-injection guarantee;
  review third-party skills before trusting them.
- Compaction summarises old turns when the context fills, and a context view shows what each part
  costs.

**Extending it**

- MCP servers, and a plugin marketplace in the Claude Code layout (`/plugins`).
- Skills and prompt templates from `.pled/` and `.claude/` directories. When the prompt's skill list
  does not cover the task, the agent can use `skill_search` to rank installed skills by name,
  description and headings, then load one with `skill`. Search is local BM25, not semantic search
  or a marketplace download, and returns at most ten matches with reasons.
- `pled import` brings over MCP servers and skills from Claude Code, Codex, OpenCode, Cursor,
  Gemini CLI and VS Code.
- Instruction files: `AGENTS.md` and `PLED.md` by default; `CLAUDE.md`, `GEMINI.md` and the
  Cursor, Cline, Copilot, Windsurf and Codex rule files can be switched on (`/instructions enable`,
  or `[context] instruction_files` in the config).
- Global and per-project memory (SQLite with full-text search), with optional semantic recall
  through a provider's embeddings or a small local model (`pled memory download`).
- `pled acp` runs it as an Agent Client Protocol agent for editors that speak it.

**Light on your machine**

- One Rust binary, no runtime to install.
- Nothing ticks while a session waits for you: the daemon runs no timers in idle.
- Desktop themes are TOML files that reload as you save them, and every key binding is rebindable.

## Providers and models

Each built-in provider works with no config entry: export its key, or run `/login <id>`.

| | Providers |
|---|---|
| Subscriptions and plans | ChatGPT (`openai`), Claude subscription through your own `claude` CLI (`claude-sub`), Kimi Code, Z.AI coding, OpenCode Go, MiniMax, Alibaba and other coding plans |
| APIs | OpenAI, Anthropic, OpenRouter, Gemini, Devin, DeepSeek, xAI, Groq, Cerebras, Mistral, Together, Fireworks, DeepInfra, Hugging Face, and more |
| Free | the OpenCode free tier, always present |
| Local | Ollama, LM Studio |

Any other OpenAI-compatible server is a few lines in `~/.config/pled/providers.toml`:

```toml
[providers.vllm]
base_url = "http://gpu-box:8000/v1"
api_key_env = "VLLM_API_KEY"
catalog = true   # list models from GET /models
```

The model palette shows each model's window, speed and price, and lets you switch model and
reasoning effort in the middle of a session. Providers can go through an HTTP or SOCKS proxy, and
a zero-data-retention mode restricts conversation content to routes you marked as ZDR-capable.

## Fusion

In `/model`, choose **Fusion** under Devin, pick the **Lead** and **Sidekick**, and apply the pair.
The lead plans, decides and reviews; `delegate` hands narrow tasks to one persistent sidekick,
whose context survives follow-up delegations. Questions return to the lead; after two consecutive
failed sidekick runs, new delegation pauses until your next message and the lead takes over.

This team mode currently requires Devin, both models on that provider, and zero-data-retention
mode off. It is rule-based delegation, not automatic per-token model routing, and using two models
does not guarantee lower cost. Turn Fusion off in the model picker to stop the sidekick and keep
working on the lead's model.

There is also a separate per-turn pipeline: set **Fusion** in `/config` to
`provider/model -> provider/model` (planner first, implementer second). Saved as `[ui.fusion]`, it
uses a read-only planner and passes its plan to the implementer on main-agent turns only. The
routes must differ; a failed planner falls back to the session's selected model. Clear the setting
to disable it. The Devin team mode takes precedence, so the two pipelines do not stack.

## Remote control from a phone

Pair a phone once and steer your sessions from anywhere:

```sh
pled remote pair      # shows a QR code and a pairing code
pled remote devices   # list paired devices
pled remote revoke <name>
```

The desktop app does the same under Settings, Remote, and the TUI with `/remote`. The daemon and the
phone both connect out to a relay, which forwards bytes it cannot read: sessions are end-to-end
encrypted with Noise, and the pairing code pins the host's key. The public relay is
`wss://rc.pled.sh/v1/relay`. The relay is open source in this repository, and
[running your own](https://pled.sh/relay) takes one binary or one Docker image. An Android client
is in development.

## Privacy and telemetry

Two separate switches, both in Settings, Privacy.

- **Usage reports are off by default.** Turned on, Pled Harness sends one small report about once a
  day: counts of turns and tool calls per model and tool, error kinds, crash locations and coarse
  system facts. Never prompts, code, paths, commands, keys or your address. Each report is keyed by a
  random id with its own page, where you can see and delete everything stored.
- **The active-install count is on by default.** While you use the app, at most once an hour, it
  sends one random token that changes every UTC day, and nothing else. It feeds the "active today"
  number on pled.sh. One switch turns it off:

```toml
[telemetry]
heartbeat = false
```

The full list of what is sent and kept is at [pled.sh/telemetry](https://pled.sh/telemetry).

## Building from source

You need Rust 1.100 or newer and a C and C++ compiler. The desktop app depends on our GPUI fork and
the embedded shell on our brush fork, both checked out next to this repository:

```sh
git clone https://github.com/tridtsatx/pgpui.git
git clone https://github.com/tridtsatx/rush-p.git
git clone https://github.com/tridtsatx/pled.git
cd pled
cargo build --release -p pled-harness
install -m755 target/release/pled ~/.local/bin/pled
```

Name the package as above: building the whole workspace unifies features across crates. Extra
languages for outlines and symbols (C++, C#, Kotlin, Ruby, PHP, Swift, Scala) are behind
`--features lang-extra`. On macOS the command line tools are enough, no full Xcode.

## Contributing

Pull requests are welcome from people who can explain every line of them. Before sending one:

```sh
cargo fmt
cargo clippy --workspace --all-targets   # must be silent
cargo test --workspace
```

Commit subjects follow `<type>(<scope>): <short description>`. If an AI writes your code for you,
read [FORVIBECODERS.md](FORVIBECODERS.md): an audit report in an issue helps us more than a pull
request.

## License

Pled Harness is licensed under [AGPL-3.0-or-later](LICENSE). Use it at work and for commercial
software: what you make with it is yours. If you distribute Pled Harness, or run a modified version
for others over a network, you must offer its source under the AGPL too. Builds 1.1.0 and earlier
were released under Apache-2.0 and stay so.

"Pled", "Pled Harness", "Pled IDE" and the Pled mark are trademarks: a fork needs its own name and
logo, and nothing may be sold under the Pled name. See [TRADEMARKS.md](TRADEMARKS.md).

Pled Harness includes code adapted from other projects under their own licenses, listed in
[NOTICE](NOTICE):

- [GPUI](https://github.com/zed-industries/zed), Copyright Zed Industries, Apache-2.0, used through
  our fork [tridtsatx/pgpui](https://github.com/tridtsatx/pgpui);
- Zed, Copyright Zed Industries, GPL-3.0-or-later: the reasoning-block state machine in the desktop app;
- [jcode](https://github.com/1jehuang/jcode) (MIT), [Codex CLI](https://github.com/openai/codex)
  (Apache-2.0) and [oh-my-pi](https://github.com/can1357/oh-my-pi) (MIT);
- provider icons from [lobe-icons](https://github.com/lobehub/lobe-icons) (MIT).
