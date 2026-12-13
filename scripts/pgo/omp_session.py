"""Reads an omp session (JSONL, version 3) into plain turns (python3 stdlib only).

The file is a tree of entries linked by `parentId`; the live conversation is the chain from the
last entry up to the root, which drops abandoned branches. On that chain:

  user message       -> starts a Turn (`prompt` is its text)
  assistant message  -> a Step: reasoning, text and tool calls (a call carries its result)
  compaction entry   -> a Compaction marker between the steps it falls between

Nothing here knows about Pled Harness or about anonymizing: it only reshapes.
"""

import json
from dataclasses import dataclass, field


@dataclass
class Call:
    name: str
    args: dict
    result: str = ""
    is_error: bool = False


@dataclass
class Step:
    text: str = ""
    reasoning: str = ""
    calls: list = field(default_factory=list)


@dataclass
class Turn:
    prompt: str
    steps: list = field(default_factory=list)


@dataclass
class Session:
    cwd: str
    turns: list
    # Number of steps (over all turns, as read) that precede each compaction.
    compactions: list


def _text(blocks):
    if isinstance(blocks, str):
        return blocks
    return "\n".join(b.get("text", "") for b in blocks if isinstance(b, dict) and b.get("type") == "text")


def chain(entries):
    """The entries of the live branch, root first."""
    by_id = {e["id"]: e for e in entries if "id" in e}
    leaf = next((e for e in reversed(entries) if "id" in e), None)
    out = []
    while leaf is not None and len(out) <= len(entries):
        out.append(leaf)
        leaf = by_id.get(leaf.get("parentId"))
    out.reverse()
    return out


def load(path):
    with open(path, encoding="utf-8") as handle:
        entries = [json.loads(line) for line in handle if line.strip()]
    return parse(entries)


def parse(entries):
    cwd = next((e.get("cwd", "") for e in entries if e.get("type") == "session"), "")
    live = chain(entries)
    calls = {}
    turns, compactions, count = [], [], 0
    for entry in live:
        kind = entry.get("type")
        message = entry.get("message") if kind == "message" else None
        if kind == "compaction":
            compactions.append(count)
        elif message and message.get("role") == "user":
            text = _text(message.get("content", "")).strip()
            if text:
                turns.append(Turn(text))
        elif message and message.get("role") == "assistant" and turns:
            if message.get("stopReason") not in ("toolUse", "stop"):
                continue
            step = Step()
            for block in message.get("content", []):
                if block.get("type") == "text":
                    step.text += block.get("text", "")
                elif block.get("type") == "thinking":
                    step.reasoning += block.get("thinking", "")
                elif block.get("type") == "toolCall":
                    call = Call(block.get("name", ""), block.get("arguments") or {})
                    calls[block.get("id")] = call
                    step.calls.append(call)
            if step.text.strip() or step.calls:
                turns[-1].steps.append(step)
                count += 1
        elif message and message.get("role") == "toolResult":
            call = calls.get(message.get("toolCallId"))
            if call:
                call.result = _text(message.get("content", []))
                call.is_error = bool(message.get("isError"))
    return Session(cwd, turns, compactions)
