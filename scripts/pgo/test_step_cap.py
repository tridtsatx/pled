"""The recorder's step cap. python3 -m unittest (from scripts/pgo)"""

import http.server
import os
import tempfile
import unittest

import mock_server
import synth
from test_mock_server import make_server, post, serve

CAP_START = b"Step limit"  # the first chunk of CAP_TEXT
TOOL_RESULT = {"messages": [{"role": "user", "content": "go"}, {"role": "tool", "content": "r"}]}
USER_TURN = {"messages": [{"role": "user", "content": "go"}]}


class FakeUpstream(http.server.BaseHTTPRequestHandler):
    hits = 0

    def log_message(self, *_):
        pass

    def do_POST(self):
        self.rfile.read(int(self.headers["Content-Length"]))
        FakeUpstream.hits += 1
        payload = synth.reply(text="real", tools=[("ls", {"path": "."})])
        self.send_response(200)
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


class StepCapTest(unittest.TestCase):
    def setUp(self):
        FakeUpstream.hits = 0
        self.upstream = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeUpstream)
        os.environ.update(PGO_UPSTREAM_URL=serve(self.upstream), PGO_UPSTREAM_KEY="k", PGO_UPSTREAM_MODEL="m")
        self.fixtures = tempfile.TemporaryDirectory()
        self.server = make_server(self.fixtures.name, record=True)
        self.server.max_steps = 3
        self.base = serve(self.server)

    def tearDown(self):
        for server in (self.server, self.upstream):
            server.shutdown()
            server.server_close()
        self.fixtures.cleanup()

    def test_requests_past_the_cap_are_synthesized_and_stored(self):
        replies = [post(self.base, "scn-a", USER_TURN if i == 0 else TOOL_RESULT) for i in range(5)]
        self.assertEqual(FakeUpstream.hits, 3)
        self.assertNotIn(CAP_START, b"".join(replies[:3]))
        for body in replies[3:]:
            self.assertIn(CAP_START, body)
            self.assertIn(b'"finish_reason":"stop"', body)
        self.assertEqual(mock_server.load_fixture(self.fixtures.name, "scn-a", 4), replies[4])
        self.assertEqual(self.server.stats()["scn-a"]["capped"], 2)

    def test_a_new_prompt_starts_a_new_count(self):
        for i in range(4):
            post(self.base, "scn-a", USER_TURN if i == 0 else TOOL_RESULT)
        post(self.base, "scn-a", USER_TURN)
        self.assertEqual(FakeUpstream.hits, 4)

    def test_without_turn_boundaries_the_backstop_still_bounds_the_scenario(self):
        for _ in range(3 * mock_server.BACKSTOP_TURNS + 5):
            post(self.base, "scn-a", USER_TURN)
        self.assertEqual(FakeUpstream.hits, 3 * mock_server.BACKSTOP_TURNS)


if __name__ == "__main__":
    unittest.main()
