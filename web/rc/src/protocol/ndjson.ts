import type { Attach, RequestPayload, ServerMessage } from "./types";

const MAX_NDJSON_LINE_BYTES = 8 * 1024 * 1024;
const textEncoder = new TextEncoder();

/**
 * Serializes a client Request envelope matching `pled_harness_types::protocol::Envelope`.
 */
export function buildRequestEnvelope(id: number, req: RequestPayload): Record<string, unknown> {
  return { id, ...req };
}

export interface AttachWindowOptions {
  historyLimit?: number;
  afterItemSeq?: number;
}

/**
 * Serializes an `AttachEnvelope` carrying an optional stable `idempotency_key`
 * and optional chunk/delta history window parameters.
 */
export function buildAttachEnvelope(
  id: number,
  attach: Attach,
  idempotencyKey?: string,
  options?: AttachWindowOptions,
): Record<string, unknown> {
  const env: Record<string, unknown> = {
    id,
    type: "attach",
    ...attach,
  };
  if (idempotencyKey) {
    env.idempotency_key = idempotencyKey;
  }
  if (options?.historyLimit !== undefined) {
    env.history_limit = options.historyLimit;
  }
  if (options?.afterItemSeq !== undefined) {
    env.after_item_seq = options.afterItemSeq;
  }
  return env;
}

export function encodeNdjsonLine(obj: Record<string, unknown>): Uint8Array {
  return textEncoder.encode(`${JSON.stringify(obj)}\n`);
}

/**
 * Streaming NDJSON decoder for arbitrary byte chunks arriving from Noise transport frames.
 * Handles multi-byte UTF-8 split across frames, CRLF, and caps line length to avoid OOM.
 */
export class NdjsonLineDecoder {
  private readonly decoder = new TextDecoder("utf-8", { fatal: false });
  private buffer = "";
  private readonly maxLineBytes: number;

  constructor(maxLineBytes = MAX_NDJSON_LINE_BYTES) {
    this.maxLineBytes = maxLineBytes;
  }

  push(chunk: Uint8Array): ServerMessage[] {
    const text = this.decoder.decode(chunk, { stream: true });
    this.buffer += text;
    if (this.buffer.length > this.maxLineBytes && !this.buffer.includes("\n")) {
      this.buffer = "";
      throw new Error(`NDJSON line exceeded ${this.maxLineBytes} characters`);
    }

    const messages: ServerMessage[] = [];
    let newlineIdx = this.buffer.indexOf("\n");
    while (newlineIdx !== -1) {
      const line = this.buffer.slice(0, newlineIdx).replace(/\r$/, "");
      this.buffer = this.buffer.slice(newlineIdx + 1);
      if (line.length > this.maxLineBytes) {
        throw new Error(`NDJSON line exceeded ${this.maxLineBytes} characters`);
      }
      if (line.trim().length > 0) {
        const parsed = JSON.parse(line) as ServerMessage;
        if (
          typeof parsed !== "object" ||
          parsed === null ||
          typeof (parsed as { channel?: unknown }).channel !== "string"
        ) {
          throw new Error("Invalid ServerMessage: missing channel tag");
        }
        messages.push(parsed);
      }
      newlineIdx = this.buffer.indexOf("\n");
    }
    return messages;
  }

  reset(): void {
    this.buffer = "";
  }
}

/**
 * Encodes arbitrary bytes to standard base64 without risking call-stack overflow
 * on large chunks (such as 384 KiB `UploadChunk` payloads).
 */
export function base64Encode(bytes: Uint8Array): string {
  const CHUNK = 0x8000;
  let binary = "";
  for (let i = 0; i < bytes.length; i += CHUNK) {
    const slice = bytes.subarray(i, Math.min(i + CHUNK, bytes.length));
    binary += String.fromCharCode(...slice);
  }
  return btoa(binary);
}

/**
 * Computes lowercase hex SHA-256 of bytes using WebCrypto.
 */
export async function sha256Hex(bytes: Uint8Array): Promise<string> {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  const digest = await globalThis.crypto.subtle.digest("SHA-256", copy);
  const view = new Uint8Array(digest);
  let out = "";
  for (let i = 0; i < view.length; i++) {
    out += view[i].toString(16).padStart(2, "0");
  }
  return out;
}

export function formatBytes(bytes: number): string {
  const KB = 1024;
  if (bytes < KB) return `${bytes} B`;
  const unit = (v: number, name: string) => (v < 10 ? `${v.toFixed(1)} ${name}` : `${Math.round(v)} ${name}`);
  if (bytes < KB * KB) return unit(bytes / KB, "KB");
  if (bytes < KB * KB * KB) return unit(bytes / (KB * KB), "MB");
  return unit(bytes / (KB * KB * KB), "GB");
}

export function formatDuration(ms: number): string {
  if (ms < 1000) return `${Math.max(0, Math.round(ms))}ms`;
  const secs = ms / 1000;
  if (secs < 60) return `${secs.toFixed(secs < 10 ? 1 : 0)}s`;
  const mins = Math.floor(secs / 60);
  const remSecs = Math.round(secs % 60);
  return `${mins}m ${remSecs}s`;
}
