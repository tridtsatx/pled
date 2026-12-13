"""Scans recorded tool calls for reaching outside the sample tree (python3 stdlib only).

    audit.py [FIXTURES_DIR]      exit 1 and a list of `scenario/index tool: problem in 'argument'`

train.py runs it before a replay and after a recording. It parses each fixture's SSE body,
reassembles the tool-call arguments and flags, in every string argument except file contents:

  - an absolute path outside `{{WORKDIR}}` that is not a harmless system tool (ALLOWED_PREFIXES);
    this covers /home /root /mnt /media /etc and the rest;
  - `~`, `$HOME`, `${HOME}`;
  - a `..` path component (it may climb out of the work dir).

ponytail: this is a heuristic over text, not a shell parser. A model can hide a path behind
variables, `cd` chains or generated strings, and legitimate `s/a/b/`-style text may trip it. It
catches the careless wandering that happened once; the bwrap sandbox (sandbox.py) is the real
boundary. `--allow-unsafe-fixtures` in train.py overrides a false positive.
"""

import json
import os
import re
import sys

import mock_server

ALLOWED_PREFIXES = ("/usr/bin/", "/usr/sbin/", "/bin/", "/sbin/", "/dev/null", "/dev/stdin", "/dev/stdout", "/dev/stderr")
# Keys holding what is written into files, not where anything is read or run.
CONTENT_KEYS = {"content", "new_string", "old_string", "edits"}
# A `/path` that does not continue a word, `.`, `~`, `$`, `{}`, `:`, `/`, `*`, `]` or `-`: so `a/b`, `./x`,
# `http://h` and `{{WORKDIR}}/x` are not absolute paths.
ABSOLUTE = re.compile(r"(?<![\w.~${}:/*\]-])/[\w.@+-]+(?:/[^\s'\"`;|&<>()$*?\[\]]*)?")
ROOT = re.compile(r"(?:^|[\s='\":])/(?:$|[\s'\"])")  # `find /`
TILDE = re.compile(r"(?:^|[\s='\":(])~(?:[/\w]|$|\s)")
HOME_VAR = re.compile(r"\$\{?HOME\b")
DOTDOT = re.compile(r"(?:^|[\s='\":(/])\.\.(?:/|$|[\s'\";)])")


def tool_calls(body):
    """[(name, arguments_json_text)] of one SSE reply, chunks reassembled per tool-call index."""
    calls = {}
    for line in body.decode("utf-8", "replace").splitlines():
        if not line.startswith("data: {"):
            continue
        try:
            event = json.loads(line[6:])
        except ValueError:
            continue
        for choice in event.get("choices") or []:
            for call in choice.get("delta", {}).get("tool_calls") or []:
                entry = calls.setdefault((choice.get("index", 0), call.get("index", 0)), ["", ""])
                function = call.get("function") or {}
                entry[0] = function.get("name") or entry[0]
                entry[1] += function.get("arguments") or ""
    return [tuple(entry) for entry in calls.values()]


# What convert_sessions.py makes of a command it must not run: `cat` of an anonymized recording. The body
# is data, so it is not scanned; the delimiter is quoted (no expansion) and nothing may follow it.
ECHO_HEAD, ECHO_TAIL = "cat <<'PGO_ECHO'\n", "\nPGO_ECHO"


def is_echo(command):
    """Exactly one here-document, which only its last line closes."""
    if not (command.startswith(ECHO_HEAD) and command.endswith(ECHO_TAIL)):
        return False
    return "PGO_ECHO" not in command[len(ECHO_HEAD):-len(ECHO_TAIL)].split("\n")


def strings(node, tool):
    """Every string argument worth checking (a `batch` nests calls: `tool` follows the nesting)."""
    if isinstance(node, str):
        if tool == "bash" and is_echo(node):
            return
        yield node
    elif isinstance(node, list):
        for item in node:
            yield from strings(item, tool)
    elif isinstance(node, dict):
        tool = node["tool"] if isinstance(node.get("tool"), str) else tool
        for key, value in node.items():
            if key in CONTENT_KEYS or (key == "pattern" and tool == "grep"):  # a grep pattern is a regex
                continue
            yield from strings(value, tool)


def problems(text):
    """Why one argument string may leave the work dir; [] when it looks fine."""
    found = [f"absolute path {m.group(0)}" for m in ABSOLUTE.finditer(text) if not m.group(0).startswith(ALLOWED_PREFIXES)]
    for label, pattern in (("absolute path /", ROOT), ("~", TILDE), ("$HOME", HOME_VAR), ("..", DOTDOT)):
        if pattern.search(text):
            found.append(label)
    return found


def audit_body(body):
    """[(tool, problem, argument excerpt)] for one fixture body."""
    out = []
    for name, raw in tool_calls(body):
        try:
            arguments = json.loads(raw)
        except ValueError:
            out.append((name, "arguments are not JSON", raw[:80]))
            continue
        for text in strings(arguments, name):
            out += [(name, why, text[:80]) for why in problems(text)]
    return out


def audit_fixtures(fixtures):
    """Findings for every fixture under `fixtures`: ["scn-x/003 bash: absolute path /home in 'ls /home'"]."""
    findings = []
    for scenario in mock_server.scenarios_on_disk(fixtures):
        index = 0
        while (body := mock_server.load_fixture(fixtures, scenario, index)) is not None:
            findings += [f"{scenario}/{index:03d} {tool}: {why} in {excerpt!r}" for tool, why, excerpt in audit_body(body)]
            index += 1
    return findings


if __name__ == "__main__":
    found = audit_fixtures(sys.argv[1] if len(sys.argv) > 1 else os.path.join(mock_server.HERE, "fixtures"))
    print("\n".join(found) or "fixtures: no path leaves the work dir")
    sys.exit(1 if found else 0)
