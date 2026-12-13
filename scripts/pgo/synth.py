#!/usr/bin/env python3
"""Builds OpenAI chat-completion SSE bodies, and writes the hand-authored baseline fixtures.

    synth.py [--out scripts/pgo/fixtures]

The baseline fixtures let the training run work before anyone has recorded real model output
(`mock_server.py --record` replaces them). They follow scenarios.py: the tool calls act on the
frozen tree in scripts/pgo/sample/, and every reply streams in small deltas, with reasoning
deltas, markdown, code blocks and parallel tool calls, the way the real wire does.
"""

import argparse
import itertools
import json
import os

import scenarios

WORKDIR = "{{WORKDIR}}"
_call_ids = itertools.count(1)


def reset_call_ids():
    """Starts tool-call ids over, so a body does not depend on what was built before it."""
    global _call_ids
    _call_ids = itertools.count(1)


def _event(payload):
    return "data: " + json.dumps(payload, separators=(",", ":"), ensure_ascii=False) + "\n\n"


def _pieces(text, width):
    """Splits at spaces into deltas of about `width` characters."""
    pieces, current = [], ""
    for word in text.split(" "):
        current += word + " "
        if len(current) >= width:
            pieces.append(current)
            current = ""
    if current:
        pieces.append(current[:-1])
    return pieces


def reply(text="", reasoning="", tools=(), prompt_tokens=1200):
    """One streamed assistant turn: reasoning, text, then `tools` as [(name, arguments dict)]."""

    def chunk(delta, finish=None):
        return _event(
            {
                "id": "chatcmpl-pgo",
                "object": "chat.completion.chunk",
                "created": 1700000000,
                "model": "pgo",
                "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
            }
        )

    out = [chunk({"role": "assistant", "content": ""})]
    out += [chunk({"reasoning_content": piece}) for piece in _pieces(reasoning, 48)]
    out += [chunk({"content": piece}) for piece in _pieces(text, 36)]
    for position, (name, arguments) in enumerate(tools):
        call = {"index": position, "id": f"call_pgo{next(_call_ids):04d}", "type": "function"}
        out.append(chunk({"tool_calls": [{**call, "function": {"name": name, "arguments": ""}}]}))
        encoded = json.dumps(arguments, separators=(",", ":"), ensure_ascii=False)
        for start in range(0, len(encoded), 24):
            fragment = {"index": position, "function": {"arguments": encoded[start : start + 24]}}
            out.append(chunk({"tool_calls": [fragment]}))
    out.append(chunk({}, "tool_calls" if tools else "stop"))
    completion = max(1, (len(text) + len(reasoning)) // 4 + 30 * len(tools))
    usage = {
        "prompt_tokens": prompt_tokens,
        "completion_tokens": completion,
        "total_tokens": prompt_tokens + completion,
        "prompt_tokens_details": {"cached_tokens": prompt_tokens * 3 // 4},
    }
    out.append(_event({"id": "chatcmpl-pgo", "object": "chat.completion.chunk", "model": "pgo", "choices": [], "usage": usage}))
    out.append("data: [DONE]\n\n")
    return "".join(out).encode()


def path(relative):
    return f"{WORKDIR}/{relative}"


# Markdown building blocks: headings, lists, tables, quotes and fenced code of several languages.
INTRO = """## Overview

The workspace holds **three small crates**: `sample-symbols` (tree-sitter outlines),
`sample-vcs` (read-only git data) and `sample-skills` (skill discovery). All of them are
*library* crates; none owns a runtime. A few facts worth keeping in mind:

- every public entry point returns a typed error, never a bare `String`;
- anything that can block (`git`, parsing) is bounded by a timeout or a byte cap;
- tests live next to the module in `*_tests.rs`, as the repository rules ask.

> Capacity limits are part of the contract: a cap that is not written down becomes a leak.
"""

TABLE = """### Crate map

| Crate | Role | Entry point | Blocking work |
|-------|------|-------------|---------------|
| `sample-symbols` | outline of a source file | `extract` | CPU, run in `spawn_blocking` |
| `sample-vcs` | commit log and status | `log`, `is_dirty` | `git` child process |
| `sample-skills` | skill discovery | `discover` | directory walk |

Reading the table top to bottom, the first crate is pure CPU, the second spawns processes,
and the third only touches the file system.
"""

RUST = """### The error type

`VcsError` keeps the expected outcomes apart from real failures:

```rust
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum VcsError {
    #[error("not a git repository")]
    NotARepo,
    #[error("git timed out after {0}s")]
    Timeout(u64),
    #[error("git failed: {0}")]
    Failed(String),
}

impl VcsError {
    /// Whether the UI shows an empty state instead of an error.
    pub fn is_expected(&self) -> bool {
        matches!(self, Self::NotARepo | Self::GitMissing | Self::EmptyRepo)
    }
}

pub async fn is_dirty(cwd: &Path) -> Result<bool, VcsError> {
    let args = ["--no-optional-locks", "status", "--porcelain=v1", "-uno"].map(String::from);
    let out = run_git(&args, cwd, DIRTY_CAP_BYTES).await?;
    Ok(out.stdout.iter().any(|byte| !byte.is_ascii_whitespace()))
}
```
"""

PYTHON = """### A throwaway checker

To compare the public items of two crates without building anything, a short script is enough:

```python
import re
import sys
from pathlib import Path


def public_items(root: Path) -> dict[str, list[str]]:
    found: dict[str, list[str]] = {}
    for source in sorted(root.rglob("*.rs")):
        names = re.findall(r"^pub (?:async )?(?:fn|struct|enum|trait) (\\w+)", source.read_text(), re.M)
        if names:
            found[str(source.relative_to(root))] = names
    return found


if __name__ == "__main__":
    for file, names in public_items(Path(sys.argv[1])).items():
        print(f"{file}: {', '.join(names)}")
```
"""

SHELL = """### Reproducing the counts

```bash
for crate in crates/*; do
  printf '%-16s %5s lines\\n' "$(basename "$crate")" "$(cat "$crate"/src/*.rs | wc -l)"
done
git log --oneline | head -5
rg -n 'pub (async )?fn' crates/sample-vcs/src | sort -t: -k3 | head
```
"""

JSON_AND_TOML = """### Configuration shape

```toml
[workspace]
members = ["crates/sample-symbols", "crates/sample-vcs", "crates/sample-skills"]

[workspace.package]
edition = "2024"
```

The machine-readable summary the tool emits looks like this:

```json
{
  "crates": 3,
  "files": 24,
  "tests": { "unit": 11, "integration": 4, "snapshots": 13 },
  "caps": { "dirty_bytes": 4096, "log_page": 200 }
}
```
"""

DIFF = """### Proposed change

```diff
--- a/crates/sample-vcs/src/error.rs
+++ b/crates/sample-vcs/src/error.rs
@@ -18,4 +18,7 @@ pub enum VcsError {
     /// git exited non-zero with a message we do not classify further.
     #[error("git failed: {0}")]
     Failed(String),
+    /// The caller dropped the request before git finished.
+    #[error("git was cancelled")]
+    Cancelled,
 }
```
"""

STEPS = """### Next steps

1. Add the `Cancelled` variant and map the killed child to it.
2. Teach `is_expected` about the new variant (it is **not** expected: show an error).
3. Extend `git_tests.rs` with a cancelled-process case.
4. Re-run the crate's tests; compare the snapshot of the error text.

Inline notes: `VcsError::Cancelled` replaces the old `Failed("signal")` string, so
callers that matched on text must switch to the enum. See [the spec](docs/vcs.md) for the
wording of user-facing messages.
"""

REASONING = (
    "The user wants an overview first, so I should avoid editing anything. Listing the crates directory "
    "and the manifests gives the shape of the workspace; then a grep for public functions shows the API "
    "surface without reading every file. After that, the library entry points are worth a closer look, "
    "because they decide how the crates are used. I should keep the summary short, group the findings by "
    "crate, and mention the caps because they are easy to miss. If a file is long, an outline read is "
    "cheaper than the full text, and I can expand a symbol when needed. "
)


def long_markdown(*blocks):
    return "\n".join(blocks)


def scenario_replies():
    """scenario name -> list of replies, in the order the daemon requests them."""
    explore = [
        reply(
            "I'll start with the layout of the workspace.",
            REASONING,
            [("ls", {"path": path("crates")}), ("glob", {"pattern": "**/Cargo.toml", "path": WORKDIR})],
            1500,
        ),
        reply(
            "Now the manifests and the public API surface in one batch.",
            "",
            [
                (
                    "batch",
                    {
                        "ops": [
                            {"tool": "read", "input": {"path": path("Cargo.toml")}},
                            {"tool": "grep", "input": {"pattern": r"pub (async )?fn", "path": path("crates/sample-vcs"), "glob": "*.rs"}},
                            {"tool": "ls", "input": {"path": path("crates/sample-skills/src")}},
                            {"tool": "bash", "input": {"command": "wc -l crates/*/src/*.rs | sort -n | tail -8"}},
                        ]
                    },
                )
            ],
            3200,
        ),
        reply(
            "The vcs entry point first.",
            REASONING,
            [
                ("read", {"path": path("crates/sample-vcs/src/lib.rs"), "mode": "full"}),
                ("read", {"path": path("crates/sample-vcs/src/git.rs"), "mode": "outline"}),
                ("symbols", {"path": path("crates/sample-symbols/src"), "mode": "outline"}),
            ],
            5200,
        ),
        reply(
            "One more look at how the skills crate discovers its files.",
            "",
            [("grep", {"pattern": "fn ", "path": path("crates/sample-skills/src/lib.rs"), "context": 1, "max_results": 30})],
            7600,
        ),
        reply(long_markdown(INTRO, TABLE, RUST, SHELL, STEPS), REASONING, (), 9400),
    ]
    edit = [
        reply(
            "Reading the error type before changing it.",
            REASONING,
            [("read", {"path": path("crates/sample-vcs/src/error.rs"), "mode": "full"})],
            1400,
        ),
        reply(
            "Adding the variant.",
            "",
            [
                (
                    "edit",
                    {
                        "path": path("crates/sample-vcs/src/error.rs"),
                        "old_string": '    /// Process spawn / IO failure other than a missing binary.\n    #[error("io: {0}")]\n    Io(String),\n',
                        "new_string": '    /// Process spawn / IO failure other than a missing binary.\n    #[error("io: {0}")]\n    Io(String),\n    /// The caller dropped the request before git finished.\n    #[error("git was cancelled")]\n    Cancelled,\n',
                    },
                )
            ],
            2600,
        ),
        reply(
            "Finding every place that builds an `Io` error, to see where cancellation can surface.",
            "",
            [("grep", {"pattern": r"VcsError::|Io\(|Failed\(", "path": path("crates/sample-vcs"), "context": 2})],
            3300,
        ),
        reply(
            "Writing a note for the change and checking the tree.",
            "",
            [
                ("write", {"path": path("notes/CHANGES.md"), "content": "# Changes\n\n- `VcsError::Cancelled`: the request was dropped before git finished.\n- Callers matching on `Failed(\"signal\")` must switch to the enum.\n\n" + STEPS}),
                ("bash", {"command": "git status --short && git diff --stat"}),
            ],
            4100,
        ),
        reply(long_markdown("## Done\n", DIFF, STEPS), "", (), 5000),
        reply(
            "Reading both files before touching them.",
            REASONING,
            [("read", {"path": path("notes/CHANGES.md")}), ("read", {"path": path("crates/sample-vcs/src/dirty.rs")})],
            6100,
        ),
        reply(
            "Tidying the note and raising the cap.",
            "",
            [
                (
                    "multi_edit",
                    {
                        "path": path("notes/CHANGES.md"),
                        "edits": [
                            {"old_string": "# Changes", "new_string": "# Changelog"},
                            {"old_string": "- Callers matching on", "new_string": "- Callers that match on"},
                        ],
                    },
                ),
                ("edit", {"path": path("crates/sample-vcs/src/dirty.rs"), "old_string": "DIRTY_CAP_BYTES: usize = 4096", "new_string": "DIRTY_CAP_BYTES: usize = 8192"}),
            ],
            6500,
        ),
        reply(long_markdown("## Second pass\n", JSON_AND_TOML, DIFF), "", (), 6900),
    ]
    shell = [
        reply(
            "Let me measure the crates with the shell.",
            "",
            [("bash", {"command": "for c in crates/*; do printf '%s %s\\n' \"$c\" \"$(cat $c/src/*.rs | wc -l)\"; done"})],
            1300,
        ),
        reply(
            "A few more measurements, in parallel.",
            "",
            [
                ("bash", {"command": "grep -rn 'unwrap()' crates | head -20"}),
                ("bash", {"command": "find . -name '*.rs' -size +10k -exec ls -l {} +"}),
                ("bash", {"command": "seq 1 4000 | awk '{ s += $1 } END { print s }'"}),
            ],
            2500,
        ),
        reply(
            "Running a longer command with a lot of output.",
            "",
            [("bash", {"command": "cat crates/*/src/*.rs | head -400"})],
            3700,
        ),
        reply(long_markdown("## Measurements\n", SHELL, TABLE), REASONING, (), 6400),
    ]
    docs = [
        reply(long_markdown("# Design note: the vcs crate\n", INTRO, TABLE, RUST, PYTHON), REASONING, (), 900),
        reply(long_markdown("## Rollout\n", STEPS, JSON_AND_TOML, DIFF, SHELL), "", (), 4200),
        reply(long_markdown("## Appendix\n", RUST, PYTHON, TABLE, INTRO, STEPS), REASONING, (), 7300),
    ]
    think = [
        reply(
            long_markdown("## Answer\n", STEPS, TABLE),
            REASONING * 24,
            (),
            800,
        ),
        reply(
            "Short follow-up: yes, the cap stays at 4096 bytes.",
            REASONING * 6,
            (),
            3000,
        ),
    ]
    tui = [
        reply(
            "Let me look at the parser first.",
            REASONING,
            [("read", {"path": path("crates/sample-vcs/src/parse.rs"), "mode": "full"})],
            1100,
        ),
        reply(long_markdown("## Parser notes\n", INTRO, RUST, TABLE, PYTHON, STEPS), "", (), 2800),
        reply(
            "Checking where it is used.",
            "",
            [("grep", {"pattern": "parse::", "path": path("crates/sample-vcs/src")})],
            3900,
        ),
        reply(long_markdown("## Usage\n", SHELL, DIFF, JSON_AND_TOML), REASONING, (), 4600),
    ]
    gui = [
        reply(
            "Reading the manifest.",
            REASONING,
            [("read", {"path": path("crates/sample-skills/Cargo.toml")})],
            1100,
        ),
        reply(long_markdown("## Skills crate\n", INTRO, TABLE, RUST, STEPS, DIFF), "", (), 2300),
    ]
    pickers = [reply("Pickers are ready: the model palette, search, file mention and folder picker all open.", "", (), 900)]
    return {
        "scn-ptui": pickers,
        "scn-pgui": pickers,
        "scn-explore": explore,
        "scn-edit": edit,
        "scn-shell": shell,
        "scn-docs": docs,
        "scn-think": think,
        "scn-tui": tui,
        "scn-gui": gui,
    }


def write_fixtures(out):
    replies = scenario_replies()
    unknown = set(replies) ^ set(scenarios.ALL)
    if unknown:
        raise SystemExit(f"synth.py and scenarios.py disagree on: {sorted(unknown)}")
    for name, bodies in replies.items():
        directory = os.path.join(out, name)
        os.makedirs(directory, exist_ok=True)
        for stale in os.listdir(directory):
            os.remove(os.path.join(directory, stale))
        for index, body in enumerate(bodies):
            with open(os.path.join(directory, f"{index:03d}.sse"), "wb") as handle:
                handle.write(body)
    return {name: len(bodies) for name, bodies in replies.items()}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", default=os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures"))
    counts = write_fixtures(parser.parse_args().out)
    print(", ".join(f"{name}: {count}" for name, count in counts.items()))
