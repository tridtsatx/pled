#!/usr/bin/env python3
"""Drives one pled binary through the PGO training scenario, offline and deterministic.

    scripts/pgo/train.sh [--record] [--no-tui] [--no-gui] [--require-gui] [--no-private] [--keep] [--no-sandbox] [--allow-unsafe-fixtures] BINARY

What runs, all against a private world (HOME, XDG_*, a short XDG_RUNTIME_DIR, a scratch copy
of scripts/pgo/sample, a mock OpenAI-compatible server on 127.0.0.1; no real secrets):

  1. `pled run --json` sessions (scenarios.RUN): tools (read, grep, glob, ls, symbols, edit,
     multi_edit, write, bash, batch), parallel calls, reasoning deltas, long markdown;
  2. the TUI under a pty: a session started with a prompt, scrolled with keys and the mouse
     wheel and resized; the same session continued in a second TUI; a long one resumed;
  3. the GUI under Xvfb (skipped when Xvfb or xdotool is missing): a prompt, then wheel scrolling;
  4. the pickers (scenarios.PICKERS): the model palette, the search, the `@` file mention and the
     sessions menu in the TUI; the model picker, the palette, the folder picker and the `@` mention
     in the GUI;
  5. the private scenarios, if scripts/pgo/fixtures-private exists (convert_sessions.py turns real
     sessions into them; --no-private skips them): their model replies are replayed like the others, the
     tools really run, a source tree they need is exported read-only into the sandbox (private.py);
  6. `pled daemon stop`, so an instrumented binary flushes its profile.

Every pled process (the daemon, `run`, the TUI, the GUI) runs inside a bwrap sandbox
(sandbox.py): the scenarios execute the model's tool calls for real, so nothing but the scratch
dir is writable and the rest of the machine is hidden. The daemon is started here, in its own
sandbox, because a pid namespace dies with the client that spawned the daemon. --no-sandbox
turns that off (debugging only, loud warning). The fixtures are audited (audit.py) before a
replay and after a recording; --allow-unsafe-fixtures accepts what the audit flags.
Replay requires bwrap even with --no-sandbox: the driver and its children share a private
loopback interface. Only --record gives the fixture server upstream credentials and internet.

An instrumented build writes its `.profraw` files where LLVM_PROFILE_FILE (or the
-Cprofile-generate directory) says; this script passes that variable on and does nothing else
about profiles. Exit status is non-zero when a scenario fails, a fixture is missing, or a
process had to be killed. With --record the mock server proxies a real endpoint and stores
its answers as fixtures (see mock_server.py for the one command).
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

import audit
import mock_server
import pickers
import private
import scenarios
import sandbox
from terminal import (ALT_F, ALT_P, BACKSPACE, CTRL_COMMA, CTRL_P, CTRL_U, DOWN, END, ENTER, ESC, HOME, PAGE_DOWN, PAGE_UP,
                      TAB, UP, Terminal, wheel)

HERE = os.path.dirname(os.path.abspath(__file__))
# Replay is fast and deterministic: a tight timeout. A real model is slow: a loose one.
REPLAY_TIMEOUT, RECORD_TIMEOUT = 300, 900
API_KEY = "pgo-not-a-secret"
DISABLED_TOOLS = ("agent", "ask_question", "ask_parent", "webfetch", "websearch")


class Failure(Exception):
    pass


class World:
    """The private directories, environment and mock server of one training run."""

    def __init__(self, binary, args):
        self.binary = os.path.abspath(binary)
        self.args = args
        # /tmp, not $TMPDIR: the daemon socket lives under the run dir and a unix socket path
        # is limited to 108 bytes.
        self.root = tempfile.mkdtemp(prefix="pgo-", dir="/tmp")
        self.work = os.path.join(self.root, "work")
        self.mock = None
        self.port = None
        self.direct = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        self.xvfb = None
        self.daemon = None
        self.timeout = int(os.environ.get("PGO_RUN_TIMEOUT", RECORD_TIMEOUT if args.record else REPLAY_TIMEOUT))
        self.warnings = []
        self.private = []  # names of the private scenarios taking part
        self.trees = {}  # private scenario -> its exported source tree (the cwd of its sessions)
        for name in ("home", "config", "data", "state", "cache", "run"):
            os.makedirs(os.path.join(self.root, name), mode=0o700)
        self.env = self.private_env()
        try:
            self.sandbox = sandbox.Sandbox(self.root, self.work, self.binary, enabled=not args.no_sandbox,
                                           profile_file=self.env.get("LLVM_PROFILE_FILE"), shared_proc=args.shared_proc)
        except sandbox.SandboxError:
            shutil.rmtree(self.root, ignore_errors=True)
            raise

    def private_env(self):
        root = self.root
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "LANG": "C.UTF-8",
            "TERM": "xterm-256color",
            "COLORTERM": "truecolor",
            "HOME": os.path.join(root, "home"),
            "XDG_CONFIG_HOME": os.path.join(root, "config"),
            "XDG_DATA_HOME": os.path.join(root, "data"),
            "XDG_STATE_HOME": os.path.join(root, "state"),
            "XDG_CACHE_HOME": os.path.join(root, "cache"),
            "XDG_RUNTIME_DIR": os.path.join(root, "run"),
            "NO_PROXY": "127.0.0.1,localhost",
            "PGO_API_KEY": API_KEY,
        }
        for name in ("LLVM_PROFILE_FILE", "PLED_LOG"):
            if name in os.environ:
                env[name] = os.environ[name]
        if "LLVM_PROFILE_FILE" in env:  # the sandbox binds its directory: make it absolute
            env["LLVM_PROFILE_FILE"] = os.path.abspath(env["LLVM_PROFILE_FILE"])
        return env

    def sample_tree(self):
        shutil.copytree(os.path.join(HERE, "sample"), self.work)
        git = ["git", "-c", "user.name=pgo", "-c", "user.email=pgo@localhost"]
        if shutil.which("git") is None:
            self.warnings.append("git is missing: the sample tree is not a repository")
            return
        for command in (["init", "-q", "-b", "main"], ["add", "-A"], ["commit", "-q", "-m", "sample"]):
            subprocess.run(git + command, cwd=self.work, env=self.env, check=True, capture_output=True)

    def load_private(self):
        """Registers the private scenarios (scenarios.add); one whose source tree cannot be exported
        is skipped with a warning. No directory, no scenarios: not an error."""
        for item in private.load(self.args.private):
            if item.tree:
                destination = os.path.join(self.root, "trees", item.name)
                problem = private.export_tree(item.tree, destination)
                if problem:
                    self.warnings.append(f"private scenario {item.name} skipped: {problem}")
                    continue
                self.sandbox.ro_binds.append(destination)
                self.trees[item.name] = destination
            scenarios.add(item.name, item.prompts)
            self.private.append(item.name)

    @property
    def fixture_dirs(self):
        return [self.args.fixtures, *([self.args.private] if self.private else [])]

    def start_mock(self):
        port_file = os.path.join(self.root, "mock.port")
        command = [
            sys.executable, os.path.join(HERE, "mock_server.py"),
            "--fixtures", self.args.fixtures, "--workdir", self.work, "--port-file", port_file,
        ]
        env = {"PATH": self.env["PATH"]}
        if self.private:
            command += ["--private-fixtures", self.args.private]
        if self.args.record:
            command += ["--record", "--max-steps", str(self.args.max_steps)]
            env.update((k, v) for k, v in os.environ.items()
                       if k.startswith("PGO_UPSTREAM_") or k.lower().endswith("_proxy"))
        self.mock = subprocess.Popen(command, env=env, stdout=subprocess.DEVNULL)
        deadline = time.monotonic() + 15
        while time.monotonic() < deadline:
            if os.path.exists(port_file) and os.path.getsize(port_file):
                with open(port_file) as handle:
                    self.port = int(handle.read())
                return self.port
            if self.mock.poll() is not None:
                raise Failure("the mock server exited at start-up")
            time.sleep(0.05)
        raise Failure("the mock server did not start")

    def write_config(self, port):
        # Both replay and recording talk only to the fixture server from pled.
        self.env["PLED_PGO_REPLAY_PORT"] = str(port)
        directory = os.path.join(self.env["XDG_CONFIG_HOME"], "pled")
        os.makedirs(directory)
        config = ["[session]", 'title_model = "pgo/aux"', "plan_reminders = false", "",
                  "[context]", f"compaction_threshold = {scenarios.COMPACT_THRESHOLD}", "",
                  "[plugins]", 'marketplace = ""', "",
                  "[telemetry]", "enabled = false", "heartbeat = false", "",
                  "[update]", "check = false", "auto = false", "",
                  "[network.dns]", 'mode = "system"', "",
                  "[network.autotune]", "prewarm = false", "http1_fallback = false", ""]
        config += [f"[tools.{tool}]\nenabled = false\n" for tool in DISABLED_TOOLS]
        providers = ["[providers.pgo]", 'kind = "openai"', f'base_url = "http://127.0.0.1:{port}/v1"',
                     'api_key_env = "PGO_API_KEY"', "catalog = true", 'proxy = "none"',
                     f"context_window = {scenarios.CONTEXT_WINDOW}", 'default_model = "scn-explore"', ""]
        for model in [*scenarios.ALL, "aux"]:
            providers += ["[[providers.pgo.models]]", f'id = "{model}"', "reasoning = true", ""]
        for name, lines in (("config.toml", config), ("providers.toml", providers)):
            with open(os.path.join(directory, name), "w") as handle:
                handle.write("\n".join(lines))

    def stats(self):
        with self.direct.open(f"http://127.0.0.1:{self.port}/__stats", timeout=10) as response:
            return json.load(response)

    def served(self, scenario):
        """How many requests the mock has answered for `scenario`."""
        return self.stats().get(scenario, {}).get("served", 0)

    def turn_ends(self, scenario):
        """Cumulative request counts at which the scenario's turns end, read off its fixtures:
        a turn ends with the first reply that is not a tool call. Empty when recording: the
        recorder is rewriting the fixtures as the run goes."""
        if self.args.record:
            return []
        ends, index = [], 0
        while True:
            body = mock_server.load_fixture(self.args.fixtures, scenario, index)
            if body is None:
                return ends
            index += 1
            if b'"finish_reason":"stop"' in body or b'"finish_reason":"length"' in body:
                ends.append(index)

    def pled(self, *argv, timeout=None):
        return subprocess.run(
            self.sandbox.command(argv), cwd=self.work, env=self.env, capture_output=True, text=True,
            timeout=timeout or self.timeout,
        )

    def start_daemon(self):
        """Runs `pled serve` in its own sandbox and waits until clients can reach it. Left to the
        clients, each would spawn it inside its own sandbox and take it down when it exits."""
        log_path = os.path.join(self.root, "daemon.out")
        with open(log_path, "wb") as log:
            self.daemon = subprocess.Popen(self.sandbox.command(["serve"]), cwd=self.work, env=self.env,
                                           stdin=subprocess.DEVNULL, stdout=log, stderr=log)
        deadline = time.monotonic() + 30
        while time.monotonic() < deadline:
            if self.daemon.poll() is not None:
                with open(log_path, errors="replace") as log:
                    raise Failure(f"the daemon exited at start-up: {log.read()[-600:]}")
            if self.pled("daemon", "status", timeout=30).returncode == 0:
                return
            time.sleep(0.2)
        raise Failure("the daemon did not come up")

    def stop(self):
        """Stops the daemon cleanly (an instrumented binary writes its profile at exit), then the helpers."""
        if self.daemon:
            try:
                self.pled("daemon", "stop", "--force", timeout=60)
                self.daemon.wait(timeout=60)
            except (subprocess.SubprocessError, OSError) as error:
                self.warnings.append(f"daemon stop: {error}")
                self.daemon.kill()  # the sandbox goes with it
                self.daemon.wait()
        for helper in (self.xvfb, self.mock):
            if helper and helper.poll() is None:
                helper.terminate()
                try:
                    helper.wait(timeout=10)
                except subprocess.TimeoutExpired:
                    helper.kill()


def session_id(output):
    """The session id from `pled run --json`: the first snapshot or session update."""
    for line in output.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if not isinstance(event, dict):
            continue
        if event.get("type") in ("snapshot", "recovery"):
            return event["snapshot"]["meta"]["id"]
        inner = event.get("event")
        if isinstance(inner, dict) and inner.get("type") == "session_updated":
            return inner["id"]
    raise Failure("no session id in the output of `pled run --json`")


def tool_outcomes(output):
    """Final status of every tool call in a `--json` run: ({"ok": n, ...}, ["tool: reason", ...])."""
    final = {}
    for line in output.splitlines():
        try:
            event = json.loads(line).get("event", {})
        except (ValueError, AttributeError):
            continue
        if event.get("kind") == "tool_call" and event.get("status") != "running":
            final[event["call_id"]] = event
    counts, reasons = {}, []
    for event in final.values():
        counts[event["status"]] = counts.get(event["status"], 0) + 1
        if event["status"] == "error":
            reasons.append(f"{event['name']}: {event.get('preview', '')[:160]!r}")
    return counts, reasons


def run_scenarios(world):
    ids = {}
    for scenario, prompts in scenarios.RUN.items():
        for number, prompt in enumerate(prompts):
            started = time.monotonic()
            argv = ["run", "--json", "--mode", "bypass", "--model", f"pgo/{scenario}", "-C", world.trees.get(scenario, world.work)]
            if number:
                argv += ["-s", ids[scenario]]
            result = world.pled(*argv, prompt)
            if result.returncode != 0:
                raise Failure(f"{scenario} prompt {number + 1} exited {result.returncode}: {result.stderr[-400:]}")
            if world.args.keep:  # the raw events, for finding out why a scenario drifted from its fixtures
                os.makedirs(os.path.join(world.root, "runs"), exist_ok=True)
                with open(os.path.join(world.root, "runs", f"{scenario}-{number + 1}.jsonl"), "w") as handle:
                    handle.write(result.stdout)
            if number == 0:
                ids[scenario] = session_id(result.stdout)
            counts, reasons = tool_outcomes(result.stdout)
            print(f"  run {scenario} #{number + 1}: {len(result.stdout.splitlines())} events, tools {counts}, "
                  f"{time.monotonic() - started:.0f}s")
            for reason in reasons if scenario not in world.private else []:  # private output stays out of the log
                print(f"    tool error, {reason}")
    return ids


def scroll(term):
    for key in (PAGE_UP,) * 8 + (PAGE_DOWN,) * 3 + (HOME, END):
        term.send(key)
        term.drain(quiet=0.05, limit=0.4)
    for up in (True,) * 40 + (False,) * 40:
        term.send(wheel(up))
        term.drain(quiet=0.01, limit=0.1)
    term.settle(limit=5, quiet=0.3)


def wait_turn(world, term, scenario, turn, limit=180):
    """Pumps the terminal until the mock has served the requests of turn `turn` (0-based) of
    `scenario`, then until the screen is still. Without fixtures (recording) it only waits
    for a quiet screen."""
    ends = world.turn_ends(scenario)
    if len(ends) > turn:
        deadline = time.monotonic() + limit
        while world.served(scenario) < ends[turn]:
            if time.monotonic() > deadline:
                raise Failure(f"{scenario} turn {turn + 1}: the mock saw {world.served(scenario)} of {ends[turn]} requests; screen:\n{term.text()}")
            term.drain(quiet=0.3, limit=0.5)
        term.settle(limit=20, quiet=1.5)
    else:
        term.settle(limit=max(limit, world.timeout), quiet=4.0)


def quit_tui(term, what):
    term.type("/quit")
    term.send(ENTER)
    if not term.wait_exit():
        raise Failure(f"{what} did not exit cleanly after /quit:\n{term.text()}")


def tui_session(world, ids):
    scenario, prompts = scenarios.TUI
    base = ["tui", "--mode", "bypass", "-C", world.work]

    def tui(*more):
        return Terminal(world.sandbox.command(base + list(more), tty=True), world.env, world.work)

    # A prompt goes in as the launch argument: typed behind a finished turn, the next one is
    # queued by some builds and never sent (see the report), so each turn gets its own TUI.
    term = tui("--model", f"pgo/{scenario}", prompts[0])
    try:
        wait_turn(world, term, scenario, 0)
        term.type("a draft that is thrown away")
        term.send(b"\x15")  # Ctrl+U clears the line
        scroll(term)
        term.resize(30, 100)
        term.settle(limit=5, quiet=0.5)
        scroll(term)
        term.resize(45, 140)
        term.settle(limit=5, quiet=0.5)
        if not term.text().strip():
            raise Failure("the TUI drew nothing")
        quit_tui(term, "the TUI")
    finally:
        term.kill()
    term = tui("-c", prompts[1])
    try:
        wait_turn(world, term, scenario, 1)
        scroll(term)
        quit_tui(term, "the continued TUI")
    finally:
        term.kill()
    # A long finished session: loading the history and scrolling it.
    term = tui("-s", ids["scn-docs"])
    try:
        term.settle(limit=60)
        scroll(term)
        quit_tui(term, "the resumed TUI")
    finally:
        term.kill()
    print("  tui: new session, resize, continued session, resumed history, scrolling")


def start_xvfb(world):
    read_end, write_end = os.pipe()
    world.xvfb = subprocess.Popen(
        ["Xvfb", "-displayfd", str(write_end), "-screen", "0", "1400x900x24", "-nolisten", "tcp"],
        pass_fds=(write_end,), stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
    )
    os.close(write_end)
    os.set_blocking(read_end, False)
    deadline = time.monotonic() + 15
    number = b""
    while time.monotonic() < deadline and not number.endswith(b"\n"):
        try:
            number += os.read(read_end, 16)
        except BlockingIOError:
            time.sleep(0.05)
        if world.xvfb.poll() is not None:
            break
    os.close(read_end)
    if not number.endswith(b"\n"):
        raise Failure("Xvfb did not report a display")
    return ":" + number.decode().strip()


def xdotool(display, *argv):
    return subprocess.run(["xdotool", *argv], env={"DISPLAY": display, "PATH": os.environ.get("PATH", "")},
                          check=False, capture_output=True, text=True, timeout=60)


def gui_window(world, display, argv, scenario=None, drive=None):
    """Runs the GUI on `display`, scrolls it, quits with Ctrl+Q; True on a clean exit.
    With `scenario`, waits until the mock has served that scenario's replies; `drive(display)`, if
    given, runs once the last reply has rendered, before the scrolling."""
    env = dict(world.env, DISPLAY=display, XDG_SESSION_TYPE="x11")
    x_socket = f"/tmp/.X11-unix/X{display.lstrip(':')}"
    if not os.path.exists(x_socket):
        raise Failure(f"no X socket at {x_socket}")
    gui = subprocess.Popen(world.sandbox.command(argv, x_socket=x_socket), cwd=world.work, env=env, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)
    try:
        deadline = time.monotonic() + 60
        while not xdotool(display, "search", "--onlyvisible", "--class", "").stdout.strip():
            if gui.poll() is not None:
                raise Failure("the GUI exited early: " + gui.stderr.read().decode(errors="replace")[-600:])
            if time.monotonic() > deadline:
                raise Failure("the GUI opened no window")
            time.sleep(0.5)
        ends = world.turn_ends(scenario) if scenario else []
        while ends and world.served(scenario) < ends[-1]:
            if gui.poll() is not None or time.monotonic() > deadline + 60:
                raise Failure(f"the GUI stopped before {scenario} was answered")
            time.sleep(0.3)
        # The window shows no completion signal: let the last reply stream in and render.
        time.sleep(4)
        if drive:
            drive(display)
        xdotool(display, "mousemove", "700", "450")
        for button in ("4", "5"):
            xdotool(display, "click", "--repeat", "60", "--delay", "12", button)
        for _ in range(6):
            xdotool(display, "key", "Prior")
        xdotool(display, "key", "Next", "Next", "ctrl+q")
        try:
            return gui.wait(timeout=30) == 0
        except subprocess.TimeoutExpired:
            return False
    finally:
        if gui.poll() is None:
            gui.kill()
            gui.wait()


def gui_session(world, ids):
    scenario, prompt = scenarios.GUI
    display = start_xvfb(world)
    try:  # a picker that misbehaves costs its own profile, not the whole run
        pickers_gui(world, display)
    except Failure as failure:
        world.warnings.append(f"gui pickers: {failure}")
    clean = gui_window(world, display, ["--mode", "bypass", "--model", f"pgo/{scenario}", "-C", world.work, prompt], scenario)
    clean &= gui_window(world, display, ["-s", ids["scn-docs"], "-C", world.work])
    if not clean:
        raise Failure("the GUI did not quit cleanly on Ctrl+Q (its profile is lost)")
    print("  gui: prompt, resumed history, wheel and page scrolling, Ctrl+Q")


def pickers_tui(world):
    scenario, prompt = scenarios.PICKERS_TUI
    term = Terminal(world.sandbox.command(["tui", "--mode", "bypass", "-C", world.work, "--model", f"pgo/{scenario}", prompt], tty=True),
                    world.env, world.work)
    try:
        wait_turn(world, term, scenario, 0)
        pickers.drive_tui(term)
        term.send(ESC)
        term.drain(quiet=0.5, limit=2)
        quit_tui(term, "the picker TUI")
    finally:
        term.kill()
    print("  tui pickers: model palette, search, sessions and files menus, @ mention")


def pickers_gui(world, display):
    scenario, prompt = scenarios.PICKERS_GUI
    argv = ["--mode", "bypass", "--model", f"pgo/{scenario}", "-C", world.work, prompt]
    if not gui_window(world, display, argv, scenario, drive=lambda d: pickers.drive_gui(d, xdotool)):
        raise Failure("the picker GUI did not quit cleanly on Ctrl+Q (its profile is lost)")
    print("  gui pickers: model picker, palette, folder picker, @ mention")


def check_mock(world):
    stats = world.stats()
    problems = []
    for scenario, counts in sorted(stats.items()):
        directory = os.path.join(mock_server.locate(world.fixture_dirs, scenario), scenario)
        available = len([f for f in os.listdir(directory) if f.endswith((".sse", ".sse.gz"))]) if os.path.isdir(directory) else 0
        if counts.get("compactions"):
            print(f"  mock {scenario}: {counts['served']} replies served, {counts['compactions']} compaction summaries")
        if counts.get("capped"):
            world.warnings.append(f"{scenario}: the step cap ended {counts['capped']} prompt(s) with a synthesized reply (PGO_RECORD_MAX_STEPS)")
        if counts["missing"]:
            problems.append(f"{scenario}: {counts['missing']} request(s) had no fixture")
        elif not world.args.record and counts["served"] < available:
            world.warnings.append(f"{scenario}: {available - counts['served']} fixture(s) were never requested")
    if world.args.record:
        total = sum(os.path.getsize(os.path.join(d, f)) for d, _, files in os.walk(world.args.fixtures) for f in files)
        print(f"  fixtures: {total / 1024:.0f} KiB in {world.args.fixtures}" + ("  (over the 2 MiB budget)" if total > 2 << 20 else ""))
    return problems


def unsafe_fixtures_ok(args):
    """Runs the fixture audit; False (after listing the findings) when it flags anything the user did not accept."""
    findings = [f for directory in [args.fixtures, *([args.private] if args.private else [])]
                for f in audit.audit_fixtures(directory)]
    for finding in findings:
        print(f"pgo: audit: {finding}", file=sys.stderr)
    if findings and args.allow_unsafe_fixtures:
        print("pgo: warning: --allow-unsafe-fixtures: the flagged tool calls will run in the sandbox", file=sys.stderr)
        return True
    return not findings


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter,
                                     allow_abbrev=False)
    parser.add_argument("binary")
    parser.add_argument("--fixtures", default=os.path.join(HERE, "fixtures"))
    parser.add_argument("--private", default=os.path.join(HERE, "fixtures-private"),
                        help="private scenarios from real sessions (convert_sessions.py); a missing directory is skipped")
    parser.add_argument("--no-private", action="store_true", help="train on the committed scenarios only")
    parser.add_argument("--record", action="store_true", help="record fixtures from PGO_UPSTREAM_* (mock_server.py)")
    parser.add_argument("--no-tui", action="store_true")
    parser.add_argument("--no-gui", action="store_true")
    parser.add_argument("--require-gui", action="store_true", help="fail when the GUI scenario cannot run")
    parser.add_argument("--no-sandbox", action="store_true", help="DEBUGGING ONLY: run pled unsandboxed, with your privileges")
    parser.add_argument("--shared-proc", action="store_true", help="replay only: keep the host /proc and pid namespace, for running inside another bwrap (sandbox.py)")
    parser.add_argument("--allow-unsafe-fixtures", action="store_true", help="go on although the fixture audit flags tool calls (audit.py)")
    parser.add_argument("--max-steps", type=int, default=int(os.environ.get("PGO_RECORD_MAX_STEPS", mock_server.DEFAULT_MAX_STEPS)),
                        help="with --record: model requests per prompt before the mock ends it (PGO_RECORD_MAX_STEPS, default %(default)s)")
    parser.add_argument("--keep", action="store_true", help="keep the scratch directory")
    args = parser.parse_args()
    sys.stdout.reconfigure(line_buffering=True)
    if not os.access(args.binary, os.X_OK):
        parser.error(f"{args.binary} is not an executable")

    if args.no_private or args.record:
        args.private = None
    if args.record and args.shared_proc:
        parser.error("--shared-proc exposes the host's processes and their environments: not while recording")
    if args.record and args.no_sandbox:
        parser.error("recording requires the process sandbox")
    try:
        if not args.record:
            sandbox.isolate_replay()
            if not unsafe_fixtures_ok(args):
                return 1
        world = World(args.binary, args)
    except (OSError, sandbox.SandboxError) as error:
        print(f"pgo: {error}", file=sys.stderr)
        return 1
    failures = []
    started = time.monotonic()
    try:
        world.sample_tree()
        world.load_private()
        port = world.start_mock()
        world.write_config(port)
        world.start_daemon()
        print(f"pgo: {world.binary} in {world.root} (mock on port {port})")
        ids = run_scenarios(world)
        if not args.no_tui:
            tui_session(world, ids)
            try:
                pickers_tui(world)
            except Failure as failure:
                world.warnings.append(f"tui pickers: {failure}")
        if args.no_gui:
            pass
        elif args.record:
            print("  gui: skipped while recording (its fixtures stay as they are)")
        elif shutil.which("Xvfb") and shutil.which("xdotool"):
            try:
                gui_session(world, ids)
            except Failure as failure:
                (failures if args.require_gui else world.warnings).append(f"gui: {failure}")
        elif args.require_gui:
            failures.append("gui: Xvfb or xdotool is missing")
        else:
            print("  gui: skipped (Xvfb or xdotool missing)")
        failures += check_mock(world)
        if args.record and not unsafe_fixtures_ok(args):
            failures.append("the recording flagged tool calls (see above); discard it or pass --allow-unsafe-fixtures")
    except (Failure, subprocess.SubprocessError, OSError) as failure:
        failures.append(str(failure))
    finally:
        world.stop()
    for warning in world.warnings:
        print(f"pgo: warning: {warning}", file=sys.stderr)
    if failures:
        for failure in failures:
            print(f"pgo: FAILED: {failure}", file=sys.stderr)
        print(f"pgo: scratch kept at {world.root}", file=sys.stderr)
        return 1
    if not args.keep:
        shutil.rmtree(world.root, ignore_errors=True)
    print(f"pgo: done in {time.monotonic() - started:.0f}s")
    return 0


if __name__ == "__main__":
    sys.exit(main())
