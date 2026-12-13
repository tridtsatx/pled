"""Checks of the mock server's replay and record logic: python3 -m unittest scripts/pgo/test_mock_server.py"""

import argparse
import http.server
import json
import os
import tempfile
import threading
import unittest
import urllib.request

import mock_server
import synth

WORKDIR = "/tmp/pgo-test/work"


def serve(server):
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    return f"http://127.0.0.1:{server.server_address[1]}/v1"


def post(base, model, extra=None):
    body = json.dumps({"model": model, "stream": True, **(extra or {})}).encode()
    request = urllib.request.Request(base + "/chat/completions", data=body, headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=10) as response:
        return response.read()


def get(base, path):
    with urllib.request.urlopen(base + path, timeout=10) as response:
        return json.load(response)


def make_server(fixtures, record=False, private=None):
    args = argparse.Namespace(fixtures=fixtures, private_fixtures=private, workdir=WORKDIR, record=record,
                              max_steps=mock_server.DEFAULT_MAX_STEPS)
    return mock_server.Server(("127.0.0.1", 0), args)


class ReplayTest(unittest.TestCase):
    def setUp(self):
        self.fixtures = tempfile.TemporaryDirectory()
        mock_server.store_fixture(self.fixtures.name, "scn-a", 0, synth.reply(text="first {{WORKDIR}}/x"))
        mock_server.store_fixture(self.fixtures.name, "scn-a", 1, synth.reply(text="second"))
        mock_server.store_fixture(self.fixtures.name, "scn-b", 0, synth.reply(text="other"))
        self.server = make_server(self.fixtures.name)
        self.base = serve(self.server)

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.fixtures.cleanup()

    def test_requests_get_the_fixtures_of_their_model_in_order(self):
        first = post(self.base, "scn-a").decode()
        self.assertIn("first", first)
        self.assertIn(f"{WORKDIR}/x", first)
        self.assertNotIn("{{WORKDIR}}", first)
        self.assertTrue(first.endswith("data: [DONE]\n\n"))
        self.assertIn("other", post(self.base, "scn-b").decode())
        self.assertIn("second", post(self.base, "scn-a").decode())

    def test_missing_fixture_is_counted_and_answered(self):
        post(self.base, "scn-b")
        self.assertIn("Nothing more to do", post(self.base, "scn-b").decode())
        self.assertEqual(get(self.base.removesuffix("/v1"), "/__stats")["scn-b"], {"served": 2, "missing": 1, "capped": 0, "compactions": 0})

    def test_aux_model_is_canned_and_not_counted(self):
        self.assertIn("PGO training session", post(self.base, "aux").decode())
        self.assertNotIn("aux", get(self.base.removesuffix("/v1"), "/__stats"))

    def test_models_lists_scenarios(self):
        ids = [model["id"] for model in get(self.base, "/models")["data"]]
        self.assertEqual(ids, ["aux", "scn-a", "scn-b"])

    def test_large_fixture_is_gzipped_and_read_back(self):
        body = synth.reply(text="word " * 40000)
        mock_server.store_fixture(self.fixtures.name, "scn-big", 0, body)
        self.assertTrue(os.path.exists(os.path.join(self.fixtures.name, "scn-big", "000.sse.gz")))
        self.assertEqual(mock_server.load_fixture(self.fixtures.name, "scn-big", 0), body)

    def test_reply_has_reasoning_text_and_tool_calls(self):
        text = synth.reply(text="hello there", reasoning="thinking hard", tools=[("read", {"path": "a"})]).decode()
        events = [json.loads(line[6:]) for line in text.split("\n\n") if line.startswith("data: {")]
        deltas = [event["choices"][0]["delta"] for event in events if event["choices"]]
        self.assertTrue(any("reasoning_content" in delta for delta in deltas))
        self.assertTrue(any("content" in delta and delta["content"] for delta in deltas))
        calls = "".join(c["function"].get("arguments", "") for d in deltas for c in d.get("tool_calls", []))
        self.assertEqual(json.loads(calls), {"path": "a"})
        self.assertEqual(events[-1]["choices"], [])
        self.assertEqual(events[-2]["choices"][0]["finish_reason"], "tool_calls")


class FakeUpstream(http.server.BaseHTTPRequestHandler):
    seen = []

    def log_message(self, *_):
        pass

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        FakeUpstream.seen.append((self.headers.get("Authorization"), body["model"]))
        payload = synth.reply(text=f"recorded in {WORKDIR}/src")
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)


class RecordTest(unittest.TestCase):
    def test_records_the_upstream_answer_as_fixtures_without_secrets(self):
        upstream = http.server.ThreadingHTTPServer(("127.0.0.1", 0), FakeUpstream)
        upstream_base = serve(upstream)
        fixtures = tempfile.TemporaryDirectory()
        stale = os.path.join(fixtures.name, "scn-a")
        os.makedirs(stale)
        open(os.path.join(stale, "009.sse"), "w").close()
        os.environ.update(PGO_UPSTREAM_URL=upstream_base, PGO_UPSTREAM_KEY="sk-test-secret", PGO_UPSTREAM_MODEL="real-model")
        server = make_server(fixtures.name, record=True)
        base = serve(server)
        try:
            streamed = post(base, "scn-a").decode()
            post(base, "scn-a")
        finally:
            server.shutdown()
            server.server_close()
            upstream.shutdown()
            upstream.server_close()
        self.assertIn(f"{WORKDIR}/src", streamed)
        self.assertEqual(FakeUpstream.seen, [("Bearer sk-test-secret", "real-model")] * 2)
        self.assertEqual(sorted(os.listdir(stale)), ["000.sse", "001.sse"])
        with open(os.path.join(stale, "000.sse"), "rb") as handle:
            stored = handle.read()
        self.assertIn(b"{{WORKDIR}}/src", stored)
        self.assertNotIn(WORKDIR.encode(), stored)
        for name in os.listdir(stale):
            with open(os.path.join(stale, name), "rb") as handle:
                self.assertNotIn(b"sk-test-secret", handle.read())
        fixtures.cleanup()


if __name__ == "__main__":
    unittest.main()


class ParseHeadersTest(unittest.TestCase):
    def test_lines_become_headers(self):
        self.assertEqual(
            mock_server.parse_headers("x-opencode-session: pgo-1\n\nX-Other:  a: b \n"),
            {"x-opencode-session": "pgo-1", "X-Other": "a: b"},
        )

    def test_a_line_without_colon_is_refused(self):
        with self.assertRaises(SystemExit):
            mock_server.parse_headers("nonsense")
