import {
  base64Encode,
  buildAttachEnvelope,
  buildRequestEnvelope,
  encodeNdjsonLine,
  NdjsonLineDecoder,
  sha256Hex,
  type AttachWindowOptions,
} from "../protocol/ndjson";
import {
  MAX_UPLOAD_BYTES,
  PROTOCOL_VERSION,
  UPLOAD_CHUNK_BYTES,
  type Attach,
  type DaemonEvent,
  type FileAttachment,
  type Reply,
  type RequestPayload,
  type ServerMessage,
  type SessionSnapshot,
  type UploadProgress,
} from "../protocol/types";
import {
  buildRelayEndpoint,
  parsePairingCodeForBrowser,
  validateBrowserRelayUrl,
} from "../security/pairing";
import type { HostIdentity } from "../storage/vault";
import {
  initPledRemoteWasm,
  type ParsedPairingCode,
  type PledRemoteWasm,
  type WasmTransport,
} from "../wasm/pledRemoteWasm";

export type ConnectionState = "disconnected" | "connecting" | "connected" | "reconnecting";

export interface ConnectionStatusInfo {
  state: ConnectionState;
  attempt: number;
  error?: string;
  daemonVersion?: string;
  protocol?: number;
}

export interface NoiseClientListener {
  onStatus?: (info: ConnectionStatusInfo) => void;
  onEvent?: (seq: number, event: DaemonEvent) => void;
  onResync?: (snapshot: SessionSnapshot | null, currentSeq?: number) => void;
  onError?: (message: string) => void;
  onRevoked?: (reason: string) => void;
}

interface PendingRequest {
  resolve: (reply: Reply) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
  method: string;
}

const APP_VERSION = "0.1.0-web";
const HANDSHAKE_TIMEOUT_MS = 15_000;
const REQUEST_TIMEOUT_MS = 30_000;
const REKEY_CHECK_INTERVAL_MS = 60_000;
const BACKOFF_BASE_MS = 500;
const BACKOFF_MAX_MS = 15_000;

let wasmSingletonPromise: Promise<PledRemoteWasm> | null = null;

/** Lazily loads and caches `/pled_harness_remote_wasm.wasm`. */
export function loadPledWasm(): Promise<PledRemoteWasm> {
  if (!wasmSingletonPromise) {
    wasmSingletonPromise = initPledRemoteWasm("/pled_harness_remote_wasm.wasm").catch((err) => {
      wasmSingletonPromise = null;
      throw err;
    });
  }
  return wasmSingletonPromise;
}

/** Parses and validates a pairing code via WASM (checking `tcp://` browser rules first). */
export async function parsePairingCode(code: string): Promise<ParsedPairingCode> {
  const wasm = await loadPledWasm();
  return parsePairingCodeForBrowser(code, (cleaned) => wasm.parsePairingCode(cleaned));
}

function randomId(prefix: string): string {
  if (globalThis.crypto?.randomUUID) {
    return `${prefix}_${globalThis.crypto.randomUUID()}`;
  }
  const bytes = new Uint8Array(12);
  globalThis.crypto.getRandomValues(bytes);
  return `${prefix}_${Array.from(bytes, (b) => b.toString(16).padStart(2, "0")).join("")}`;
}

function openRelayWebSocket(relayUrl: string, roomId: string): Promise<WebSocket> {
  const urlCheck = validateBrowserRelayUrl(relayUrl);
  if (!urlCheck.ok) {
    return Promise.reject(new Error(urlCheck.reason));
  }
  const endpoint = buildRelayEndpoint(relayUrl, roomId);
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(endpoint);
    ws.binaryType = "arraybuffer";
    let settled = false;
    const timer = setTimeout(() => {
      if (!settled) {
        settled = true;
        ws.close();
        reject(new Error("Timed out connecting to relay WebSocket."));
      }
    }, HANDSHAKE_TIMEOUT_MS);

    ws.onopen = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        resolve(ws);
      }
    };
    ws.onerror = () => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error("Failed to connect to relay WebSocket."));
      }
    };
    ws.onclose = (ev) => {
      if (!settled) {
        settled = true;
        clearTimeout(timer);
        reject(new Error(ev.reason || "Relay WebSocket closed before handshake."));
      }
    };
  });
}

function recvSingleBinaryFrame(ws: WebSocket, timeoutMs = HANDSHAKE_TIMEOUT_MS): Promise<Uint8Array> {
  return new Promise((resolve, reject) => {
    let settled = false;
    const cleanup = () => {
      clearTimeout(timer);
      ws.removeEventListener("message", onMessage);
      ws.removeEventListener("close", onClose);
      ws.removeEventListener("error", onError);
    };
    const onMessage = (ev: MessageEvent) => {
      if (settled) return;
      if (typeof ev.data === "string") {
        settled = true;
        cleanup();
        reject(new Error("Protocol error: unexpected text frame from host."));
        return;
      }
      if (ev.data instanceof ArrayBuffer) {
        settled = true;
        cleanup();
        resolve(new Uint8Array(ev.data));
        return;
      }
    };
    const onClose = (ev: CloseEvent) => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new Error(ev.reason || "The host closed the connection."));
    };
    const onError = () => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new Error("Relay connection error during handshake."));
    };
    const timer = setTimeout(() => {
      if (settled) return;
      settled = true;
      cleanup();
      reject(new Error("Timed out waiting for host handshake reply."));
    }, timeoutMs);

    ws.addEventListener("message", onMessage);
    ws.addEventListener("close", onClose);
    ws.addEventListener("error", onError);
  });
}

function sendBinary(ws: WebSocket, bytes: Uint8Array): void {
  if (ws.readyState !== WebSocket.OPEN) {
    throw new Error("WebSocket is not open.");
  }
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  ws.send(copy);
}

/**
 * Browser Noise transport client over `WebSocket` using `pled_harness_remote_wasm`.
 * Handles XXpsk3 pairing, KK resume with `Kind::Ready` replay protection, periodic rekeying,
 * NDJSON request/reply/event framing (protocol v39), and exponential-backoff reconnect with
 * automatic session re-attach + snapshot resync.
 */
export class WasmNoiseClient {
  private readonly wasm: PledRemoteWasm;
  private readonly identity: HostIdentity;
  private readonly listener: NoiseClientListener;
  private readonly clientId: string;

  private ws: WebSocket | null = null;
  private transport: WasmTransport | null = null;
  private readonly ndjson = new NdjsonLineDecoder();
  private readonly pending = new Map<number, PendingRequest>();
  private nextReqId = 1;
  private rekeyTimer: ReturnType<typeof setInterval> | null = null;
  private reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  private reconnectAttempt = 0;
  private manualClose = false;
  private revoked = false;
  private attachedSessionId: string | null = null;
  private status: ConnectionState = "disconnected";
  private daemonVersion?: string;
  private protocol?: number;
  private hostName?: string;

  private constructor(
    wasm: PledRemoteWasm,
    identity: HostIdentity,
    listener: NoiseClientListener,
  ) {
    this.wasm = wasm;
    this.identity = identity;
    this.listener = listener;
    this.clientId = randomId("web");
  }

  /**
   * Pairs with a host using a one-time `pled://pair/1/...` code (`Noise_XXpsk3`).
   * Returns both the newly persisted identity fields (including generated keypair)
   * and a live, Hello-negotiated `WasmNoiseClient`.
   */
  static async pair(options: {
    code: string;
    deviceName: string;
    label?: string;
    ephemeral: boolean;
    listener?: NoiseClientListener;
  }): Promise<{ identity: HostIdentity; client: WasmNoiseClient }> {
    const wasm = await loadPledWasm();
    const parsed = parsePairingCodeForBrowser(options.code, (cleaned) => wasm.parsePairingCode(cleaned));
    const deviceName = options.deviceName.trim().slice(0, 48) || "Pled Web";
    const keypair = wasm.generateDeviceKeypair();
    const cleanedCode = options.code.trim();

    const pairSession = wasm.createPairSession(keypair.privateKeyHex, deviceName, cleanedCode);
    let ws: WebSocket | null = null;
    let transport: WasmTransport | null = null;

    try {
      ws = await openRelayWebSocket(parsed.relayUrl, parsed.roomId);
      sendBinary(ws, pairSession.firstMessage());

      const hostReply = await recvSingleBinaryFrame(ws);
      const result = pairSession.handleHostReply(hostReply);
      transport = result.transport;
      sendBinary(ws, result.msg3);

      const confirmFrame = await recvSingleBinaryFrame(ws).catch((err) => {
        throw new Error(
          err instanceof Error && /closed/i.test(err.message)
            ? "Host closed the connection: pairing code is wrong or expired."
            : err instanceof Error
              ? err.message
              : "Pairing confirmation failed.",
        );
      });
      const confirm = transport.decryptFrame(confirmFrame);
      if (confirm.kind === "close") {
        const reason = new TextDecoder().decode(confirm.payload) || "Pairing refused by host.";
        throw new Error(reason);
      }
      if (confirm.kind !== "paired") {
        throw new Error(`Unexpected confirmation frame during pairing: ${confirm.kind}`);
      }

      const now = Date.now();
      const label =
        options.label?.trim() ||
        (() => {
          try {
            return new URL(parsed.relayUrl).host;
          } catch {
            return parsed.roomId.slice(0, 8);
          }
        })();

      const identity: HostIdentity = {
        id: randomId("host"),
        label,
        deviceName,
        deviceId: keypair.deviceId,
        relayUrl: parsed.relayUrl,
        hostKeyHex: parsed.hostKeyHex,
        roomId: parsed.roomId,
        privateKeyHex: keypair.privateKeyHex,
        createdAt: now,
        lastConnectedAt: now,
        ephemeral: options.ephemeral,
      };

      const client = new WasmNoiseClient(wasm, identity, options.listener ?? {});
      client.attachLiveSocket(ws, transport);
      ws = null;
      transport = null;
      await client.negotiateHello();
      client.emitStatus("connected", 0);
      return { identity, client };
    } catch (err) {
      pairSession.dispose();
      transport?.dispose();
      if (ws) {
        try {
          ws.close();
        } catch {
          // ignore close errors
        }
      }
      throw err;
    }
  }

  /**
   * Connects (resumes) a previously paired host using `Noise_KK` and emits the
   * encrypted `Kind::Ready` replay-protection frame.
   */
  static async connect(
    identity: HostIdentity,
    listener: NoiseClientListener = {},
  ): Promise<WasmNoiseClient> {
    const wasm = await loadPledWasm();
    const client = new WasmNoiseClient(wasm, identity, listener);
    await client.dialAndResume(false);
    return client;
  }

  getConnectionState(): ConnectionState {
    return this.status;
  }

  getHostId(): string {
    return this.identity.id;
  }

  setAttachedSessionId(sessionId: string | null): void {
    this.attachedSessionId = sessionId;
  }

  private emitStatus(state: ConnectionState, attempt: number, error?: string): void {
    this.status = state;
    this.listener.onStatus?.({
      state,
      attempt,
      error,
      daemonVersion: this.daemonVersion,
      protocol: this.protocol,
    });
  }

  private async dialAndResume(isReconnect: boolean): Promise<void> {
    if (this.manualClose || this.revoked) return;
    this.emitStatus(isReconnect ? "reconnecting" : "connecting", this.reconnectAttempt);

    const resumeSession = this.wasm.createResumeSession(
      this.identity.privateKeyHex,
      this.identity.hostKeyHex,
      this.identity.roomId,
    );
    let ws: WebSocket | null = null;
    let transport: WasmTransport | null = null;

    try {
      ws = await openRelayWebSocket(this.identity.relayUrl, this.identity.roomId);
      sendBinary(ws, resumeSession.firstMessage());

      const hostReply = await recvSingleBinaryFrame(ws);
      const result = resumeSession.handleHostReply(hostReply);
      transport = result.transport;
      // Liveness / replay-protection proof: host starts nothing until Ready arrives.
      sendBinary(ws, result.readyFrame);

      this.attachLiveSocket(ws, transport);
      ws = null;
      transport = null;

      await this.negotiateHello();
      this.reconnectAttempt = 0;
      this.emitStatus("connected", 0);

      if (isReconnect && this.attachedSessionId) {
        try {
          const snap = await this.attach({ kind: "resume", session: this.attachedSessionId });
          this.listener.onResync?.(snap);
        } catch (err) {
          this.listener.onError?.(
            `Re-attach failed after reconnect: ${err instanceof Error ? err.message : String(err)}`,
          );
          this.listener.onResync?.(null);
        }
      }
    } catch (err) {
      resumeSession.dispose();
      transport?.dispose();
      if (ws) {
        try {
          ws.close();
        } catch {
          // ignore
        }
      }
      const message = err instanceof Error ? err.message : String(err);
      if (/refused:/i.test(message)) {
        this.revoked = true;
        this.emitStatus("disconnected", this.reconnectAttempt, message);
        this.listener.onRevoked?.(message);
        throw err;
      }
      if (!isReconnect) {
        this.emitStatus("disconnected", this.reconnectAttempt, message);
        throw err;
      }
      this.scheduleReconnect(message);
    }
  }

  private attachLiveSocket(ws: WebSocket, transport: WasmTransport): void {
    this.teardownActiveLink();
    this.ws = ws;
    this.transport = transport;
    this.ndjson.reset();

    ws.onmessage = (ev: MessageEvent) => {
      if (typeof ev.data === "string") {
        this.handleLinkDrop("Unexpected text frame from relay.");
        return;
      }
      if (!(ev.data instanceof ArrayBuffer) || !this.transport) return;
      try {
        const frame = this.transport.decryptFrame(new Uint8Array(ev.data));
        if (frame.kind === "data") {
          const messages = this.ndjson.push(frame.payload);
          for (const msg of messages) {
            this.handleServerMessage(msg);
          }
        } else if (frame.kind === "rekey") {
          // Incoming cipher already advanced in WASM.
        } else if (frame.kind === "close") {
          const reason = new TextDecoder().decode(frame.payload) || "Session closed by host.";
          if (/revok|unpair|refus/i.test(reason)) {
            this.revoked = true;
            this.teardownActiveLink();
            this.emitStatus("disconnected", 0, reason);
            this.listener.onRevoked?.(reason);
          } else {
            this.handleLinkDrop(reason);
          }
        }
      } catch (err) {
        const message = err instanceof Error ? err.message : String(err);
        this.handleLinkDrop(`Transport error: ${message}`);
      }
    };

    ws.onclose = (ev: CloseEvent) => {
      if (this.ws !== ws) return;
      this.handleLinkDrop(ev.reason || "Connection lost.");
    };

    ws.onerror = () => {
      if (this.ws !== ws) return;
      this.handleLinkDrop("Relay WebSocket error.");
    };

    this.rekeyTimer = setInterval(() => {
      this.maybeSendRekey();
    }, REKEY_CHECK_INTERVAL_MS);
  }

  private maybeSendRekey(): void {
    if (!this.transport || !this.ws || this.ws.readyState !== WebSocket.OPEN) return;
    try {
      const frame = this.transport.maybeRekey();
      if (frame) {
        sendBinary(this.ws, frame);
      }
    } catch (err) {
      this.handleLinkDrop(
        `Rekey failed: ${err instanceof Error ? err.message : String(err)}`,
      );
    }
  }

  private handleLinkDrop(reason: string): void {
    this.teardownActiveLink();
    this.rejectAllPending(new Error(reason));
    if (this.manualClose || this.revoked) {
      this.emitStatus("disconnected", 0, reason);
      return;
    }
    this.scheduleReconnect(reason);
  }

  private scheduleReconnect(reason?: string): void {
    if (this.manualClose || this.revoked || this.reconnectTimer) return;
    this.reconnectAttempt += 1;
    const exp = Math.min(BACKOFF_MAX_MS, BACKOFF_BASE_MS * Math.pow(2, this.reconnectAttempt - 1));
    const jitter = Math.floor(Math.random() * Math.min(400, exp * 0.25));
    const delayMs = exp + jitter;
    this.emitStatus("reconnecting", this.reconnectAttempt, reason);
    this.reconnectTimer = setTimeout(() => {
      this.reconnectTimer = null;
      void this.dialAndResume(true);
    }, delayMs);
  }

  private teardownActiveLink(): void {
    if (this.rekeyTimer) {
      clearInterval(this.rekeyTimer);
      this.rekeyTimer = null;
    }
    if (this.ws) {
      const ws = this.ws;
      this.ws = null;
      ws.onmessage = null;
      ws.onclose = null;
      ws.onerror = null;
      try {
        if (ws.readyState === WebSocket.OPEN || ws.readyState === WebSocket.CONNECTING) {
          ws.close();
        }
      } catch {
        // ignore
      }
    }
    if (this.transport) {
      this.transport.dispose();
      this.transport = null;
    }
  }

  private rejectAllPending(error: Error): void {
    for (const [id, pending] of this.pending.entries()) {
      clearTimeout(pending.timer);
      pending.reject(error);
      this.pending.delete(id);
    }
  }

  private handleServerMessage(msg: ServerMessage): void {
    if (msg.channel === "reply") {
      const pending = this.pending.get(msg.id);
      if (pending) {
        this.pending.delete(msg.id);
        clearTimeout(pending.timer);
        pending.resolve(msg.reply);
      }
      return;
    }
    if (msg.channel === "resync") {
      this.listener.onResync?.(null, msg.current_seq);
      return;
    }
    if (msg.channel === "event") {
      if (msg.event.type === "resync") {
        this.listener.onResync?.(null);
      } else {
        this.listener.onEvent?.(msg.seq, msg.event);
      }
    }
  }

  private sendEncryptedJson(obj: Record<string, unknown>): void {
    if (!this.transport || !this.ws || this.ws.readyState !== WebSocket.OPEN) {
      throw new Error("Not connected to host.");
    }
    const lineBytes = encodeNdjsonLine(obj);
    const frames = this.transport.encryptStream(lineBytes);
    for (const frame of frames) {
      sendBinary(this.ws, frame);
    }
  }

  private sendRawEnvelope(
    id: number,
    payload: Record<string, unknown>,
    method: string,
    timeoutMs = REQUEST_TIMEOUT_MS,
  ): Promise<Reply> {
    return new Promise((resolve, reject) => {
      if (!this.transport || !this.ws || this.ws.readyState !== WebSocket.OPEN) {
        reject(new Error("Not connected to host."));
        return;
      }
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`Request "${method}" timed out.`));
      }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer, method });
      try {
        this.sendEncryptedJson(payload);
      } catch (err) {
        this.pending.delete(id);
        clearTimeout(timer);
        reject(err instanceof Error ? err : new Error(String(err)));
      }
    });
  }

  async request(req: RequestPayload, timeoutMs = REQUEST_TIMEOUT_MS): Promise<Reply> {
    const id = this.nextReqId++;
    const envelope = buildRequestEnvelope(id, req);
    return this.sendRawEnvelope(id, envelope, req.type, timeoutMs);
  }

  private async negotiateHello(): Promise<void> {
    const reply = await this.request({
      type: "hello",
      client_id: this.clientId,
      app_version: APP_VERSION,
      protocol: PROTOCOL_VERSION,
      frontend: "remote",
    });
    if (reply.type === "error") {
      throw new Error(reply.message);
    }
    if (reply.type !== "hello") {
      throw new Error(`Unexpected hello reply: ${reply.type}`);
    }
    if (reply.protocol !== PROTOCOL_VERSION) {
      throw new Error(
        `Protocol mismatch: web client uses v${PROTOCOL_VERSION}, host daemon uses v${reply.protocol}.`,
      );
    }
    this.daemonVersion = reply.daemon_version;
    this.protocol = reply.protocol;
    this.hostName =
      typeof reply.host_name === "string" && reply.host_name.trim().length > 0
        ? reply.host_name.trim()
        : undefined;
  }

  getHostName(): string | undefined {
    return this.hostName;
  }

  async attach(
    attach: Attach,
    idempotencyKey?: string,
    options?: AttachWindowOptions,
  ): Promise<SessionSnapshot> {
    const id = this.nextReqId++;
    const envelope = buildAttachEnvelope(
      id,
      attach,
      idempotencyKey ?? randomId("att"),
      options,
    );
    const reply = await this.sendRawEnvelope(id, envelope, "attach");
    if (reply.type === "error") throw new Error(reply.message);
    if (reply.type === "no_model") {
      throw new Error("Host has no model configured. Configure a provider on the host daemon first.");
    }
    if (reply.type !== "attached") {
      throw new Error(`Unexpected attach reply: ${reply.type}`);
    }
    this.attachedSessionId = reply.meta.id;
    const { type: _t, ...snapshot } = reply;
    return snapshot;
  }

  async getSnapshot(): Promise<SessionSnapshot> {
    const reply = await this.request({ type: "get_snapshot" });
    if (reply.type === "error") throw new Error(reply.message);
    if (reply.type !== "snapshot") {
      throw new Error(`Unexpected snapshot reply: ${reply.type}`);
    }
    const { type: _t, ...snapshot } = reply;
    return snapshot;
  }

  async sendUserMessage(
    text: string,
    files: FileAttachment[] = [],
    messageId = randomId("msg"),
  ): Promise<string> {
    const reply = await this.request({
      type: "user_message",
      text,
      message_id: messageId,
      ...(files.length > 0 ? { files } : {}),
    });
    if (reply.type === "error") throw new Error(reply.message);
    return messageId;
  }

  /**
   * Streams a local browser `File` to the host via sequential `UploadChunk` RPCs.
   * Verifies SHA-256 on the host and returns `FileAttachment::Upload`.
   */
  async uploadFile(
    file: File,
    onProgress?: (uploadedBytes: number, totalBytes: number) => void,
    signal?: AbortSignal,
  ): Promise<Extract<FileAttachment, { kind: "upload" }>> {
    if (file.size > MAX_UPLOAD_BYTES) {
      throw new Error(`File "${file.name}" exceeds the 100 MB upload limit.`);
    }
    const buffer = new Uint8Array(await file.arrayBuffer());
    if (signal?.aborted) {
      throw new Error(`Upload cancelled for "${file.name}".`);
    }
    const sha256 = await sha256Hex(buffer);
    if (signal?.aborted) {
      throw new Error(`Upload cancelled for "${file.name}".`);
    }
    const total = buffer.byteLength;
    let offset = 0;
    let uploadId: string | undefined;

    if (total === 0) {
      const reply = await this.request({
        type: "upload_chunk",
        sha256,
        name: file.name || "file",
        size: 0,
        offset: 0,
        data: "",
      });
      if (reply.type === "error") throw new Error(reply.message);
      if (reply.type !== "upload" || !reply.done) {
        throw new Error(`Upload failed for "${file.name}".`);
      }
      onProgress?.(0, 0);
      return { kind: "upload", hash: sha256, name: file.name || "file" };
    }

    while (offset < total) {
      if (signal?.aborted) {
        throw new Error(`Upload cancelled for "${file.name}".`);
      }
      const end = Math.min(offset + UPLOAD_CHUNK_BYTES, total);
      const chunk = buffer.subarray(offset, end);
      const reply = await this.request(
        {
          type: "upload_chunk",
          sha256,
          name: file.name || "file",
          size: total,
          offset,
          ...(uploadId ? { upload: uploadId } : {}),
          data: base64Encode(chunk),
        },
        60_000,
      );
      if (reply.type === "error") {
        throw new Error(reply.message);
      }
      if (reply.type !== "upload") {
        throw new Error(`Unexpected upload reply: ${reply.type}`);
      }
      const progress: UploadProgress = reply;
      if (progress.done) {
        onProgress?.(total, total);
        return { kind: "upload", hash: sha256, name: file.name || "file" };
      }
      if (!progress.upload) {
        throw new Error(`Host did not return an upload id for "${file.name}".`);
      }
      uploadId = progress.upload;
      if (progress.received <= offset) {
        throw new Error(`Upload stalled for "${file.name}" at offset ${offset}.`);
      }
      offset = progress.received;
      onProgress?.(offset, total);
    }

    return { kind: "upload", hash: sha256, name: file.name || "file" };
  }

  disconnect(): void {
    this.manualClose = true;
    if (this.reconnectTimer) {
      clearTimeout(this.reconnectTimer);
      this.reconnectTimer = null;
    }
    this.teardownActiveLink();
    this.rejectAllPending(new Error("Disconnected."));
    this.emitStatus("disconnected", 0);
  }
}
