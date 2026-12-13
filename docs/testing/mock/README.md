# Offline desktop and headless fixtures

Use a `pled` build containing this change on `PATH`. Start in the repository root
with Bash. **Only use trusted scripts:** the provider is offline, but tools really
run with the project's permissions. Use a disposable working directory:

```bash
fixtures="$PWD/docs/testing/mock"
export PLED_MOCK_PROVIDER=1
export PLED_HOME="$(mktemp -d)"
export PLED_MOCK_SCRIPT="$fixtures/gui-acceptance.toml"
cd "$(mktemp -d)"
git init -q
mkdir src
printf '# Demo\nDraft\n' > README.md
printf 'fn main() { println!("hello"); }\n' > src/main.rs
git add README.md src/main.rs
pled --mode auto
```

On `mock/lead`, send any four prompts, waiting each time: (1) reasoning and
clickable links, (2) read, edit and `cat README.md`, (3) retry countdown and
recovery, (4) terminal error. In the model picker select **Fusion** with `lead`
and `scout`, then send a fifth prompt to delegate and see the report. Restore
`Draft` before repeating the edit. Use `pled -c` to reopen the session in the desktop app.

## Long session

From the same disposable project, use a **new home** for a fresh daemon. Keep
that daemon running and don't send other prompts during the loop.

```bash
export PLED_MOCK_PROVIDER=1
export PLED_HOME="$(mktemp -d)"
export PLED_MOCK_SCRIPT="$fixtures/long-session.toml"
printf '[session]\nhistory_page = 500\n' > "$PLED_HOME/config.toml"
for i in {1..395}; do
  pled run -c "Review revision $i" >/dev/null || break
done
pled -c                          # inspect the history in the desktop app
```

At unchanged mode, plan and date, `[long] messages = 869` counts the initial
hidden environment row, 395 user/assistant pairs and 39 read/result pairs.
The larger history page keeps the initial environment in the two-page resume
window. With the default 200, resuming adds two more hidden rows (871 total).
Every tenth prompt reads the README if there is room. For even totals the first
turn reads both files in one step. Use 3 or at least 5 rows; 4 cannot end a
complete turn. Don't mix `[long]` with responses or `repeat`. The default long
model has a 1M context window to avoid compaction.

## Script format

The daemon reads the file once at startup, only with `PLED_MOCK_PROVIDER` set.
Without a script the original 50 greetings remain. Unknown keys and invalid
kinds fail startup (`pled serve` shows diagnostics in the foreground).

- `[[models]]`: `id`, optional `provider` (default `mock`), `context_window`,
  `tier` (`nano`, `flash`, `standard`, `frontier`). First route is the default;
  omit the list for `mock/mock-model`. Two chat models on one provider add its
  virtual `fusion` entry. The default pair uses frontier and standard.
- `[[responses]]` supplies an independent sequence per model. `[[models.responses]]`
  replaces it for that model. Cursors are daemon-wide across sessions; top-level
  `repeat = true` cycles each list, otherwise exhaustion fails the request.
- Each step is one completion, not necessarily one prompt. See the example for
  `text`, `reasoning_then_text`, `slow` (`delay_ms`), `tool_calls` (optional
  `text`, `calls` with `name` and JSON string `input`), and `error` (`message`,
  optional `retry_ms` to wait and try the next step once). Tools automatically
  trigger the next completion. Background titles do not advance the sequence.
