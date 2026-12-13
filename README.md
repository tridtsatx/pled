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

A background daemon owns every session; the terminal UI and the desktop app attach to it. Close the
window and the work goes on, reattach from either one and the transcript is still there. Free, no
account: Pled talks to providers directly with your keys.

## Install

```sh
curl -fsSL https://pled.sh | sh          # Linux x86_64, macOS Apple Silicon
irm https://pled.sh | iex                # Windows 10/11, PowerShell, no admin
cargo install pled-harness               # from source, Rust 1.100+
```

The binary is `pled`. Builds and checksums: [pled.sh/download](https://pled.sh/download/).
Windows notes (native shell, WSL2): [pled.sh/windows](https://pled.sh/windows).

## Quick start

```sh
pled                      # desktop app, or the TUI without a display
pled tui                  # terminal UI
pled -c                   # continue the latest session here
pled run --json "…"       # headless, one turn, NDJSON events
```

`/login` signs in to a provider, `/model` picks a model; free models need no key at all.

## Highlights

- **Sessions that outlive the window**, nine slots over one connection, a phone as a
  [remote](https://pled.sh/relay) (end-to-end encrypted).
- **Parallel subagents** with a plan, background tasks, `cron` and `monitor`; nothing blocks a turn.
- **Hashline edits** and **outline reads**: the model edits by line anchors and reads big files as a
  tree-sitter outline.
- **Permission modes** (build, auto, plan, bypass), diffs before every edit, resource limits for
  spawned commands.
- **OS sandbox** for commands, tasks and MCP servers (bubblewrap, Seatbelt, Windows): writes stay in
  the project, secrets stay hidden, the network can be cut to a domain allowlist.
- **[Providers](crates/pled-harness-tools/src/docs/providers.md)**: ChatGPT and coding plans, OpenAI,
  Anthropic, OpenRouter, Gemini, DeepSeek and more, local Ollama and LM Studio, any
  OpenAI-compatible server.
- **Extensible**: MCP, Claude Code plugins, [skills](crates/pled-harness-tools/src/docs/skills.md),
  memory with optional semantic recall, `pled import` from other agents, ACP for editors.
- **Light**: one binary, no timers while idle.

Usage reports are off by default; an anonymous daily install count is on and can be switched off.
Details: [pled.sh/telemetry](https://pled.sh/telemetry).

## Building from source

```sh
git clone https://github.com/tridtsatx/pgpui.git   # our GPUI fork
git clone https://github.com/tridtsatx/rush-p.git  # our brush fork (Windows shell)
git clone https://github.com/tridtsatx/pled.git
cd pled && cargo build --release -p pled-harness
```

Pull requests are welcome from people who can explain every line of them: `cargo fmt`, a silent
`cargo clippy --workspace --all-targets`, `cargo test --workspace`. Using an AI? Read
[FORVIBECODERS.md](FORVIBECODERS.md) first.

## License

[AGPL-3.0-or-later](LICENSE) (builds up to 1.1.0: Apache-2.0); what you make with Pled is yours.
"Pled" and the Pled mark are trademarks, see [TRADEMARKS.md](TRADEMARKS.md). Adapted third-party
code is listed in [NOTICE](NOTICE).
