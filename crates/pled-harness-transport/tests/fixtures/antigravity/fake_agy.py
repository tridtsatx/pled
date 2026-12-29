#!/usr/bin/env python3
"""Fake `agy acp` JSON-RPC server for integration tests (no network, no real agy)."""

import json
import os
import subprocess
import sys
import threading
import time

if "--version" in sys.argv[1:]:
    sys.stdout.write(os.environ.get("FAKE_AGY_VERSION", "1.5.24") + "\n")
    sys.stdout.flush()
    sys.exit(0)

if "login" in sys.argv[1:] and "--status" in sys.argv[1:]:
    rc = int(os.environ.get("FAKE_AGY_LOGIN_STATUS_RC", "0"))
    sys.exit(rc)

if "models" in sys.argv[1:]:
    if os.environ.get("FAKE_AGY_ENABLE_CLI_MODELS") == "1":
        sys.stdout.write(
            "gemini-4-neon-high            Gemini 4 Neon (High)\n"
            "gemini-4-neon-low             Gemini 4 Neon (Low)\n"
            "gemini-helium-medium          Gemini Helium (Medium)\n"
            "gemini-pro-orchestrator-neon  Orchestrator (Neon)\n"
        )
        sys.stdout.flush()
        sys.exit(0)
    sys.exit(1)

if "usage" in sys.argv[1:] and "--json" in sys.argv[1:]:
    payload = {
        "conversation_id": "",
        "status": "SUCCESS",
        "command": {
            "name": "usage",
            "data": {
                "groups": [
                    {
                        "name": "Gemini Models",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.22,
                                "reset_time": "2026-12-27T19:38:44Z",
                            },
                            {
                                "id": "gemini-5h",
                                "window": "5h",
                                "remaining_fraction": 0.69,
                                "reset_time": "2026-12-27T21:37:39Z",
                            },
                        ],
                    },
                    {
                        "name": "Claude and GPT models",
                        "buckets": [
                            {
                                "id": "3p-weekly",
                                "window": "weekly",
                                "remaining_fraction": 0.08,
                                "reset_time": "2026-12-28T03:43:09Z",
                            },
                            {
                                "id": "3p-5h",
                                "window": "5h",
                                "remaining_fraction": 1.0,
                                "reset_time": "1970-01-01T00:00:00Z",
                            },
                        ],
                    },
                ]
            },
        },
    }
    sys.stdout.write(json.dumps(payload) + "\n")
    sys.stdout.flush()
    sys.exit(0)

LOG_PATH = os.environ.get("FAKE_AGY_LOG")
PID = os.getpid()
WRITE_LOCK = threading.Lock()
LOG_LOCK = threading.Lock()


def log_event(obj):
    if not LOG_PATH:
        return
    with LOG_LOCK:
        with open(LOG_PATH, "a", encoding="utf-8") as f:
            f.write(json.dumps(obj) + "\n")
            f.flush()


def send_json(obj):
    line = json.dumps(obj) + "\n"
    with WRITE_LOCK:
        sys.stdout.write(line)
        sys.stdout.flush()


def read_agent_file_from_argv(argv):
    add_dir = None
    agent_name = None
    i = 0
    while i < len(argv):
        if argv[i] == "--add-dir" and i + 1 < len(argv):
            add_dir = argv[i + 1]
            i += 2
        elif argv[i] == "--agent" and i + 1 < len(argv):
            agent_name = argv[i + 1]
            i += 2
        else:
            i += 1
    if add_dir and agent_name:
        path = os.path.join(add_dir, ".agents", "agents", f"{agent_name}.md")
        if os.path.isfile(path):
            with open(path, "r", encoding="utf-8") as f:
                return f.read()
    return None


AVAILABLE_MODELS = [
    {"modelId": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)"},
    {"modelId": "gemini-4-neon-xhigh", "name": "Gemini 4 Neon (XHigh)"},
    {"modelId": "gemini-4-neon-medium", "name": "Gemini 4 Neon (Medium)"},
    {"modelId": "gemini-4-neon-low", "name": "Gemini 4 Neon (Low)"},
    {"modelId": "gemini-pro-orchestrator", "name": "Orchestrator (Carbon)"},
    {"modelId": "claude-opus-5-5-low", "name": "Claude Opus 5.5 (Low)"},
    {"modelId": "claude-opus-5-5-medium", "name": "Claude Opus 5.5 (Medium)"},
    {"modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)"},
]

CONFIG_OPTIONS = [
    {
        "id": "model",
        "name": "Model",
        "category": "model",
        "type": "select",
        "currentValue": "gemini-4-neon",
        "options": [
            {"value": "gemini-4-neon", "name": "Gemini 4 Neon"},
            {"value": "gemini-pro-orchestrator", "name": "Orchestrator (Carbon)"},
            {"value": "claude-opus-5-5", "name": "Claude Opus 5.5"},
        ],
    },
    {
        "id": "thought_level",
        "name": "Thinking Level",
        "category": "thought_level",
        "type": "select",
        "currentValue": "high",
        "options": [
            {"value": "low", "name": "Low"},
            {"value": "medium", "name": "Medium"},
            {"value": "high", "name": "High"},
            {"value": "xhigh", "name": "Extra"},
        ],
    },
]

grandchild_pid = None
if os.environ.get("FAKE_AGY_SPAWN_GRANDCHILD") == "1":
    gc = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
    grandchild_pid = gc.pid

log_event(
    {
        "event": "start",
        "pid": PID,
        "grandchild_pid": grandchild_pid,
        "argv": sys.argv[1:],
        "cwd": os.getcwd(),
        "auto_compact": os.environ.get("AGY_CLI_AUTO_COMPACT_OVERRIDE"),
        "no_proxy": os.environ.get("NO_PROXY"),
        "no_proxy_lower": os.environ.get("no_proxy"),
        "adc_auth": os.environ.get("AGY_ADC_AUTH"),
        "llm_gateway_url": os.environ.get("AGY_LLM_GATEWAY_URL"),
        "agent_file": read_agent_file_from_argv(sys.argv[1:]),
    }
)

session_counter = 0
perm_counter = 0
state_lock = threading.Lock()
pending_perm_events = {}
pending_perm_replies = {}
cancel_events = {}
second_prompt_events = {}


def request_permission(sid, tool_name, call_id):
    global perm_counter
    with state_lock:
        perm_counter += 1
        req_id = f"perm-{perm_counter}"
        ev = threading.Event()
        pending_perm_events[req_id] = ev

    send_json(
        {
            "jsonrpc": "2.0",
            "id": req_id,
            "method": "session/request_permission",
            "params": {
                "sessionId": sid,
                "toolCall": {
                    "sessionUpdate": "tool_call",
                    "toolCallId": call_id,
                    "name": tool_name,
                    "status": "pending",
                    "kind": "other",
                    "title": f"Run {tool_name}",
                },
                "options": [
                    {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
                    {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
                ],
            },
        }
    )
    ev.wait(timeout=5.0)
    with state_lock:
        reply = pending_perm_replies.pop(req_id, None)
        pending_perm_events.pop(req_id, None)
    log_event({"event": "perm_reply", "pid": PID, "tool": tool_name, "reply": reply})
    return reply


def run_prompt(req_id, params):
    sid = params.get("sessionId", "")
    blocks = params.get("prompt", [])
    text = " ".join(b.get("text", "") for b in blocks if b.get("type") == "text")

    if "crash_now" in text:
        sys.stderr.write("fatal fake_agy crash\n")
        sys.stderr.flush()
        os._exit(42)

    if "silent_cancel" in text:
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "working-silent..."},
                    },
                },
            }
        )
        # Never answer this session/prompt even after session/cancel.
        return

    if "after_late_cancel" in text:
        with state_lock:
            ev = second_prompt_events.get(sid)
        if ev is not None:
            ev.set()
        time.sleep(0.05)
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "fresh-ok"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"stopReason": "end_turn"},
            }
        )
        return

    if "late_cancel" in text:
        with state_lock:
            ev = second_prompt_events.setdefault(sid, threading.Event())
            ev.clear()
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "working-late..."},
                    },
                },
            }
        )
        # Wait until the next prompt starts, then emit a late response for the
        # cancelled prompt id.
        ev.wait(timeout=5.0)
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"stopReason": "cancelled"},
            }
        )
        return

    if "parallel_tools" in text:
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": "call_a",
                        "name": "mcp_p_read_file",
                        "status": "in_progress",
                        "rawInput": {"path": "a.rs", "toolSummary": "Read a.rs"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": "call_b",
                        "name": "mcp_p_read_file",
                        "status": "in_progress",
                        "rawInput": {"path": "b.rs", "toolSummary": "Read b.rs"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"stopReason": "end_turn"},
            }
        )
        return

    if "slow_cancel" in text:
        with state_lock:
            ev = cancel_events.setdefault(sid, threading.Event())
            ev.clear()
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "working..."},
                    },
                },
            }
        )
        ev.wait(timeout=5.0)
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "stopReason": "cancelled",
                    "usage": {
                        "inputTokens": 100,
                        "outputTokens": 5,
                        "cachedReadTokens": 0,
                        "cachedWriteTokens": 0,
                        "thoughtTokens": 0,
                        "totalTokens": 105,
                    },
                },
            }
        )
        return

    if "echo_and_deny" in text:
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "usage_update", "used": 0, "size": 1048576},
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_thought_chunk",
                        "content": {"type": "text", "text": "thinking step"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "usage_update", "used": 4200, "size": 1048576},
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "tool_call",
                        "toolCallId": "call_p1",
                        "name": "mcp_p_read_file",
                        "status": "in_progress",
                        "kind": "other",
                        "title": "Run mcp_p_read_file",
                    },
                },
            }
        )
        request_permission(sid, "mcp_p_read_file", "call_p1")
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "tool_call_update",
                        "toolCallId": "call_p1",
                        "name": "mcp_p_read_file",
                        "status": "completed",
                    },
                },
            }
        )
        request_permission(sid, "run_command", "call_bad1")
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "Hello "},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "world!"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "stopReason": "end_turn",
                    "usage": {
                        "inputTokens": 1000,
                        "outputTokens": 50,
                        "cachedReadTokens": 400,
                        "cachedWriteTokens": 100,
                        "thoughtTokens": 20,
                        "totalTokens": 1550,
                    },
                },
            }
        )
        return

    if "steer_hold" in text:
        with state_lock:
            ev = second_prompt_events.setdefault(f"steer:{sid}", threading.Event())
            ev.clear()
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "part1 "},
                    },
                },
            }
        )
        ev.wait(timeout=5.0)
        # Mimic agy 1.5.24: original prompt completes as soon as steer takes over.
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "stopReason": "end_turn",
                    "usage": {"inputTokens": 100, "outputTokens": 10, "totalTokens": 110},
                },
            }
        )
        return

    if "STEER_INJECT:" in text:
        with state_lock:
            ev = second_prompt_events.get(f"steer:{sid}")
        if ev is not None:
            ev.set()
        time.sleep(0.05)
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "steered-ok"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "stopReason": "end_turn",
                    "usage": {"inputTokens": 50, "outputTokens": 5, "totalTokens": 55},
                },
            }
        )
        return

    if "flood_updates" in text:
        for i in range(2100):
            send_json(
                {
                    "jsonrpc": "2.0",
                    "method": "session/update",
                    "params": {
                        "sessionId": sid,
                        "update": {"sessionUpdate": "usage_update", "used": i + 1},
                    },
                }
            )
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {"stopReason": "end_turn"},
            }
        )
        return

    # Default simple prompt turn.
    send_json(
        {
            "jsonrpc": "2.0",
            "method": "session/update",
            "params": {
                "sessionId": sid,
                "update": {
                    "sessionUpdate": "agent_message_chunk",
                    "content": {"type": "text", "text": f"reply:{sid}"},
                },
            },
        }
    )
    send_json(
        {
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "stopReason": "end_turn",
                "usage": {
                    "inputTokens": 200,
                    "outputTokens": 10,
                    "cachedReadTokens": 0,
                    "cachedWriteTokens": 0,
                    "thoughtTokens": 0,
                    "totalTokens": 210,
                },
            },
        }
    )


def handle_message(msg):
    global session_counter
    log_event({"event": "recv", "pid": PID, "msg": msg})

    # Response to a server-to-client request (permission reply).
    if "method" not in msg and "id" in msg:
        rid = msg["id"]
        with state_lock:
            ev = pending_perm_events.get(rid)
            if ev is not None:
                pending_perm_replies[rid] = msg.get("result")
                ev.set()
        return

    method = msg.get("method")
    req_id = msg.get("id")
    params = msg.get("params") or {}

    if method == "initialize":
        mcp_http = os.environ.get("FAKE_AGY_MCP_HTTP", "0") == "1"
        fork_cap = {} if os.environ.get("FAKE_AGY_SUPPORT_FORK", "0") == "1" else None
        sess_caps = {"resume": {}, "close": {}, "load": {}}
        if fork_cap is not None:
            sess_caps["fork"] = fork_cap
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": 1,
                    "agentCapabilities": {
                        "loadSession": True,
                        "promptCapabilities": {"image": True, "audio": False, "embeddedContext": True},
                        "sessionCapabilities": sess_caps,
                        "mcpCapabilities": {"http": mcp_http},
                        "_meta": {"antigravity": {"systemPrompt": {"append": True}}},
                    },
                    "agentInfo": {
                        "name": "Antigravity ACP Server",
                        "version": os.environ.get("FAKE_AGY_VERSION", "1.5.24"),
                    },
                    "authMethods": [
                        {"id": "oauth-personal", "name": "Log in with Google"},
                    ],
                },
            }
        )
    elif method == "session/new":
        session_counter += 1
        sid = f"sess-{PID}-{session_counter}"
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "sessionId": sid,
                    "models": {
                        "availableModels": AVAILABLE_MODELS,
                        "currentModelId": "gemini-4-neon-high",
                    },
                    "modes": {"currentModeId": "default", "availableModes": []},
                    "configOptions": CONFIG_OPTIONS,
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {"sessionUpdate": "usage_update", "used": 0, "size": 1048576},
                },
            }
        )
    elif method == "session/resume":
        if os.environ.get("FAKE_AGY_RESUME_NOT_FOUND") == "1":
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32002, "message": "session not found"},
                }
            )
        elif os.environ.get("FAKE_AGY_SUPPORT_RESUME", "0") == "1":
            sid = params.get("sessionId", "")
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "sessionId": sid,
                        "models": {
                            "availableModels": AVAILABLE_MODELS,
                            "currentModelId": os.environ.get(
                                "FAKE_AGY_CURRENT_MODEL", "gemini-4-neon-low"
                            ),
                        },
                        "configOptions": CONFIG_OPTIONS,
                    },
                }
            )
        else:
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32601, "message": "method not found"},
                }
            )
    elif method == "session/fork":
        if os.environ.get("FAKE_AGY_SUPPORT_FORK", "0") == "1":
            session_counter += 1
            child_sid = f"fork-{PID}-{session_counter}"
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": {
                        "sessionId": child_sid,
                        "models": {
                            "availableModels": AVAILABLE_MODELS,
                            "currentModelId": "gemini-4-neon-high",
                        },
                        "configOptions": CONFIG_OPTIONS,
                    },
                }
            )
        else:
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32601, "message": "method not found"},
                }
            )
    elif method == "session/load":
        sid = params.get("sessionId", "")
        # Replay a historical chunk before replying; client must ignore it.
        send_json(
            {
                "jsonrpc": "2.0",
                "method": "session/update",
                "params": {
                    "sessionId": sid,
                    "update": {
                        "sessionUpdate": "agent_message_chunk",
                        "content": {"type": "text", "text": "HISTORICAL_REPLAY"},
                    },
                },
            }
        )
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "modes": {"currentModeId": "default", "availableModes": []},
                    "configOptions": CONFIG_OPTIONS,
                },
            }
        )
    elif method == "session/set_model":
        if os.environ.get("FAKE_AGY_SLOW_SET_MODEL") == "1":
            def delayed_reply(rid):
                time.sleep(5.0)
                send_json({"jsonrpc": "2.0", "id": rid, "result": {}})
            threading.Thread(target=delayed_reply, args=(req_id,), daemon=True).start()
        elif os.environ.get("FAKE_AGY_NO_SET_MODEL") == "1":
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32601, "message": "method not found"},
                }
            )
        else:
            send_json({"jsonrpc": "2.0", "id": req_id, "result": {}})
    elif method == "session/set_config_option":
        if os.environ.get("FAKE_AGY_NO_SET_CONFIG") == "1":
            send_json(
                {
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "error": {"code": -32601, "message": "method not found"},
                }
            )
        else:
            send_json({"jsonrpc": "2.0", "id": req_id, "result": {"configOptions": CONFIG_OPTIONS}})
    elif method == "session/close":
        send_json({"jsonrpc": "2.0", "id": req_id, "result": {}})
    elif method == "session/cancel":
        sid = params.get("sessionId", "")
        with state_lock:
            ev = cancel_events.setdefault(sid, threading.Event())
            ev.set()
    elif method == "session/prompt":
        threading.Thread(target=run_prompt, args=(req_id, params), daemon=True).start()
    elif req_id is not None:
        send_json(
            {
                "jsonrpc": "2.0",
                "id": req_id,
                "error": {"code": -32601, "message": f"unknown method {method}"},
            }
        )


for raw_line in sys.stdin:
    raw_line = raw_line.strip()
    if not raw_line:
        continue
    try:
        message = json.loads(raw_line)
    except json.JSONDecodeError:
        continue
    handle_message(message)

if os.environ.get("FAKE_AGY_IGNORE_EOF") == "1":
    time.sleep(60.0)

log_event({"event": "exit", "pid": PID})
