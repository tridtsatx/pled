"""The private scenarios of a training run: converted real sessions, present only on the owner's machine.

convert_sessions.py writes them to scripts/pgo/fixtures-private/ (gitignored). train.py looks there by
default and goes on without them when the directory is missing or empty: a checkout elsewhere trains on
the committed scenarios alone. A scenario whose source tree cannot be exported is skipped with a warning.

A scenario is a directory with `scenario.json` (prompts, optional `tree` = {"commit"}), the fixtures
NNN.sse[.gz] and summary.md. The path of the tree's repository is not copied into the scenario: it is
read from `sources.json` next to the scenarios, the one place that names the owner's files.
"""

import json
import os
import subprocess


class Private:
    def __init__(self, name, meta, directory):
        self.name, self.directory = name, directory
        self.prompts = meta["prompts"]
        self.tree = meta.get("tree")
        self.steps = meta.get("steps", 0)


def load(directory):
    """The scenarios in `directory`, by name; [] when it holds none."""
    if not directory or not os.path.isdir(directory):
        return []
    found = []
    repos = _repos(directory)
    for name in sorted(os.listdir(directory)):
        meta_file = os.path.join(directory, name, "scenario.json")
        if os.path.isfile(meta_file):
            with open(meta_file, encoding="utf-8") as handle:
                meta = json.load(handle)
            if meta.get("version") == 1 and meta.get("prompts"):
                if meta.get("tree"):
                    meta["tree"] = {"repo": repos.get(name), **meta["tree"]}
                found.append(Private(name, meta, os.path.join(directory, name)))
    return found


def _repos(directory):
    try:
        with open(os.path.join(directory, "sources.json"), encoding="utf-8") as handle:
            return {s["name"]: s["tree"]["repo"] for s in json.load(handle)["sessions"] if s.get("tree")}
    except (OSError, ValueError, KeyError):
        return {}


def export_tree(tree, destination):
    """`git archive` of tree["commit"] unpacked into `destination`; None on success, else why not."""
    if not tree.get("repo"):
        return "the repository of its tree is not named in sources.json"
    try:
        os.makedirs(destination, exist_ok=True)
        with subprocess.Popen(["git", "-C", tree["repo"], "archive", tree["commit"]],
                              stdout=subprocess.PIPE, stderr=subprocess.DEVNULL) as archive:
            unpack = subprocess.run(["tar", "-x", "-C", destination], stdin=archive.stdout, capture_output=True)
            archive.stdout.close()
            if archive.wait() or unpack.returncode:
                return f"git archive of the tree failed (exit {archive.returncode}/{unpack.returncode})"
    except OSError as error:
        return f"cannot export the tree: {error.strerror}"
    return None
