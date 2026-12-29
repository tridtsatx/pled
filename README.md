<div align="center">

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/pled-wordmark-dark.svg">
  <img src="assets/pled-wordmark-light.svg" alt="Pled" height="72">
</picture>

<h1>Pled Harness</h1>

**Pled your case, not your wallet.**<br>
A coding agent written in Rust with a desktop app and a headless CLI.

[pled.sh](https://pled.sh) · [Remote Control](https://pled.sh/rc) · [Docs](crates/pled-harness-tools/src/docs) · [Pled IDE](https://pled.sh/ide)

[![crates.io](https://img.shields.io/crates/v/pled-harness)](https://crates.io/crates/pled-harness)
[![Online users](https://pled.sh/v1/alive.svg)](https://pled.sh)
[![License: AGPL-3.0-or-later](https://img.shields.io/badge/license-AGPL--3.0--or--later-blue)](LICENSE)<br>
![Linux: preview](https://img.shields.io/badge/Linux-preview-d6dcaa?logo=linux&logoColor=white)
![macOS: preview](https://img.shields.io/badge/macOS-preview-d6dcaa?logo=apple&logoColor=white)
![Windows: beta](https://img.shields.io/badge/Windows-beta-a7b67f)

</div>

<br>

<img src="web/pled/public/shots/desktop-session.webp" alt="The Pled Harness desktop app: a finished turn with edits, a test run and the Activity panel with changes and context" width="100%">

A background daemon keeps your sessions running when you close the desktop app. Reopen it to
pick up where you left off. Free, no account: Pled talks to providers directly with your keys.

## Install

```sh
curl -fsSL https://pled.sh | sh          # Linux x86_64, macOS Apple Silicon
irm https://pled.sh | iex                # Windows 10/11, PowerShell, no admin
cargo install pled-harness               # from source, Rust 1.100+
```

The binary is `pled`. Builds and checksums: [pled.sh/download](https://pled.sh/download/).
The static Linux musl build is headless only.
Windows notes (native shell, WSL2): [pled.sh/windows](https://pled.sh/windows).

## Quick start

```sh
pled                      # open the desktop app
pled -c                   # continue the latest session here
pled run --json "…"       # headless, one turn, NDJSON events
pled acp                  # connect an ACP editor
pled remote pair          # pair a phone with the daemon
```

In the app, `/login` signs in to a provider and `/model` picks a model. Free models need no key.

## Highlights

- **Sessions that outlive the window**, with end-to-end encrypted
  [remote control](https://pled.sh/rc) from your phone.
- **Parallel subagents** with a plan, background tasks, `cron` and `monitor`; nothing blocks a turn.
- **Hashline edits** and **outline reads**: the model edits by line anchors and reads big files as a
  tree-sitter outline.
- **Documents**: `read` takes PDFs and Word, PowerPoint and Excel files; `pled doc build` writes
  `.docx`, `.pptx` and `.xlsx` from an XML description.
- **Permission modes** (build, auto, plan, bypass), diffs before every edit, resource limits for
  spawned commands.
- **[Providers](crates/pled-harness-tools/src/docs/providers.md)**: ChatGPT and coding plans, OpenAI,
  Anthropic, OpenRouter, Gemini, DeepSeek and more, local Ollama and LM Studio, any
  OpenAI-compatible server.
- **Extensible**: MCP, Claude Code plugins, [skills](crates/pled-harness-tools/src/docs/skills.md),
  memory, `pled import` from other agents, ACP for editors.
- **[Freehand profile](docs/freehand-profile.md)** (opt-in): a shell, a short prompt, the model
  manages its own context.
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
