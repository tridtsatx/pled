#!/usr/bin/env python3
"""Fake `claude` CLI for pled-harness-transport integration tests (no network, no real CLI)."""

import json
import os
import sys
import time


def emit(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()


def find_flag_value(argv, flag):
    for i, arg in enumerate(argv):
        if arg == flag and i + 1 < len(argv):
            return argv[i + 1]
    return None


def record_launch(argv):
    log_file = os.environ.get("FAKE_CLAUDE_LAUNCH_LOG")
    if not log_file:
        return
    prompt_path = find_flag_value(argv, "--system-prompt-file")
    mcp_path = find_flag_value(argv, "--mcp-config")
    prompt_text = None
    mcp_json = None
    if prompt_path and os.path.exists(prompt_path):
        with open(prompt_path, "r", encoding="utf-8") as f:
            prompt_text = f.read()
    if mcp_path and os.path.exists(mcp_path):
        with open(mcp_path, "r", encoding="utf-8") as f:
            mcp_json = json.load(f)

    tracked_env_keys = [
        "DISABLE_AUTO_COMPACT",
        "CLAUDE_CODE_DISABLE_CLAUDE_MDS",
        "CLAUDE_CODE_DISABLE_AUTO_MEMORY",
        "CLAUDE_CODE_DISABLE_ATTACHMENTS",
        "CLAUDE_CODE_DISABLE_TERMINAL_TITLE",
        "ENABLE_TOOL_SEARCH",
        "CUSTOM_TEST_ENV",
    ]
    entry = {
        "pid": os.getpid(),
        "argv": argv,
        "cwd": os.getcwd(),
        "env": {k: os.environ.get(k) for k in tracked_env_keys if k in os.environ},
        "system_prompt": prompt_text,
        "mcp_config": mcp_json,
    }
    with open(log_file, "a", encoding="utf-8") as f:
        f.write(json.dumps(entry) + "\n")
        f.flush()


def record_stdin(line_obj):
    stdin_log = os.environ.get("FAKE_CLAUDE_STDIN_LOG")
    if not stdin_log:
        return
    with open(stdin_log, "a", encoding="utf-8") as f:
        f.write(json.dumps(line_obj) + "\n")
        f.flush()


def load_fixture_turns(path):
    turns = []
    cur = []
    with open(path, "r", encoding="utf-8") as f:
        for raw in f:
            raw = raw.strip()
            if not raw:
                continue
            ev = json.loads(raw)
            cur.append(ev)
            if ev.get("type") == "result":
                turns.append(cur)
                cur = []
    if cur:
        turns.append(cur)
    return turns


def simple_turn(session_id, text):
    emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
    emit({
        "type": "stream_event",
        "event": {"type": "message_start", "message": {"model": "claude-haiku-5-5"}},
        "parent_tool_use_id": None,
    })
    emit({
        "type": "stream_event",
        "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
        "parent_tool_use_id": None,
    })
    emit({
        "type": "stream_event",
        "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}},
        "parent_tool_use_id": None,
    })
    emit({
        "type": "stream_event",
        "event": {"type": "message_delta", "delta": {"stop_reason": "end_turn"}},
        "parent_tool_use_id": None,
    })
    emit({"type": "stream_event", "event": {"type": "message_stop"}, "parent_tool_use_id": None})
    emit({
        "type": "result",
        "subtype": "success",
        "is_error": False,
        "stop_reason": "end_turn",
        "session_id": session_id,
        "usage": {
            "input_tokens": 10,
            "cache_creation_input_tokens": 20,
            "cache_read_input_tokens": 30,
            "output_tokens": 5,
            "output_tokens_details": {"thinking_tokens": 0},
        },
    })


def main():
    argv = sys.argv[1:]

    if argv == ["--version"]:
        print(os.environ.get("FAKE_CLAUDE_VERSION", "2.1.326 (Claude Code)"))
        return 0

    if argv[:2] == ["auth", "status"]:
        print(os.environ.get("FAKE_CLAUDE_AUTH_JSON", '{"loggedIn":true,"authMethod":"claude.ai"}'))
        return int(os.environ.get("FAKE_CLAUDE_AUTH_RC", "0"))

    record_launch(argv)

    scenario = os.environ.get("FAKE_CLAUDE_SCENARIO", "echo")
    resume_id = find_flag_value(argv, "--resume")
    session_id = resume_id or os.environ.get("FAKE_CLAUDE_SESSION_ID") or f"sess-pid-{os.getpid()}"
    fixture_path = os.environ.get("FAKE_CLAUDE_FIXTURE")
    fixture_turns = load_fixture_turns(fixture_path) if fixture_path else []
    turn_idx = 0

    for raw in sys.stdin:
        raw = raw.strip()
        if not raw:
            continue
        msg = json.loads(raw)
        record_stdin(msg)

        msg_type = msg.get("type")
        if msg_type == "control_request":
            req_id = msg.get("request_id", "")
            subtype = msg.get("request", {}).get("subtype", "")
            if subtype == "set_model":
                if scenario == "set_model_reject":
                    emit({
                        "type": "control_response",
                        "response": {
                            "subtype": "error",
                            "request_id": req_id,
                            "error": "unsupported model switch",
                        },
                    })
                elif scenario == "slow_set_model":
                    time.sleep(5.0)
                    emit({
                        "type": "control_response",
                        "response": {"subtype": "success", "request_id": req_id},
                    })
                else:
                    emit({
                        "type": "control_response",
                        "response": {"subtype": "success", "request_id": req_id},
                    })
            elif subtype == "interrupt":
                emit({
                    "type": "control_response",
                    "response": {"subtype": "success", "request_id": req_id},
                })
            continue

        if msg_type != "user":
            continue

        if scenario == "fixture" and fixture_turns:
            events = fixture_turns[min(turn_idx, len(fixture_turns) - 1)]
            turn_idx += 1
            for ev in events:
                emit(ev)
        elif scenario == "crash_mid_turn":
            emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
            emit({
                "type": "stream_event",
                "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "partial"}},
                "parent_tool_use_id": None,
            })
            sys.stderr.write(("E" * 3000) + "CRASH_TAIL_MARKER\n")
            sys.stderr.flush()
            return 42
        elif scenario == "wait_interrupt":
            if turn_idx > 0:
                content = msg.get("message", {}).get("content", [])
                parts = [b.get("text", "") for b in content if isinstance(b, dict) and b.get("type") == "text"]
                simple_turn(session_id, f"after-interrupt:{'|'.join(parts)}")
                turn_idx += 1
                continue
            turn_idx += 1
            emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
            emit({
                "type": "stream_event",
                "event": {"type": "message_start", "message": {"model": "claude-haiku-5-5"}},
                "parent_tool_use_id": None,
            })
            emit({
                "type": "stream_event",
                "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "streaming..."}},
                "parent_tool_use_id": None,
            })
            # Block until control_request(interrupt) arrives on stdin.
            for ctrl_raw in sys.stdin:
                ctrl_raw = ctrl_raw.strip()
                if not ctrl_raw:
                    continue
                ctrl = json.loads(ctrl_raw)
                record_stdin(ctrl)
                if ctrl.get("type") == "control_request" and ctrl.get("request", {}).get("subtype") == "interrupt":
                    emit({
                        "type": "control_response",
                        "response": {"subtype": "success", "request_id": ctrl.get("request_id", "")},
                    })
                    emit({
                        "type": "result",
                        "subtype": "error_during_execution",
                        "is_error": True,
                        "stop_reason": None,
                        "session_id": session_id,
                        "errors": ["Interrupted by user"],
                    })
                    break
        elif scenario == "hang_interrupt":
            emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
            emit({
                "type": "stream_event",
                "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "hanging..."}},
                "parent_tool_use_id": None,
            })
            # Ignore interrupt completely until killed.
            time.sleep(30.0)
        elif scenario == "oversized_result":
            emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
            if turn_idx == 0:
                turn_idx += 1
                huge_pad = "r" * (4 * 1024 * 1024 + 1024)
                sys.stdout.write(
                    f'{{"duration_api_ms":100,"stop_reason":"end_turn","session_id":"{session_id}","total_cost_usd":0.001,"is_error":false,"subtype":"success","result":"{huge_pad}","type":"result"}}\n'
                )
                sys.stdout.flush()
            else:
                turn_idx += 1
                simple_turn(session_id, "after-oversized-result")
        elif scenario == "block_stdin_after_first":
            if turn_idx == 0:
                turn_idx += 1
                simple_turn(session_id, "first-ok")
                # Stop reading stdin so a large second write blocks in write_line.
                time.sleep(30.0)
                return 0
            else:
                simple_turn(session_id, "respawned-ok")
        elif scenario == "oversized_line":
            emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
            huge_pad = "a" * (4 * 1024 * 1024 + 1024)
            sys.stdout.write(f'{{"type":"system","subtype":"huge","pad":"{huge_pad}"}}\n')
            sys.stdout.flush()
            simple_turn(session_id, "survived-oversized")
        elif scenario == "slow_turn":
            emit({"type": "system", "subtype": "init", "session_id": session_id, "model": "claude-haiku-5-5"})
            emit({
                "type": "stream_event",
                "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "busy"}},
                "parent_tool_use_id": None,
            })
            gate = os.environ.get("FAKE_CLAUDE_GATE_FILE")
            while gate and not os.path.exists(gate):
                time.sleep(0.02)
            emit({
                "type": "result",
                "subtype": "success",
                "is_error": False,
                "stop_reason": "end_turn",
                "session_id": session_id,
                "usage": {"input_tokens": 1, "output_tokens": 1},
            })
        else:
            # Default echo scenario: reply with concatenated text blocks from user message.
            content = msg.get("message", {}).get("content", [])
            parts = [b.get("text", "") for b in content if isinstance(b, dict) and b.get("type") == "text"]
            reply = f"echo:{'|'.join(parts)}"
            simple_turn(session_id, reply)

    delay_ms = int(os.environ.get("FAKE_CLAUDE_EXIT_DELAY_MS", "0"))
    if delay_ms > 0:
        time.sleep(delay_ms / 1000.0)
    return 0


if __name__ == "__main__":
    sys.exit(main())
