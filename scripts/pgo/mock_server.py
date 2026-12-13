#!/usr/bin/env python3
"""Mock OpenAI-compatible server for the PGO training run (python3 stdlib only).

Replay (default), used by scripts/pgo/train.sh:

    mock_server.py [--fixtures DIR] [--workdir DIR] [--port N] [--port-file FILE]

  POST /v1/chat/completions answers with the recorded SSE body
  <fixtures>/<scenario>/<index>.sse[.gz]. The scenario is the request's `model`, the index
  counts that model's requests since start (bodies are not hashed: they carry dates and
  paths). The model `aux` (session titles) gets a canned answer and is not counted.
  GET /v1/models lists the scenarios. GET /__stats reports served / missing fixtures.
  `{{WORKDIR}}` inside a fixture becomes --workdir, the sample tree of the training run.
  --private-fixtures DIR adds a second fixtures directory (convert_sessions.py's output); a scenario
  is looked up in --fixtures first. A request that asks Pled Harness's compaction summary (the in-place or
  the transcript prompt, see COMPACTION_MARKERS) is answered with <scenario>/summary.md and does not
  use up a fixture index: the fixtures stay the model's replies, whenever Pled Harness compacts.

Record, one command (needs a real OpenAI-compatible endpoint; run it from the repo root):

    PGO_UPSTREAM_URL=https://api.example.com/v1 PGO_UPSTREAM_KEY=sk-... \\
    PGO_UPSTREAM_MODEL=some-model [PGO_UPSTREAM_PROXY=http://host:3128] \\
    [PGO_UPSTREAM_HEADERS='x-opencode-session: pgo-1'] \\
    scripts/pgo/train.sh --record target/release/pled

  PGO_UPSTREAM_HEADERS: extra request headers, one `Name: value` per line, for gateways that
  route on their own header (OpenCode Go answers 400 MissingSessionID without
  `x-opencode-session`).

  Same server, but each scenario request is forwarded to the upstream (with `model` replaced by
  PGO_UPSTREAM_MODEL) and the SSE body is stored as the next fixture of that scenario, workdir
  paths turned into `{{WORKDIR}}`. A scenario's old fixtures are deleted when its first request
  arrives. Only response bodies are stored: request headers, the key and request bodies are
  never logged or written. Bodies over 64 KiB are gzipped.
  Recording is bounded: a model that keeps calling tools gets, after PGO_RECORD_MAX_STEPS
  requests (default 12) within one prompt, a synthesized final text reply instead of the
  upstream (stored as that step's fixture, so replay matches), see `--max-steps`. The GUI scenario is not recorded
  (its fixtures stay as they are). Afterwards replay once to check the pair still agrees:
  `scripts/pgo/train.sh BINARY`, then commit scripts/pgo/fixtures (keep it near 2 MiB).
"""

import argparse
import gzip
import http.client
import http.server
import json
import os
import re
import shutil
import sys
import threading
import time
import urllib.error
import urllib.request

import synth

HERE = os.path.dirname(os.path.abspath(__file__))
AUX_MODEL = "aux"
WORKDIR_TOKEN = b"{{WORKDIR}}"
GZIP_OVER = 64 * 1024
DEFAULT_MAX_STEPS = 12
# Backstop when the turn boundaries cannot be told apart: no scenario has more prompts than this.
BACKSTOP_TURNS = 4
# Text only a compaction request carries: the in-place summary's trailing message and the summarizer's
# system prompt (crates/pled-harness-core/src/compaction/prompt.rs).
COMPACTION_MARKERS = (b"[Context compaction. This is not a request from the user", b"You are a precise summarizer of a coding-agent session")
GENERIC_SUMMARY = "## Goal & user constraints\n(none)\n\n## Decisions made & why\n(none)\n\n## Files touched\n(none)\n\n## Commands run & outcomes\n(none)\n\n## Open problems / next steps\n(none)\n\n## Facts learned about the codebase\n(none)\n"
CAP_TEXT = "Step limit reached while recording: stopping here with what has been gathered so far."


def parse_headers(text):
    """`Name: value` lines -> dict; blank lines are skipped, a line without a colon is an error."""
    headers = {}
    for line in text.splitlines():
        if not line.strip():
            continue
        name, sep, value = line.partition(":")
        if not sep or not name.strip():
            raise SystemExit(f"PGO_UPSTREAM_HEADERS: not a 'Name: value' line: {line!r}")
        headers[name.strip()] = value.strip()
    return headers
# Event boundaries in an SSE body, kept on the preceding piece.
EVENT_END = re.compile(rb"(?<=\n\n)|(?<=\r\n\r\n)")


def fixture_path(fixtures, scenario, index):
    return os.path.join(fixtures, scenario, f"{index:03d}.sse")


def load_fixture(fixtures, scenario, index):
    base = fixture_path(fixtures, scenario, index)
    if os.path.exists(base):
        with open(base, "rb") as handle:
            return handle.read()
    if os.path.exists(base + ".gz"):
        with gzip.open(base + ".gz", "rb") as handle:
            return handle.read()
    return None


def store_fixture(fixtures, scenario, index, body):
    base = fixture_path(fixtures, scenario, index)
    os.makedirs(os.path.dirname(base), exist_ok=True)
    if len(body) > GZIP_OVER:
        with gzip.GzipFile(base + ".gz", "wb", mtime=0) as handle:
            handle.write(body)
    else:
        with open(base, "wb") as handle:
            handle.write(body)


def scenarios_on_disk(fixtures):
    if not os.path.isdir(fixtures):
        return []
    return sorted(d for d in os.listdir(fixtures) if os.path.isdir(os.path.join(fixtures, d)))


def locate(directories, scenario):
    """The first of `directories` that holds a folder for `scenario`, else the first one."""
    return next((d for d in directories if os.path.isdir(os.path.join(d, scenario))), directories[0])


def is_compaction(raw):
    return any(marker in raw for marker in COMPACTION_MARKERS)


class Server(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, args):
        super().__init__(address, Handler)
        self.fixtures = args.fixtures
        self.directories = [args.fixtures, *([args.private_fixtures] if args.private_fixtures else [])]
        self.compactions = {}
        self.workdir = (args.workdir or "").encode()
        self.record = args.record
        self.max_steps = args.max_steps
        self.turn_steps = {}
        self.capped = {}
        self.lock = threading.Lock()
        self.next_index = {}
        self.missing = {}
        if self.record:
            self.upstream = os.environ["PGO_UPSTREAM_URL"].rstrip("/")
            self.upstream_key = os.environ["PGO_UPSTREAM_KEY"]
            self.upstream_model = os.environ["PGO_UPSTREAM_MODEL"]
            self.upstream_headers = parse_headers(os.environ.get("PGO_UPSTREAM_HEADERS", ""))
            proxy = os.environ.get("PGO_UPSTREAM_PROXY")
            handlers = [urllib.request.ProxyHandler({"http": proxy, "https": proxy})] if proxy else []
            self.opener = urllib.request.build_opener(*handlers)

    def take_index(self, scenario):
        with self.lock:
            index = self.next_index.get(scenario, 0)
            self.next_index[scenario] = index + 1
            if self.record and index == 0:
                shutil.rmtree(os.path.join(self.fixtures, scenario), ignore_errors=True)
            return index

    def over_cap(self, scenario, index, request):
        """True when this request is past the step cap of its prompt. A prompt's first request ends
        in a user message, the later ones in tool results; `max_steps * BACKSTOP_TURNS` requests
        per scenario is the cap of last resort."""
        messages = request.get("messages")
        last = messages[-1].get("role") if isinstance(messages, list) and messages and isinstance(messages[-1], dict) else None
        with self.lock:
            steps = self.turn_steps.get(scenario, -1) + 1 if last == "tool" else 0
            self.turn_steps[scenario] = steps
            capped = steps >= self.max_steps or index >= self.max_steps * BACKSTOP_TURNS
            if capped:
                self.capped[scenario] = self.capped.get(scenario, 0) + 1
            return capped

    def stats(self):
        with self.lock:
            return {
                name: {"served": count, "missing": self.missing.get(name, 0), "capped": self.capped.get(name, 0),
                       "compactions": self.compactions.get(name, 0)}
                for name, count in self.next_index.items()
            }


class Handler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        # Silent: the default line carries the client address, and the run has its own log.
        pass

    def send_json(self, status, payload):
        body = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        if self.path.rstrip("/").endswith("/models"):
            names = [AUX_MODEL, *sorted({n for d in self.server.directories for n in scenarios_on_disk(d)})]
            data = [{"id": name, "object": "model", "owned_by": "pgo"} for name in names]
            self.send_json(200, {"object": "list", "data": data})
        elif self.path == "/__stats":
            self.send_json(200, self.server.stats())
        else:
            self.send_json(404, {"error": {"message": "not found"}})

    def do_POST(self):
        length = int(self.headers.get("Content-Length") or 0)
        raw = self.rfile.read(length)
        if not self.path.endswith("/chat/completions"):
            self.send_json(404, {"error": {"message": "not found"}})
            return
        try:
            request = json.loads(raw)
        except ValueError:
            self.send_json(400, {"error": {"message": "invalid JSON"}})
            return
        scenario = str(request.get("model", ""))
        if scenario == AUX_MODEL:
            self.stream_events(re.split(EVENT_END, synth.reply(text="PGO training session")))
        elif self.server.record:
            self.record(scenario, request)
        elif is_compaction(raw):
            self.summarize(scenario)
        else:
            self.replay(scenario)

    def stream_events(self, events):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Cache-Control", "no-cache")
        self.send_header("Transfer-Encoding", "chunked")
        self.end_headers()
        for event in events:
            if event:
                self.write_chunk(event)
        self.wfile.write(b"0\r\n\r\n")
        self.wfile.flush()

    def write_chunk(self, data):
        self.wfile.write(b"%x\r\n%s\r\n" % (len(data), data))
        self.wfile.flush()

    def summarize(self, scenario):
        """The canned compaction summary of `scenario`."""
        directory = locate(self.server.directories, scenario)
        try:
            with open(os.path.join(directory, scenario, "summary.md"), encoding="utf-8") as handle:
                text = handle.read()
        except OSError:
            text = GENERIC_SUMMARY
        with self.server.lock:
            self.server.compactions[scenario] = self.server.compactions.get(scenario, 0) + 1
        self.stream_events(re.split(EVENT_END, synth.reply(text=text)))

    def replay(self, scenario):
        index = self.server.take_index(scenario)
        body = load_fixture(locate(self.server.directories, scenario), scenario, index)
        if body is None:
            with self.server.lock:
                self.server.missing[scenario] = self.server.missing.get(scenario, 0) + 1
            print(f"mock: no fixture {scenario}/{index:03d}", file=sys.stderr, flush=True)
            body = synth.reply(text="Nothing more to do.")
        body = body.replace(WORKDIR_TOKEN, self.server.workdir)
        self.stream_events(re.split(EVENT_END, body))

    def record(self, scenario, request):
        server = self.server
        index = server.take_index(scenario)
        if server.over_cap(scenario, index, request):
            body = synth.reply(text=CAP_TEXT)
            store_fixture(server.fixtures, scenario, index, body)
            self.stream_events(re.split(EVENT_END, body))
            print(f"mock: step cap ({server.max_steps}) reached: {scenario}/{index:03d} is a synthesized reply", file=sys.stderr, flush=True)
            return
        request["model"] = server.upstream_model
        outcome = fetch_upstream(server, json.dumps(request).encode(), f"{scenario}/{index:03d}")
        if isinstance(outcome, tuple):
            status, message = outcome
            self.send_json(status, {"error": {"message": message}})
            return
        # The whole reply is in hand before the client sees a byte: a stream the upstream cut
        # short is retried instead of half-relayed, and replay streams it the same way.
        self.stream_events(re.split(EVENT_END, outcome))
        recorded = outcome
        if server.workdir:
            recorded = recorded.replace(server.workdir, WORKDIR_TOKEN)
        store_fixture(server.fixtures, scenario, index, recorded)
        print(f"mock: recorded {scenario}/{index:03d} ({len(recorded)} bytes)", file=sys.stderr, flush=True)


UPSTREAM_ATTEMPTS = 3


def fetch_upstream(server, data, label):
    """One full SSE reply from the upstream, retried when the connection breaks or the upstream
    answers 5xx/429; `(status, message)` when it keeps failing or refuses (4xx)."""
    headers = {
        "Content-Type": "application/json",
        "Accept": "text/event-stream",
        "Authorization": "Bearer " + server.upstream_key,
        # urllib's default "Python-urllib/x.y" is refused by Cloudflare-fronted
        # gateways (error 1010); name the client instead.
        "User-Agent": "pled-pgo-recorder/1.0",
        **server.upstream_headers,
    }
    failure = (502, "upstream unreachable")
    for attempt in range(1, UPSTREAM_ATTEMPTS + 1):
        request = urllib.request.Request(server.upstream + "/chat/completions", data=data, headers=headers)
        try:
            with server.opener.open(request, timeout=600) as response:
                return response.read()
        except urllib.error.HTTPError as error:
            # The error body names the cause (auth, routing, model); it never echoes the key.
            detail = error.read(300).decode("utf-8", "replace").strip()
            print(f"mock: upstream answered {error.code} for {label}: {detail}", file=sys.stderr, flush=True)
            failure = (error.code, f"upstream status {error.code}")
            if error.code < 500 and error.code != 429:
                return failure
        except (urllib.error.URLError, http.client.HTTPException, OSError) as error:
            print(f"mock: upstream broke for {label} (attempt {attempt}): {error!r}", file=sys.stderr, flush=True)
            failure = (502, "upstream connection broke")
        time.sleep(2 * attempt)
    return failure


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--fixtures", default=os.path.join(HERE, "fixtures"))
    parser.add_argument("--private-fixtures", help="a second fixtures directory, searched after --fixtures")
    parser.add_argument("--workdir", help="sample tree path that {{WORKDIR}} stands for")
    parser.add_argument("--port", type=int, default=0)
    parser.add_argument("--port-file", help="write the bound port here once listening")
    parser.add_argument("--max-steps", type=int, default=int(os.environ.get("PGO_RECORD_MAX_STEPS", DEFAULT_MAX_STEPS)),
                        help="record mode: model requests per prompt before a synthesized final reply (PGO_RECORD_MAX_STEPS)")
    parser.add_argument("--record", action="store_true", help="proxy to PGO_UPSTREAM_* and store the replies")
    args = parser.parse_args()
    if args.record:
        missing = [v for v in ("PGO_UPSTREAM_URL", "PGO_UPSTREAM_KEY", "PGO_UPSTREAM_MODEL") if not os.environ.get(v)]
        if missing:
            parser.error("record mode needs " + ", ".join(missing))
    if args.max_steps < 1:
        parser.error("--max-steps must be at least 1")
    server = Server(("127.0.0.1", args.port), args)
    port = server.server_address[1]
    if args.port_file:
        with open(args.port_file, "w") as handle:
            handle.write(str(port))
    print(f"mock: listening on 127.0.0.1:{port} ({'record' if args.record else 'replay'})", flush=True)
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass


if __name__ == "__main__":
    main()
