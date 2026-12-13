"""Private scenarios: the loader, the tree export, compaction answers, the read-only bind. python3 -m unittest"""

import json
import os
import subprocess
import tempfile
import unittest

import mock_server
import private
import sandbox
import scenarios
import synth
from test_mock_server import get, make_server, post, serve


def make_private(root, name="priv-x", tree=None, prompts=("first",)):
    directory = os.path.join(root, name)
    os.makedirs(directory)
    with open(os.path.join(directory, "scenario.json"), "w") as handle:
        json.dump({"version": 1, "name": name, "prompts": list(prompts), "tree": tree, "steps": 2}, handle)
    return directory


class LoaderTest(unittest.TestCase):
    def test_missing_or_empty_directory_is_no_scenarios(self):
        with tempfile.TemporaryDirectory() as root:
            self.assertEqual(private.load(os.path.join(root, "absent")), [])
            self.assertEqual(private.load(None), [])
            self.assertEqual(private.load(root), [])
            os.makedirs(os.path.join(root, "not-a-scenario"))
            open(os.path.join(root, "redact-map.json"), "w").close()
            self.assertEqual(private.load(root), [])

    def test_scenarios_are_listed_by_name(self):
        with tempfile.TemporaryDirectory() as root:
            make_private(root, "priv-b", prompts=("one", "two"))
            make_private(root, "priv-a", tree={"commit": "c"})
            with open(os.path.join(root, "sources.json"), "w") as handle:
                json.dump({"version": 1, "sessions": [{"name": "priv-a", "path": "p", "steps": 1, "tree": {"repo": "r", "commit": "c"}}]}, handle)
            found = private.load(root)
            self.assertEqual([p.name for p in found], ["priv-a", "priv-b"])
            self.assertEqual(found[1].prompts, ["one", "two"])
            self.assertEqual(found[0].tree, {"repo": "r", "commit": "c"})

    def test_add_registers_a_run_scenario_and_its_model(self):
        before = (dict(scenarios.RUN), list(scenarios.ALL))
        try:
            scenarios.add("priv-zz", ["a", "b"])
            self.assertEqual(scenarios.RUN["priv-zz"], ["a", "b"])
            self.assertIn("priv-zz", scenarios.ALL)
        finally:
            scenarios.RUN.clear()
            scenarios.RUN.update(before[0])
            scenarios.ALL[:] = before[1]


class ExportTest(unittest.TestCase):
    def git(self, repo, *args):
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@localhost", "-C", repo, *args], check=True, capture_output=True)

    def test_the_commit_is_exported_not_the_worktree(self):
        with tempfile.TemporaryDirectory() as repo, tempfile.TemporaryDirectory() as out:
            self.git(repo, "init", "-q", "-b", "main")
            with open(os.path.join(repo, "a.txt"), "w") as handle:
                handle.write("v1")
            self.git(repo, "add", "-A")
            self.git(repo, "commit", "-q", "-m", "one")
            sha = subprocess.run(["git", "-C", repo, "rev-parse", "HEAD"], check=True, capture_output=True, text=True).stdout.strip()
            with open(os.path.join(repo, "a.txt"), "w") as handle:
                handle.write("v2")
            dest = os.path.join(out, "trees", "t")
            self.assertIsNone(private.export_tree({"repo": repo, "commit": sha}, dest))
            with open(os.path.join(dest, "a.txt")) as handle:
                self.assertEqual(handle.read(), "v1")

    def test_a_missing_commit_is_reported_not_raised(self):
        with tempfile.TemporaryDirectory() as repo, tempfile.TemporaryDirectory() as out:
            self.git(repo, "init", "-q", "-b", "main")
            self.assertIn("failed", private.export_tree({"repo": repo, "commit": "deadbeef"}, os.path.join(out, "t")))
            self.assertIn("cannot", private.export_tree({"repo": repo, "commit": "x"}, "/proc/nope/t"))
            self.assertIn("sources.json", private.export_tree({"repo": None, "commit": "x"}, os.path.join(out, "u")))


class MockTest(unittest.TestCase):
    def setUp(self):
        self.public, self.priv = tempfile.TemporaryDirectory(), tempfile.TemporaryDirectory()
        mock_server.store_fixture(self.public.name, "scn-a", 0, synth.reply(text="public"))
        make_private(self.priv.name)
        mock_server.store_fixture(self.priv.name, "priv-x", 0, synth.reply(text="reply one"))
        mock_server.store_fixture(self.priv.name, "priv-x", 1, synth.reply(text="reply two"))
        with open(os.path.join(self.priv.name, "priv-x", "summary.md"), "w") as handle:
            handle.write("## Goal & user constraints\ncanned")
        self.server = make_server(self.public.name, private=self.priv.name)
        self.base = serve(self.server)

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.public.cleanup()
        self.priv.cleanup()

    def test_scenarios_come_from_either_directory(self):
        self.assertIn(b"public", post(self.base, "scn-a"))
        self.assertIn(b"reply one", post(self.base, "priv-x"))
        models = {m["id"] for m in get(self.base, "/models")["data"]}
        self.assertTrue({"scn-a", "priv-x"} <= models)

    def test_a_compaction_request_gets_the_summary_and_keeps_its_place_in_the_fixtures(self):
        self.assertIn(b"reply one", post(self.base, "priv-x"))
        in_place = {"messages": [{"role": "user", "content": "[Context compaction. This is not a request from the user: summarize]"}]}
        self.assertIn(b"canned", post(self.base, "priv-x", in_place))
        transcript = {"messages": [{"role": "system", "content": "You are a precise summarizer of a coding-agent session. never answer"}]}
        self.assertIn(b"canned", post(self.base, "priv-x", transcript))
        self.assertIn(b"reply two", post(self.base, "priv-x"))
        stats = get(self.base.removesuffix("/v1"), "/__stats")["priv-x"]
        self.assertEqual((stats["served"], stats["compactions"], stats["missing"]), (2, 2, 0))

    def test_a_scenario_without_summary_gets_a_generic_one_that_pled_accepts(self):
        mock_server.store_fixture(self.priv.name, "priv-y", 0, synth.reply(text="y"))
        body = post(self.base, "priv-y", {"messages": [{"role": "user", "content": "[Context compaction. This is not a request from the user"}]})
        for heading in (b"Goal & user constraints", b"Open problems"):
            self.assertIn(heading, body)


class SandboxTest(unittest.TestCase):
    def test_the_tree_is_a_read_only_bind_after_the_scratch_bind(self):
        args = sandbox.bwrap_argv(["/opt/pled/pled"], root="/tmp/pgo-t", work="/tmp/pgo-t/work", binary="/b",
                                  ro_binds=["/tmp/pgo-t/trees/priv-x"])
        i = args.index("--ro-bind", args.index("--bind"))
        self.assertEqual(args[i:i + 3], ["--ro-bind", "/tmp/pgo-t/trees/priv-x", "/tmp/pgo-t/trees/priv-x"])


if __name__ == "__main__":
    unittest.main()
