"""convert_sessions.py on a small made-up omp session. python3 -m unittest (from scripts/pgo)"""

import json
import os
import tempfile
import unittest

import audit
import convert_sessions as cs
import mock_server
import omp_session
import redact

CWD = "/home/alice/proj"
FILES = {"src/lib.rs", "src/util/mod.rs", "Cargo.toml"}


def call(cid, name, **args):
    return {"type": "toolCall", "id": cid, "name": name, "arguments": args}


def entries():
    """user -> 2 tool steps (+ a dropped edit) -> answer; compaction; user -> tool step; an abandoned branch."""
    out, parent, counter = [{"type": "session", "cwd": CWD}], None, iter(range(1000))

    def add(kind, **fields):
        nonlocal parent
        entry = {"type": kind, "id": f"e{next(counter)}", "parentId": parent, **fields}
        out.append(entry)
        parent = entry["id"]
        return entry

    def user(text):
        add("message", message={"role": "user", "content": [{"type": "text", "text": text}]})

    def assistant(text="", calls=(), stop="toolUse"):
        add("message", message={"role": "assistant", "stopReason": stop, "content": [
            {"type": "thinking", "thinking": "hmm"}, {"type": "text", "text": text}, *calls]})

    def result(cid, name, text):
        add("message", message={"role": "toolResult", "toolCallId": cid, "toolName": name, "content": [{"type": "text", "text": text}]})

    user("please look at alice's project, mail alice@corp.org")
    assistant("reading", [call("c1", "read", path=f"{CWD}/src/lib.rs:2-4"), call("c2", "read", path="src/util"),
                          call("c3", "read", path="missing.rs"), call("c4", "read", path="skill://x")])
    result("c1", "read", "x")
    assistant("", [call("c5", "grep", pattern="fn main", path="src;src/util;nope", case=True)])
    assistant("editing", [call("c6", "edit", input="*** Begin Patch")])  # dropped with its text
    result("c6", "edit", "ok")
    fork = parent
    assistant("abandoned", [call("c7", "bash", command="ls")])  # a branch the live chain never takes
    parent = fork
    assistant("", [call("c8", "bash", command="ls src | wc -l"), call("c9", "bash", command="ssh root@box-1 uptime")])
    result("c8", "bash", "3")
    result("c9", "bash", "up 3 days\nip 8.8.8.8\n\nWall time: 1.20 seconds")
    assistant("## Done\n\n| a | b |\n|---|---|\n```rust\nfn x() {}", stop="stop")
    add("compaction", summary="s")
    user("second")
    assistant("", [call("c10", "bash", command=f"cat {CWD}/Cargo.toml")])
    assistant("", [call("c11", "bash", command="cat Cargo.toml")])
    assistant("", [call("c12", "bash", command="cat Cargo.toml")])
    assistant("", [call("c13", "bash", command="cat Cargo.toml")])
    assistant("", [call("c14", "bash", command="cat Cargo.toml")])
    return out


def anon():
    return redact.Anonymizer(None, identity=["alice"], home="/home/alice")


def session(tmp):
    path = os.path.join(tmp, "s.jsonl")
    with open(path, "w") as handle:
        handle.write("\n".join(json.dumps(e) for e in entries()))
    return omp_session.load(path)


class SessionTest(unittest.TestCase):
    def test_live_chain_turns_steps_results_and_compaction(self):
        with tempfile.TemporaryDirectory() as tmp:
            s = session(tmp)
        self.assertEqual(s.cwd, CWD)
        self.assertEqual([len(t.steps) for t in s.turns], [5, 5])
        self.assertNotIn("abandoned", [step.text for t in s.turns for step in t.steps])
        self.assertEqual(s.turns[0].steps[0].calls[0].name, "read")
        self.assertEqual(s.turns[0].steps[3].calls[1].result, "up 3 days\nip 8.8.8.8\n\nWall time: 1.20 seconds")
        self.assertEqual(s.compactions, [5])


class IdentityTermsTest(unittest.TestCase):
    def test_handles_come_from_the_argument_and_the_environment_only(self):
        saved = os.environ.get(cs.HANDLES_ENV)
        try:
            os.environ.pop(cs.HANDLES_ENV, None)
            self.assertEqual(cs.env_handles(), [])
            self.assertNotIn("handle-a", cs.identity_terms([]))
            os.environ[cs.HANDLES_ENV] = " handle-a, handle-b ,,"
            self.assertEqual(cs.env_handles(), ["handle-a", "handle-b"])
            terms = cs.identity_terms(["handle-c"])
            self.assertTrue({"handle-a", "handle-b", "handle-c"} <= terms)
        finally:
            if saved is None:
                os.environ.pop(cs.HANDLES_ENV, None)
            else:
                os.environ[cs.HANDLES_ENV] = saved


class MapperTest(unittest.TestCase):
    def setUp(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.session = session(tmp)
        self.mapper = cs.Mapper(anon(), CWD, FILES)
        self.steps = self.session.turns[0].steps

    def test_reads_greps_and_the_rest(self):
        first = self.mapper.step(self.steps[0])
        self.assertEqual(first["calls"], [("read", {"path": "src/lib.rs", "offset": 2, "limit": 3}), ("ls", {"path": "src/util"})])
        grep = self.mapper.step(self.steps[1])["calls"]
        self.assertEqual([c[1]["path"] for c in grep], ["src", "src/util"])
        self.assertEqual(grep[0][1]["pattern"], "fn main")
        self.assertIsNone(self.mapper.step(self.steps[2]))  # edit: dropped with its text

    def test_bash_runs_when_read_only_and_is_echoed_otherwise(self):
        calls = self.mapper.step(self.steps[3])["calls"]
        self.assertEqual(calls[0], ("bash", {"command": "ls src | wc -l", "timeout_secs": 20}))
        self.assertEqual(calls[1][1]["command"], "cat <<'PGO_ECHO'\nup 3 days\nip 192.0.2.1\nPGO_ECHO")

    def test_without_a_tree_reads_are_echoed_and_writes_kept(self):
        bare = cs.Mapper(anon(), CWD, None)
        read = omp_session.Call("read", {"path": "a.txt"}, "line1\nline2")
        self.assertEqual(bare.call(read), [("bash", {"command": "cat <<'PGO_ECHO'\nline1\nline2\nPGO_ECHO"})])
        write = omp_session.Call("write", {"path": "n/a.md", "content": "hi"})
        self.assertEqual(bare.call(write), [("write", {"path": "n/a.md", "content": "hi"})])
        self.assertEqual(bare.call(omp_session.Call("write", {"path": "../a.md", "content": "hi"})), [])
        self.assertEqual(cs.Mapper(anon(), CWD, FILES).call(write), [])  # a tree is read-only

    def test_text_is_anonymized_and_fences_closed(self):
        step = self.mapper.step(self.steps[0])
        self.assertEqual(step["text"], "reading")
        final = self.mapper.step(self.steps[4])
        self.assertTrue(final["text"].endswith("```") and final["text"].count("```") % 2 == 0)

    def test_echo_never_holds_its_own_delimiter_and_is_capped(self):
        big = omp_session.Call("bash", {"command": "ssh x"}, "PGO_ECHO\n" + "line\n" * 5000)
        command = self.mapper.call(big)[0][1]["command"]
        self.assertTrue(audit.is_echo(command))
        self.assertLess(len(command), cs.ECHO_CAP + 100)
        self.assertIn("[... truncated]", command)

    def test_every_mapped_call_passes_the_audit(self):
        for turn in self.session.turns:
            for step in turn.steps:
                for c in (self.mapper.step(step) or {"calls": []})["calls"]:
                    self.assertEqual(audit.audit_body(cs.synth.reply(tools=[c])), [], c)


class SafeCommandTest(unittest.TestCase):
    def test_table(self):
        for command in ("ls -la src", "cat a.txt | head -5", "grep -rn 'fn x' src 2>&1 | wc -l", "find . -name '*.rs'", "ls && pwd"):
            self.assertTrue(cs.safe_command(command), command)
        for command in ("rm -rf x", "ssh host ls", "cat a > b", "ls; rm x", "echo $(id)", "echo `id`", "cat ../x", "cat /etc/passwd",
                        "find . -delete", "find . -exec rm {} +", "ls &", "git status", "sed -i s/a/b/ f", "cat ~/x", "echo $HOME",
                        "ls\nrm x", "cat a | sh"):
            self.assertFalse(cs.safe_command(command), command)


class AssembleTest(unittest.TestCase):
    def build(self, limit):
        with tempfile.TemporaryDirectory() as tmp:
            s = session(tmp)
        return cs.assemble(s, cs.Mapper(anon(), CWD, FILES), limit)

    def test_trim_ends_every_turn_with_an_answer(self):
        turns, total, _ = self.build(5)
        self.assertEqual(total, 9)  # 4 kept in turn one (the edit step is dropped), 5 in turn two
        self.assertEqual([len(kept) for _, kept in turns], [4, 2])
        self.assertEqual(turns[1][1][-1]["text"], cs.FINAL_TEXT)
        self.assertTrue(all(not kept[-1]["calls"] for _, kept in turns))

    def test_an_answer_in_mid_turn_splits_the_turn_into_runs(self):
        reply = lambda calls: {"text": "t", "reasoning": "", "calls": calls}
        step = lambda text, calls: omp_session.Step(text, "", calls)
        turn = omp_session.Turn("go", [step("a", [omp_session.Call("bash", {"command": "ls"})]), step("answer", []), step("b", [omp_session.Call("bash", {"command": "ls"})]), step("again", [])])
        turns, total, _ = cs.assemble(omp_session.Session(CWD, [turn], []), cs.Mapper(anon(), CWD, FILES), 50)
        self.assertEqual([(p, len(k)) for p, k in turns], [("go", 2), (cs.CONTINUE_PROMPT, 2)])

    def test_prompt_is_anonymized(self):
        turns, _, _ = self.build(50)
        self.assertEqual(turns[0][0], "please look at user's project, mail user1@example.com")

    def test_compactions_are_placed_proportionally_inside_the_run(self):
        self.assertEqual(cs.place_compactions([4, 8], 8, 10), [4])  # the second would sit too close to the end
        self.assertEqual(cs.place_compactions([300, 590], 618, 70), [34, 67])  # both beyond the cut: proportional
        self.assertEqual(cs.place_compactions([254, 546], 564, 300), [254, 290])  # one inside stays true
        self.assertEqual(cs.place_compactions([4], 8, 6), [])  # too short to compact

    def test_token_ramp_crosses_the_threshold_exactly_at_a_compaction(self):
        limit = int(cs.scenarios.CONTEXT_WINDOW * cs.scenarios.COMPACT_THRESHOLD)
        values = [cs.tokens(i, 20, [5, 12]) for i in range(20)]
        self.assertTrue(all(v < limit for i, v in enumerate(values) if i not in (5, 12)))
        self.assertGreater(values[5], cs.scenarios.CONTEXT_WINDOW)
        self.assertGreater(values[12], cs.scenarios.CONTEXT_WINDOW)
        self.assertLess(values[6], values[11])  # restarts low after the first one
        self.assertLess(values[6], 20000)


class WriteTest(unittest.TestCase):
    def write(self, out):
        with tempfile.TemporaryDirectory() as tmp:
            s = session(tmp)
        a = anon()
        turns, total, comp = cs.assemble(s, cs.Mapper(a, CWD, FILES), 50)
        n = cs.write_scenario(os.path.join(out, "priv-x"), "priv-x", turns, total, [3], {"repo": "r", "commit": "c"}, a)
        return n

    def snapshot(self, out):
        base = os.path.join(out, "priv-x")
        out = {}
        for name in sorted(os.listdir(base)):
            with open(os.path.join(base, name), "rb") as handle:
                out[name] = handle.read()
        return out

    def test_rerun_is_byte_identical_and_complete(self):
        with tempfile.TemporaryDirectory() as out:
            n = self.write(out)
            first = self.snapshot(out)
            self.write(out)
            self.assertEqual(first, self.snapshot(out))
            meta = json.loads(first["scenario.json"])
            self.assertEqual((meta["steps"], meta["compactions"], len(meta["prompts"])), (n, [3], 2))
            self.assertEqual(meta["tree"], {"commit": "c"})  # the repository path stays in sources.json
            self.assertIn(b"## Open problems / next steps", first["summary.md"])
            self.assertEqual(audit.audit_fixtures(out), [])
            self.assertIsNotNone(mock_server.load_fixture(out, "priv-x", n - 1))
            self.assertIsNone(mock_server.load_fixture(out, "priv-x", n))

    def test_a_remaining_term_aborts_before_anything_is_written(self):
        with tempfile.TemporaryDirectory() as out, tempfile.TemporaryDirectory() as tmp:
            s = session(tmp)
            a = anon()
            a.leaks = lambda text: ["person"]
            turns, total, _ = cs.assemble(s, cs.Mapper(a, CWD, FILES), 50)
            with self.assertRaises(SystemExit):
                cs.write_scenario(os.path.join(out, "priv-x"), "priv-x", turns, total, [], None, a)
            self.assertEqual(os.listdir(os.path.join(out, "priv-x")), [])


if __name__ == "__main__":
    unittest.main()
