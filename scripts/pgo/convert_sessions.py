#!/usr/bin/env python3
"""Converts real omp sessions into private PGO replay scenarios (python3 stdlib only).

    scripts/pgo/convert_sessions.py [--private DIR] [--map FILE] [--only NAME] [--handle NAME ...]

Handles to mask besides --handle: $PLED_PGO_HANDLES (comma-separated); none by default.
DIR (default scripts/pgo/fixtures-private, gitignored: nothing converted is ever committed)
holds `sources.json`, written by hand, once:

    {"version": 1, "sessions": [
        {"name": "priv-ops", "path": "/path/to/session.jsonl", "steps": 70},
        {"name": "priv-tree", "path": "...", "steps": 90,
         "tree": {"repo": "/path/to/repo", "commit": "<sha the session started from>"}}]}

and `redact-map.json` (see redact.py). For every session the converter writes DIR/<name>/:

    NNN.sse[.gz]   the model's replies, one request each (mock_server.py serves them in order)
    scenario.json  prompts (one `pled run` each), tree, step and compaction counts
    summary.md     the canned answer to a compaction request

Re-running rewrites the same files byte for byte (nothing depends on time or randomness).

What a replay does: the mock streams each recorded reply; Pled Harness really runs the tool calls in
the bwrap sandbox. omp tools are mapped to Pled Harness's (read, grep, glob, ls, write, bash); edit,
todo, task, wait, eval, web_search and anything else are dropped, and a reply left with no call
is dropped with them. Read/grep/glob need the session's source tree: `tree` names a repo and
commit that train.py exports (git archive) read-only into the sandbox; the session's cwd becomes
that directory and every path in a call is made relative to it (a call whose path is not in the
tree after anonymizing is dropped). Without a tree, and for a bash command that is not a plain
read-only utility on relative paths, the call becomes `cat` of the recorded output (anonymized,
capped), so the transcript still carries realistic tool output and nothing unsafe runs.

Only the first `steps` replies are kept. Each compaction of the original is replayed where it was
(or, when it fell beyond the cut, at its proportional place): the replies report a prompt size that
crosses the compaction threshold there, Pled Harness asks for a summary, and the mock answers it with
summary.md. A second compaction therefore also covers the "update the earlier summary" request.

Anonymizing (redact.py) happens before anything is written, and a text that still holds a term
of the map or of the owner's identity aborts the run. The report lists counts per category only.
"""

import argparse
import json
import os
import re
import shlex
import subprocess
import sys

import audit
import mock_server
import omp_session
import redact
import scenarios
import synth

HERE = os.path.dirname(os.path.abspath(__file__))
HANDLES_ENV = "PLED_PGO_HANDLES"  # comma-separated personal handles to mask, besides --handle; none by default
PROMPT_CAP, TEXT_CAP, REASONING_CAP, ECHO_CAP, WRITE_CAP, MAX_CALLS = 1500, 6000, 700, 8000, 8000, 4
FINAL_TEXT = "Stopping here for now."
CONTINUE_PROMPT = "Continue."
ECHO_HEAD, ECHO_TAIL = audit.ECHO_HEAD, audit.ECHO_TAIL
# Plain read-only utilities; anything else is echoed back instead of run.
SAFE = {"ls", "cat", "head", "tail", "grep", "egrep", "fgrep", "rg", "wc", "sort", "uniq", "cut", "tr", "echo",
        "printf", "pwd", "stat", "file", "du", "tree", "basename", "dirname", "diff", "nl", "tac", "rev",
        "column", "find", "true", "date", "uname"}
FIND_FORBIDDEN = {"-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls"}
SELECTOR = re.compile(r"^(?P<file>.+?):(?P<ranges>\d*-\d*(?:,\d*-\d*)*)$")


class Mapper:
    """omp calls -> Pled Harness calls, for one session, on text that is already anonymized."""

    def __init__(self, anon, cwd, tree_files=None):
        self.anon, self.cwd = anon, cwd
        self.files = tree_files
        self.dirs = {"."} | {os.path.dirname(f) for f in tree_files or ()} | {
            d for f in tree_files or () for d in _parents(f)}

    # -- text ------------------------------------------------------------------------------

    def clean(self, value):
        """cwd made relative, then anonymized; strings, lists and dicts alike."""
        if isinstance(value, (list, dict)):
            return self.anon.json(_map_strings(value, self._relative))
        return self.anon.text(self._relative(value)) if isinstance(value, str) else value

    def _relative(self, text):
        if not self.cwd:
            return text
        text = text.replace(self.cwd + "/", "")
        return re.sub(re.escape(self.cwd) + r"(?![\w.-])", ".", text)

    def exists(self, path):
        return self.files is not None and (path in self.files or path in self.dirs)

    # -- calls -----------------------------------------------------------------------------

    def call(self, call):
        """[(pled tool, args)] for one omp call; [] when it is dropped."""
        args = self.clean(call.args)
        handler = getattr(self, f"_{call.name}", None)
        mapped = handler(args, call) if handler else []
        return [c for c in mapped if not audit.audit_body(synth.reply(tools=[c]))]

    def echo(self, call):
        body = re.sub(r"\n*Wall time: [\d.]+ \w+\s*$", "", self.clean(call.result)).strip("\n")
        if not body.strip():
            return []
        lines = body.splitlines()
        if len(body) > ECHO_CAP:
            kept, size = [], 0
            for line in lines:
                if size + len(line) > ECHO_CAP:
                    break
                kept.append(line)
                size += len(line) + 1
            lines = kept + ["[... truncated]"]
        lines = ["PGO_ECHO " if line.strip() == "PGO_ECHO" else line for line in lines]
        return [("bash", {"command": ECHO_HEAD + "\n".join(lines) + ECHO_TAIL})]

    def _bash(self, args, call):
        command = args.get("command")
        if isinstance(command, str) and command.strip() and safe_command(command):
            return [("bash", {"command": command, "timeout_secs": 20})]
        return self.echo(call)

    def _read(self, args, call):
        path = args.get("path")
        if not isinstance(path, str) or "://" in path:
            return []
        if self.files is None:
            return self.echo(call)
        match = SELECTOR.match(path)
        file, ranges = (match["file"], match["ranges"].split(",")) if match else (path, [])
        if file.startswith("raw:"):
            file = file[4:]
        if file in self.dirs and not ranges:
            return [("ls", {"path": file})]
        if file not in self.files:
            return []
        out = {"path": file}
        if len(ranges) == 1:
            first, last = ranges[0].split("-")
            if first:
                out["offset"] = int(first)
            if first and last and int(last) >= int(first):
                out["limit"] = int(last) - int(first) + 1
        elif ranges:
            out["expand"] = [r for r in ranges if re.fullmatch(r"\d+-\d+", r)]
        return [("read", out)]

    def _grep(self, args, call):
        pattern = args.get("pattern")
        if not isinstance(pattern, str) or not pattern:
            return []
        if self.files is None:
            return self.echo(call)
        paths = [p.strip().rstrip("/") for p in str(args.get("path") or ".").split(";") if p.strip()]
        paths = [p for p in paths if self.exists(p)][:3] or ["."]
        out = []
        for path in paths:
            grep = {"pattern": pattern, "path": path, "max_results": 60}
            if args.get("case") is False:
                grep["case_insensitive"] = True
            out.append(("grep", grep))
        return out

    def _glob(self, args, call):
        pattern = args.get("path") or args.get("pattern")
        if not isinstance(pattern, str) or not pattern:
            return []
        return [("glob", {"pattern": pattern, "max_results": 100})] if self.files is not None else self.echo(call)

    def _write(self, args, call):
        path, content = args.get("path"), args.get("content")
        if self.files is not None or not isinstance(path, str) or not isinstance(content, str):
            return []
        if os.path.isabs(path) or ".." in path.split("/") or not path.strip():
            return []
        return [("write", {"path": path, "content": content[:WRITE_CAP]})]

    def step(self, step):
        """{"text", "reasoning", "calls"} for a kept reply, None when it is dropped."""
        calls = [c for call in step.calls for c in self.call(call)][:MAX_CALLS]
        if step.calls and not calls:
            return None
        return {"text": _cap_markdown(self.clean(step.text), TEXT_CAP), "reasoning": self.clean(step.reasoning)[:REASONING_CAP],
                "calls": calls}


def _parents(path):
    out = []
    while "/" in path:
        path = path.rsplit("/", 1)[0]
        out.append(path)
    return out


def _map_strings(node, fn):
    if isinstance(node, str):
        return fn(node)
    if isinstance(node, list):
        return [_map_strings(item, fn) for item in node]
    if isinstance(node, dict):
        return {key: _map_strings(value, fn) for key, value in node.items()}
    return node


def _cap_markdown(text, cap):
    """At most `cap` characters, cut at a line end, with any open code fence closed."""
    if len(text) > cap:
        text = text[:cap].rsplit("\n", 1)[0]
    if text.count("```") % 2:
        text += "\n```"
    return text


def safe_command(command):
    """True for a command that only reads, on relative paths, with nothing the shell would expand."""
    if "\n" in command or "`" in command:
        return False
    plain = re.sub(r"\d?>\s*&\d|\d?>\s*/dev/null", "", command)  # 2>&1, 2>/dev/null
    if any(token in plain for token in "$<>") or audit.problems(command):
        return False
    try:
        lexer = shlex.shlex(command, posix=True, punctuation_chars=True)
        lexer.whitespace_split = True
        words = list(lexer)
    except ValueError:
        return False
    segment = []
    for word in [*words, ";"]:
        if set(word) <= set("|&;"):
            if word not in ("|", "||", "&&", ";"):
                return False  # `&` backgrounds, `|&` and the like are not worth parsing
            if segment and not _safe_segment(segment):
                return False
            segment = []
        else:
            segment.append(word)
    return bool(words)


def _safe_segment(words):
    name = words[0]
    if name not in SAFE or "/" in name:
        return False
    if name == "find" and FIND_FORBIDDEN & set(words):
        return False
    if name == "rg" and any(w.startswith("--pre") for w in words):
        return False
    return True


# -- scenario assembly ---------------------------------------------------------------------


def tokens(index, steps, compactions):
    """Prompt size the reply at `index` reports: a ramp that jumps past the compaction threshold at
    each compaction point and starts over after it (see the module docstring)."""
    limit = int(scenarios.CONTEXT_WINDOW * scenarios.COMPACT_THRESHOLD)
    start = max([c + 1 for c in compactions if c < index], default=0)
    end = next((c for c in compactions if c >= index), None)
    if end == index:
        # Well past the threshold, not just over it: the mechanical stage (shake) runs first and, if it
        # alone brings the history under the threshold, Pled Harness never asks for a summary. The excess is
        # the "overhead" it assumes the request carried besides the history, which shake cannot shrink.
        return int(scenarios.CONTEXT_WINDOW * 1.5)
    top = int(limit * 0.8) if end is not None else int(limit * 0.45)
    span = (end if end is not None else steps - 1) - start
    return 6000 + (top - 6000) * (index - start) // max(span, 1)


def place_compactions(positions, kept_total, steps):
    """Where the replay compacts: a compaction of the original that falls inside the run stays at its true
    place (replies kept before it); one beyond the cut goes where it sat in proportion. At least three
    replies apart and from either end; a run too short to compact has none."""
    out = []
    if steps < 8:
        return out
    for position in positions:
        place = position if position <= steps - 3 else round(position / max(kept_total, 1) * steps)
        place = max(place, out[-1] + 3 if out else 3)
        if place <= steps - 3:
            out.append(place)
    return out


def assemble(session, mapper, steps_limit):
    """(turns, kept_total, compactions): turns = [(prompt, [step...])], trimmed to `steps_limit` replies."""
    mapped, kept_before, total = [], [], 0
    for turn in session.turns:
        kept = []
        for step in turn.steps:
            kept_before.append(total)
            reply = mapper.step(step)
            if reply:
                kept.append(reply)
                total += 1
        # A reply without a call ends a run: what follows it in the original (a notice, a finished background
        # job) is a run of its own here.
        runs, current = [], []
        for reply in kept:
            current.append(reply)
            if not reply["calls"]:
                runs.append(current)
                current = []
        runs += [current] if current else []
        for number, run in enumerate(runs):
            mapped.append((mapper.clean(turn.prompt)[:PROMPT_CAP] if number == 0 else CONTINUE_PROMPT, run))
    positions = [_kept_count(kept_before, c, total) for c in session.compactions]
    turns, used = [], 0
    for prompt, kept in mapped:
        if used >= steps_limit:
            break
        kept = kept[:steps_limit - used]
        if not kept:
            continue
        if kept[-1]["calls"]:  # cut inside a turn, or an interrupted one: end it
            kept.append({"text": FINAL_TEXT, "reasoning": "", "calls": []})
        used += len(kept)
        turns.append((prompt, kept))
    return turns, total, place_compactions(positions, total, used)


def _kept_count(kept_before, raw_index, total):
    return kept_before[raw_index] if raw_index < len(kept_before) else total


def summary_text(prompts, steps):
    """The canned compaction summary: the six sections Pled Harness asks for, filled from the replay itself."""
    files, commands = [], []
    for step in steps:
        for name, args in step["calls"]:
            if name in ("read", "write", "ls") and args["path"] not in files:
                files.append(args["path"])
            elif name == "bash" and not args["command"].startswith(ECHO_HEAD):
                commands.append(args["command"].splitlines()[0][:100])
    bullets = lambda items: "\n".join(f"- {item}" for item in items) or "(none)"
    return (
        "## Goal & user constraints\n" + bullets(f'"{p[:200]}"' for p in prompts[:3]) + "\n\n"
        "## Decisions made & why\n- Keep to the files named below; read before changing.\n\n"
        "## Files touched\n" + bullets(f"`{f}` - only read" for f in files[:8]) + "\n\n"
        "## Commands run & outcomes\n" + bullets(f"`{c}`" for c in commands[:5]) + "\n\n"
        "## Open problems / next steps\n- Continue with the user's latest request.\n\n"
        "## Facts learned about the codebase\n- The layout is as the listings above show.\n"
    )


def tree_files(tree):
    out = subprocess.run(["git", "-C", tree["repo"], "ls-tree", "-r", "--name-only", tree["commit"]],
                         check=True, capture_output=True, text=True).stdout
    return set(out.splitlines())


def write_scenario(directory, name, turns, kept_total, compactions, tree, anon):
    steps = [step for _, kept in turns for step in kept]
    stops = [i for i, step in enumerate(steps) if not step["calls"]]
    os.makedirs(directory, exist_ok=True)
    for stale in os.listdir(directory):
        if re.fullmatch(r"\d{3}\.sse(\.gz)?", stale):
            os.remove(os.path.join(directory, stale))
    synth.reset_call_ids()
    for index, step in enumerate(steps):
        text = json.dumps(step, ensure_ascii=False)
        if anon.leaks(text):
            raise SystemExit(f"{name}: step {index} still holds terms of the redact map or the owner's identity; nothing written")
        body = synth.reply(step["text"], step["reasoning"], step["calls"], tokens(index, len(steps), compactions))
        mock_server.store_fixture(os.path.dirname(directory), os.path.basename(directory), index, body)
    prompts = [prompt for prompt, _ in turns]
    summary = summary_text(prompts, steps)
    meta = {"version": 1, "name": name, "prompts": prompts, "tree": {"commit": tree["commit"]} if tree else None, "steps": len(steps),
            "turn_steps": [len(kept) for _, kept in turns], "compactions": compactions, "stops": stops,
            "original_steps": kept_total}
    if anon.leaks(summary + json.dumps(prompts, ensure_ascii=False)):
        raise SystemExit(f"{name}: prompts or summary still hold redactable terms; nothing written")
    with open(os.path.join(directory, "summary.md"), "w", encoding="utf-8") as handle:
        handle.write(summary)
    with open(os.path.join(directory, "scenario.json"), "w", encoding="utf-8") as handle:
        json.dump(meta, handle, ensure_ascii=False, indent=1, sort_keys=True)
        handle.write("\n")
    return len(steps)


def env_handles():
    return [h.strip() for h in os.environ.get(HANDLES_ENV, "").split(",") if h.strip()]


def identity_terms(handles):
    terms = set(handles) | set(env_handles()) | {os.environ.get("USER", ""), os.environ.get("LOGNAME", "")}
    for key in ("user.name", "user.email"):
        value = subprocess.run(["git", "config", "--get", key], capture_output=True, text=True).stdout.strip()
        terms.add(value.split("@")[0] if key == "user.email" else value)
        if key == "user.email" and value:
            terms.add(value)
    return {t for t in terms if len(t) >= 3}


def convert(private, map_file, only, handles):
    with open(os.path.join(private, "sources.json"), encoding="utf-8") as handle:
        sources = json.load(handle)
    anon = redact.Anonymizer(map_file, identity=identity_terms(handles), home=os.path.expanduser("~"))
    done = {}
    for source in sources["sessions"]:
        if only and source["name"] != only:
            continue
        session = omp_session.load(source["path"])
        tree = source.get("tree")
        mapper = Mapper(anon, session.cwd, tree_files(tree) if tree else None)
        turns, kept_total, compactions = assemble(session, mapper, source["steps"])
        done[source["name"]] = write_scenario(os.path.join(private, source["name"]), source["name"], turns, kept_total,
                                              compactions, tree, anon)
    return done, anon.counts


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--private", default=os.path.join(HERE, "fixtures-private"))
    parser.add_argument("--map", default=None, help="redact map (default: <private>/redact-map.json)")
    parser.add_argument("--only", help="convert one named session")
    parser.add_argument("--handle", action="append", default=[], help=f"extra handle of the owner to mask (also ${HANDLES_ENV}, comma-separated)")
    args = parser.parse_args()
    map_file = args.map or os.path.join(args.private, "redact-map.json")
    if not os.path.exists(map_file):
        parser.error(f"no redact map at {map_file}: refusing to convert without one")
    done, counts = convert(args.private, map_file, args.only, args.handle)
    for name, steps in done.items():
        print(f"{name}: {steps} replies")
    print("replacements per category: " + ", ".join(f"{k}={v}" for k, v in sorted(counts.items())))


if __name__ == "__main__":
    sys.exit(main())
