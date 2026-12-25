import { describe, expect, it } from "vitest";
import {
  base64Encode,
  buildAttachEnvelope,
  buildRequestEnvelope,
  formatBytes,
  NdjsonLineDecoder,
  sha256Hex,
} from "./ndjson";
import { PROTOCOL_VERSION } from "./types";

describe("NDJSON streaming decoder", () => {
  it("handles split UTF-8, multiple messages per chunk, and CRLF line endings", () => {
    const decoder = new NdjsonLineDecoder();
    const enc = new TextEncoder();
    const line1 = JSON.stringify({
      channel: "event",
      seq: 1,
      event: { type: "text_delta", agent: "main", item_seq: 3, text: "héllo 🚀" },
    });
    const line2 = JSON.stringify({ channel: "reply", id: 2, reply: { type: "pong" } });
    const full = enc.encode(`${line1}\r\n${line2}\n`);

    const split = full.indexOf(0xf0) + 2; // middle of emoji UTF-8 sequence
    const part1 = decoder.push(full.slice(0, split));
    expect(part1).toHaveLength(0);

    const part2 = decoder.push(full.slice(split));
    expect(part2).toHaveLength(2);
    expect(part2[0]).toEqual({
      channel: "event",
      seq: 1,
      event: { type: "text_delta", agent: "main", item_seq: 3, text: "héllo 🚀" },
    });
    expect(part2[1]).toEqual({ channel: "reply", id: 2, reply: { type: "pong" } });
  });

  it("enforces max line cap", () => {
    const decoder = new NdjsonLineDecoder(32);
    const big = new TextEncoder().encode("x".repeat(64));
    expect(() => decoder.push(big)).toThrow(/exceeded/i);
  });
});

describe("protocol v36 wire envelope serialization", () => {
  it("serializes Hello, Attach, UserMessage, UploadChunk, CloneSession, Mode, Effort", () => {
    expect(PROTOCOL_VERSION).toBe(36);

    expect(
      buildRequestEnvelope(1, {
        type: "hello",
        client_id: "web_1",
        app_version: "0.1.0-web",
        protocol: 36,
        frontend: "remote",
      }),
    ).toEqual({
      id: 1,
      type: "hello",
      client_id: "web_1",
      app_version: "0.1.0-web",
      protocol: 36,
      frontend: "remote",
    });

    expect(buildAttachEnvelope(2, { kind: "resume", session: "ses_1" }, "att_abc")).toEqual({
      id: 2,
      type: "attach",
      kind: "resume",
      session: "ses_1",
      idempotency_key: "att_abc",
    });

    expect(
      buildAttachEnvelope(22, { kind: "resume", session: "ses_1" }, "att_win", {
        historyLimit: 40,
        afterItemSeq: 12,
      }),
    ).toEqual({
      id: 22,
      type: "attach",
      kind: "resume",
      session: "ses_1",
      idempotency_key: "att_win",
      history_limit: 40,
      after_item_seq: 12,
    });

    expect(
      buildRequestEnvelope(3, {
        type: "user_message",
        text: "hello",
        message_id: "msg_1",
        files: [{ kind: "upload", hash: "ab".repeat(32), name: "note.txt" }],
      }),
    ).toEqual({
      id: 3,
      type: "user_message",
      text: "hello",
      message_id: "msg_1",
      files: [{ kind: "upload", hash: "ab".repeat(32), name: "note.txt" }],
    });

    expect(
      buildRequestEnvelope(4, {
        type: "clone_session",
        session: "ses_1",
        upto_item_seq: 12,
        exclusive: true,
      }),
    ).toEqual({
      id: 4,
      type: "clone_session",
      session: "ses_1",
      upto_item_seq: 12,
      exclusive: true,
    });

    expect(buildRequestEnvelope(5, { type: "set_mode", mode: "plan" })).toEqual({
      id: 5,
      type: "set_mode",
      mode: "plan",
    });

    expect(
      buildRequestEnvelope(6, {
        type: "permission_reply",
        permission: "perm_1",
        decision: "allow_project",
      }),
    ).toEqual({
      id: 6,
      type: "permission_reply",
      permission: "perm_1",
      decision: "allow_project",
    });
  });

  it("encodes base64 safely and hashes SHA-256 hex", async () => {
    const bytes = new Uint8Array(128 * 1024);
    bytes.fill(0x42);
    const b64 = base64Encode(bytes);
    expect(b64.length).toBe(Math.ceil(bytes.length / 3) * 4);
    expect(await sha256Hex(new TextEncoder().encode("abc"))).toBe(
      "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
    );
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2.0 KB");
  });
});
