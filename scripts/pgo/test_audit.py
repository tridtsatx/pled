"""The fixture audit. python3 -m unittest (from scripts/pgo)"""

import json
import tempfile
import unittest

import audit
import mock_server
import synth


def reply(*tools):
    return synth.reply(text="ok", tools=list(tools))


class EchoTest(unittest.TestCase):
    """convert_sessions.py's `cat` of a recording is data; anything else around it is still scanned."""

    def test_the_recorded_text_is_not_scanned_but_nothing_may_follow_it(self):
        echo = "cat <<'PGO_ECHO'\nsee /etc/passwd and ~/x and ../y\nPGO_ECHO"
        self.assertEqual(audit.audit_body(reply(("bash", {"command": echo}))), [])
        for escape in (echo + "\ncat /etc/passwd", "cat <<'PGO_ECHO'\nx\nPGO_ECHO\ncat /etc/passwd\nPGO_ECHO",
                       "cat /etc/passwd <<'PGO_ECHO'\nx\nPGO_ECHO"):
            self.assertTrue(audit.audit_body(reply(("bash", {"command": escape}))), escape)
        self.assertTrue(audit.audit_body(reply(("read", {"path": echo}))))  # only bash gets the exemption


class ProblemsTest(unittest.TestCase):
    def flagged(self, text):
        return bool(audit.problems(text))

    def test_escapes_are_flagged(self):
        for text in ("ls /home", "cd ~ && ls", "cat ~/.ssh/id_rsa", "echo $HOME", "ls ${HOME}/x", "ls ../..", "cat /etc/passwd",
                     "grep -rn fn /home/user/src", "find / -name x", "x=/root"):
            self.assertTrue(self.flagged(text), text)

    def test_work_dir_and_relative_paths_pass(self):
        for text in ("{{WORKDIR}}/crates/a.rs", "crates/*/src/*.rs", "**/Cargo.toml", "./a/b", "wc -l a | sort -n | tail -8",
                     "sed 's/a/b/' f", "curl http://host/x", "ls 2>/dev/null", "/usr/bin/env python3 x.py", "/bin/ls", "for i in 0..3"):
            self.assertFalse(self.flagged(text), text)


class FixtureAuditTest(unittest.TestCase):
    def audit(self, **scenarios):
        with tempfile.TemporaryDirectory() as tmp:
            for name, bodies in scenarios.items():
                for index, body in enumerate(bodies):
                    mock_server.store_fixture(tmp, name, index, body)
            return audit.audit_fixtures(tmp)

    def test_clean_fixtures_pass(self):
        self.assertEqual(self.audit(a=[reply(("read", {"path": "{{WORKDIR}}/x"}), ("bash", {"command": "ls crates"}))]), [])

    def test_offender_is_named_by_scenario_and_index(self):
        found = self.audit(a=[reply(("ls", {"path": "."})), reply(("bash", {"command": "ls /home"}))], b=[reply(("read", {"path": "~/x"}))])
        self.assertEqual(len(found), 2)
        self.assertTrue(found[0].startswith("a/001 bash: absolute path /home"), found[0])
        self.assertTrue(found[1].startswith("b/000 read: ~"), found[1])

    def test_file_contents_and_grep_patterns_are_not_scanned(self):
        body = reply(("write", {"path": "n.md", "content": "see /home and ~ and .. here"}),
                     ("edit", {"path": "n.md", "old_string": "/etc", "new_string": "$HOME"}),
                     ("grep", {"pattern": "/home", "path": "."}))
        self.assertEqual(self.audit(a=[body]), [])

    def test_batch_nested_calls_are_scanned(self):
        body = reply(("batch", {"ops": [{"tool": "read", "input": {"path": "a"}}, {"tool": "ls", "input": {"path": "/mnt/x"}}]}))
        self.assertIn("absolute path /mnt/x", self.audit(a=[body])[0])

    def test_arguments_split_over_chunks_are_reassembled(self):
        text = synth.reply(tools=[("bash", {"command": "ls /root " + "x" * 300})]).decode()
        self.assertEqual(json.loads(audit.tool_calls(text.encode())[0][1])["command"][:8], "ls /root")

    def test_committed_fixtures_are_clean(self):
        self.assertEqual(audit.audit_fixtures(mock_server.os.path.join(mock_server.HERE, "fixtures")), [])


if __name__ == "__main__":
    unittest.main()
