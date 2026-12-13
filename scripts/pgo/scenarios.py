"""The training scenarios: what is asked of Pled Harness, in order.

Each scenario is one session on its own model id, `pgo/<scenario>`; the mock server answers
the n-th request of that model with fixture n (see mock_server.py). Prompts and fixtures are
a pair: changing a prompt list or the number of replies a prompt needs means re-recording
(or editing synth.py) for that scenario.

`RUN` scenarios go through `pled run --json`: the first prompt starts the session, each
later one continues it (`-c`). The TUI and GUI scenarios use the sessions and the prompts below.

Every prompt ends with RULES. The mock server ignores request bodies, so this costs replay
nothing; it matters when recording a real model, which would otherwise wander (the sandbox in
sandbox.py and the step cap in mock_server.py are the enforcement, this keeps the fixtures short).
"""

# The provider's window and the compaction threshold the training config states (train.py): private
# scenarios (convert_sessions.py) report prompt sizes that cross CONTEXT_WINDOW * COMPACT_THRESHOLD
# where the original session was compacted.
CONTEXT_WINDOW = 200000
COMPACT_THRESHOLD = 0.85

RULES = (
    " Rules: stay inside the current directory and use relative paths only (never `..`, `~`, $HOME or "
    "other absolute paths); run no builds, package managers, cargo or network commands; and finish "
    "in a few steps, at most six tool calls, then answer."
)

RUN = {
    "scn-explore": [
        "Survey this workspace without changing anything: list the crates, read the manifests, "
        "grep the public functions of sample-vcs, outline sample-symbols, and summarize what each "
        "crate is for in a short markdown report with a table.",
    ],
    "scn-edit": [
        "In crates/sample-vcs add a `Cancelled` variant to VcsError for a request dropped before "
        "git finished, check where Io and Failed errors are built, and write notes/CHANGES.md "
        "describing the change. Finish with the diff.",
        "Tidy notes/CHANGES.md (rename the heading to Changelog, say variant after enum) and raise "
        "DIRTY_CAP_BYTES in dirty.rs to 8192.",
    ],
    "scn-shell": [
        "Measure the crates with shell commands: lines per crate, unwrap() uses, files over 10k, "
        "and the first 400 lines of source. Report the numbers.",
    ],
    "scn-docs": [
        "Write a design note for the vcs crate: overview, crate map table, the error type and a "
        "Python helper that lists public items.",
        "Continue the note with a rollout plan, configuration shapes, a diff and a shell recipe.",
        "Add an appendix repeating the key code, the table and the steps.",
    ],
    "scn-think": [
        "Think it through carefully: should the dirty probe cap stay at 4096 bytes? Weigh the "
        "trade-offs and answer with a plan.",
        "Short follow-up: does the cap stay at 4096?",
    ],
}

# The TUI starts a session with the first prompt and gets the second typed in.
TUI = ("scn-tui", [
    "Read crates/sample-vcs/src/parse.rs and write notes on the parser.",
    "Where is the parser used? Answer with a short usage guide.",
])

# The GUI is started with this prompt.
GUI = ("scn-gui", "Read the manifest of sample-skills and describe the crate.")

# The pickers: each is started with this prompt (one reply), then driven by train.py with keys and
# typing only. No pick is confirmed (that would switch model or session), so nothing else is requested.
PICKERS_TUI = ("scn-ptui", "Reply with one short line saying the pickers are ready.")
PICKERS_GUI = ("scn-pgui", "Reply with one short line saying the pickers are ready.")

RUN = {name: [prompt + RULES for prompt in prompts] for name, prompts in RUN.items()}
TUI = (TUI[0], [prompt + RULES for prompt in TUI[1]])
GUI = (GUI[0], GUI[1] + RULES)

ALL = [*RUN, TUI[0], GUI[0], PICKERS_TUI[0], PICKERS_GUI[0]]


def add(name, prompts):
    """Registers a private scenario (private.py): a `pled run` session like those of RUN."""
    RUN[name] = list(prompts)
    ALL.append(name)
