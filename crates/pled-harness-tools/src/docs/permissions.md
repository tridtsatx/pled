# Permissions

Permission modes, risk levels, allow and deny rules, protected reads.

## Modes
The user picks it: `shift+tab` / `alt+m` cycles build → auto → plan → bypass,
`/mode` sets one; default `permissions.default_mode`. You cannot change it.

| call                        | build | auto  | plan  | bypass |
|-----------------------------|-------|-------|-------|--------|
| read-only, control, network | allow | allow | allow | allow  |
| edit                        | ask   | allow | deny  | allow  |
| command Safe                | allow | allow | allow | allow  |
| command Low                 | ask   | allow | deny  | allow  |
| command Confirm             | ask   | ask   | deny  | allow  |
| command Catastrophic        | deny  | deny  | deny  | deny   |

Plan: `bash` runs only read-only commands (others are refused unasked); the
`plan` tool works. Bypass allows Catastrophic only with
`permissions.allow_catastrophic`.

Risk of a `bash` line, by what its commands can destroy: Safe (nothing found),
Low (bounded: inside the project, git-recoverable, temp dirs), Confirm (target
unknown, or the line cannot be read statically), Catastrophic (home, root,
credentials). A command handed to another program (`ssh`, `docker exec`) is
rated by the inner command when readable, else Confirm. MCP and plugin tools are
unrated and gated like Confirm.

## Protected reads
Secret files reach you only with the user's yes: Build and Auto ask, Plan
denies, Bypass allows. Applies to `read` (and `batch` reads), the edit tools
before they load one (a glob `edit` skips them), and `bash` lines that read one.
Secret: `.env`, `.env.*` (not `.env.example`), `.ssh`, `.gnupg`, `.aws`,
`.kube`, `.docker`, keys and certificates (`*.pem`, `*.key`, `id_rsa`…),
`credentials.json`, `.netrc`, `/etc/shadow`, `/proc/*/environ`, and pled's
own `providers.toml` and `auth.json` wherever this daemon keeps them.

## Redaction
In every mode pled's own secrets are cut from all tool and process output:
provider API keys (inline, from `api_key_env`, or a built-in's key variable),
the tokens `/login` stores in `auth.json`, and secret-named headers and env of
providers and MCP servers (names with auth, key, token, secret, passw,
credential, cookie). You see `[redacted: <what>]`, e.g.
`[redacted: openrouter api key]`. Only these exact values are redacted, not a
project's `.env`. A call whose input contains such a label is refused: you
never had the value, and writing the label would replace the secret.

## Rules
`[permissions]` in `config.toml`: `allow = [...]`, `deny = [...]`, each rule
`TOOL` or `TOOL:PATTERN`:
- `bash:cargo test` exactly this command; `bash:cargo test *` this prefix plus
  any arguments. Words are literal, `*` only last. Also covers `monitor`
  commands and (deny only) `batch` bash ops.
- `edit:GLOB` (every file-edit tool), `write:GLOB`, `multi_edit:GLOB`; relative
  globs match inside the project, `**` crosses directories.
- `TOOL` alone: every call of it (`bash`, `github__create_issue`).

A matching deny rule denies in every mode; one that might match turns an allow
into a prompt. Allow rules only turn a prompt into an allow, for calls rated at
most Low or unrated tools they name; never Confirm, Catastrophic or a Plan
denial. Deny rules see only calls that ask; they are a guard rail, not a sandbox.

At a prompt the user allows once, for the session (that tool and target), or for
the project: a rule in `<config>/project-permissions.toml`, keyed by project
path, never in the repo.

## Also
- A subagent route outside your model family asks even in bypass; see
  pled://docs/subagents.
- Zero-data-retention denies network tools, MCP tools and subagents
  (`zdr_blocked: …`); see pled://docs/providers.

## Your rule
A denial is the user's answer: do not retry, and never reach the same effect
through another tool (`bash` for `edit`, `cat` for `read`). A denial "denied
automatically" is policy, not the user: take another approach or ask the user.
