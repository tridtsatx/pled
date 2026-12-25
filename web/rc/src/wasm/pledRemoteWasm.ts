/**
 * Strictly-typed loader and session API over the raw C-ABI `pled_harness_remote_wasm` module.
 * Uses `globalThis.crypto.getRandomValues` to back `env.pled_getrandom` and passes explicit
 * millisecond timestamps so no `std::time::Instant` calls happen in WebAssembly.
 */

export interface ParsedPairingCode {
  hostKeyHex: string;
  pskHex: string;
  expiresAt: number;
  relayUrl: string;
  roomId: string;
}

export interface GeneratedKeypair {
  privateKeyHex: string;
  publicKeyHex: string;
  deviceId: string;
}

export type DecryptedFrameKind = "data" | "rekey" | "close" | "paired" | "ready";

export interface DecryptedFrame {
  kind: DecryptedFrameKind;
  payload: Uint8Array;
}

interface RawWasmExports extends WebAssembly.Exports {
  memory: WebAssembly.Memory;
  pled_alloc(len: number): number;
  pled_free(ptr: number, len: number): void;
  pled_protocol_version(): number;
  pled_result_ptr(): number;
  pled_result_len(): number;
  pled_last_error_ptr(): number;
  pled_last_error_len(): number;
  pled_validate_relay_url(ptr: number, len: number): number;
  pled_validate_remote_url(ptr: number, len: number): number;
  pled_parse_pairing_code(ptr: number, len: number): number;
  pled_generate_keypair(): number;
  pled_pair_new(
    privPtr: number,
    privLen: number,
    namePtr: number,
    nameLen: number,
    codePtr: number,
    codeLen: number,
    nowUnixSecs: bigint,
  ): number;
  pled_pair_first_msg(handle: number): number;
  pled_pair_handle_reply(handle: number, replyPtr: number, replyLen: number, nowMs: bigint): number;
  pled_pair_free(handle: number): void;
  pled_resume_new(
    privPtr: number,
    privLen: number,
    hostPubPtr: number,
    hostPubLen: number,
    roomPtr: number,
    roomLen: number,
  ): number;
  pled_resume_first_msg(handle: number): number;
  pled_resume_handle_reply(handle: number, replyPtr: number, replyLen: number, nowMs: bigint): number;
  pled_resume_free(handle: number): void;
  pled_transport_encrypt(handle: number, dataPtr: number, dataLen: number, nowMs: bigint): number;
  pled_transport_decrypt(handle: number, framePtr: number, frameLen: number): number;
  pled_transport_maybe_rekey(handle: number, nowMs: bigint): number;
  pled_transport_free(handle: number): void;
}

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function kindFromByte(byte: number): DecryptedFrameKind {
  switch (byte) {
    case 0:
      return "data";
    case 1:
      return "rekey";
    case 2:
      return "close";
    case 3:
      return "paired";
    case 4:
      return "ready";
    default:
      throw new Error(`Unknown transport frame kind: ${byte}`);
  }
}

function nowMonotonicMs(): bigint {
  return BigInt(Math.floor(Date.now()));
}

class WasmRuntime {
  constructor(private readonly exports: RawWasmExports) {}

  private withBytes<T>(bytes: Uint8Array, fn: (ptr: number, len: number) => T): T {
    if (bytes.length === 0) {
      return fn(0, 0);
    }
    const ptr = this.exports.pled_alloc(bytes.length);
    if (ptr === 0) {
      throw new Error(`pled_alloc(${bytes.length}) failed`);
    }
    try {
      new Uint8Array(this.exports.memory.buffer, ptr, bytes.length).set(bytes);
      return fn(ptr, bytes.length);
    } finally {
      this.exports.pled_free(ptr, bytes.length);
    }
  }

  private withUtf8<T>(text: string, fn: (ptr: number, len: number) => T): T {
    return this.withBytes(encoder.encode(text), fn);
  }

  private readResult(): Uint8Array {
    const len = this.exports.pled_result_len();
    if (len === 0) {
      return new Uint8Array(0);
    }
    const ptr = this.exports.pled_result_ptr();
    return new Uint8Array(this.exports.memory.buffer, ptr, len).slice();
  }

  private readError(): string {
    const len = this.exports.pled_last_error_len();
    if (len === 0) {
      return "WASM call failed";
    }
    const ptr = this.exports.pled_last_error_ptr();
    return decoder.decode(new Uint8Array(this.exports.memory.buffer, ptr, len));
  }

  private assertOk(status: number): void {
    if (status !== 0) {
      throw new Error(this.readError());
    }
  }

  private assertHandle(handle: number): number {
    if (handle === 0) {
      throw new Error(this.readError());
    }
    return handle >>> 0;
  }

  protocolVersion(): number {
    return this.exports.pled_protocol_version() >>> 0;
  }

  validateRelayUrl(url: string): void {
    this.assertOk(this.withUtf8(url, (ptr, len) => this.exports.pled_validate_relay_url(ptr, len)));
  }

  validateRemoteUrl(url: string): void {
    this.assertOk(this.withUtf8(url, (ptr, len) => this.exports.pled_validate_remote_url(ptr, len)));
  }

  parsePairingCode(code: string): ParsedPairingCode {
    this.assertOk(this.withUtf8(code, (ptr, len) => this.exports.pled_parse_pairing_code(ptr, len)));
    return JSON.parse(decoder.decode(this.readResult())) as ParsedPairingCode;
  }

  generateDeviceKeypair(): GeneratedKeypair {
    this.assertOk(this.exports.pled_generate_keypair());
    return JSON.parse(decoder.decode(this.readResult())) as GeneratedKeypair;
  }

  newPairSession(
    devicePrivHex: string,
    deviceName: string,
    pairingCode: string,
    nowUnixSecs = Math.floor(Date.now() / 1000),
  ): WasmPairSession {
    const handle = this.withUtf8(devicePrivHex, (privPtr, privLen) =>
      this.withUtf8(deviceName, (namePtr, nameLen) =>
        this.withUtf8(pairingCode, (codePtr, codeLen) =>
          this.exports.pled_pair_new(
            privPtr,
            privLen,
            namePtr,
            nameLen,
            codePtr,
            codeLen,
            BigInt(Math.trunc(nowUnixSecs)),
          ),
        ),
      ),
    );
    return new WasmPairSession(this, this.assertHandle(handle));
  }

  pairFirstMessage(handle: number): Uint8Array {
    this.assertOk(this.exports.pled_pair_first_msg(handle));
    return this.readResult();
  }

  pairHandleReply(
    handle: number,
    bytes: Uint8Array,
    nowMs = nowMonotonicMs(),
  ): { msg3: Uint8Array; transport: WasmTransport } {
    const transportHandle = this.withBytes(bytes, (ptr, len) =>
      this.exports.pled_pair_handle_reply(handle, ptr, len, nowMs),
    );
    const validHandle = this.assertHandle(transportHandle);
    return { msg3: this.readResult(), transport: new WasmTransport(this, validHandle) };
  }

  pairFree(handle: number): void {
    this.exports.pled_pair_free(handle);
  }

  newResumeSession(devicePrivHex: string, hostPubHex: string, roomId: string): WasmResumeSession {
    const handle = this.withUtf8(devicePrivHex, (privPtr, privLen) =>
      this.withUtf8(hostPubHex, (hostPtr, hostLen) =>
        this.withUtf8(roomId, (roomPtr, roomLen) =>
          this.exports.pled_resume_new(privPtr, privLen, hostPtr, hostLen, roomPtr, roomLen),
        ),
      ),
    );
    return new WasmResumeSession(this, this.assertHandle(handle));
  }

  resumeFirstMessage(handle: number): Uint8Array {
    this.assertOk(this.exports.pled_resume_first_msg(handle));
    return this.readResult();
  }

  resumeHandleReply(
    handle: number,
    bytes: Uint8Array,
    nowMs = nowMonotonicMs(),
  ): { readyFrame: Uint8Array; transport: WasmTransport } {
    const transportHandle = this.withBytes(bytes, (ptr, len) =>
      this.exports.pled_resume_handle_reply(handle, ptr, len, nowMs),
    );
    const validHandle = this.assertHandle(transportHandle);
    return { readyFrame: this.readResult(), transport: new WasmTransport(this, validHandle) };
  }

  resumeFree(handle: number): void {
    this.exports.pled_resume_free(handle);
  }

  encryptStream(handle: number, bytes: Uint8Array, nowMs = nowMonotonicMs()): Uint8Array[] {
    this.assertOk(
      this.withBytes(bytes, (ptr, len) =>
        this.exports.pled_transport_encrypt(handle, ptr, len, nowMs),
      ),
    );
    const packed = this.readResult();
    const view = new DataView(packed.buffer, packed.byteOffset, packed.byteLength);
    const frames: Uint8Array[] = [];
    let offset = 0;
    while (offset < packed.byteLength) {
      if (offset + 4 > packed.byteLength) {
        throw new Error("Truncated packed frame length");
      }
      const frameLen = view.getUint32(offset, true);
      offset += 4;
      if (offset + frameLen > packed.byteLength) {
        throw new Error("Truncated packed frame payload");
      }
      frames.push(packed.slice(offset, offset + frameLen));
      offset += frameLen;
    }
    return frames;
  }

  decryptFrame(handle: number, bytes: Uint8Array): DecryptedFrame {
    this.assertOk(
      this.withBytes(bytes, (ptr, len) => this.exports.pled_transport_decrypt(handle, ptr, len)),
    );
    const tagged = this.readResult();
    if (tagged.byteLength < 1) {
      throw new Error("Empty decrypted transport message");
    }
    return {
      kind: kindFromByte(tagged[0]),
      payload: tagged.slice(1),
    };
  }

  maybeRekey(handle: number, nowMs = nowMonotonicMs()): Uint8Array | null {
    const code = this.exports.pled_transport_maybe_rekey(handle, nowMs);
    if (code < 0) {
      throw new Error(this.readError());
    }
    if (code === 0) {
      return null;
    }
    return this.readResult();
  }

  transportFree(handle: number): void {
    this.exports.pled_transport_free(handle);
  }
}

export class WasmPairSession {
  private handle: number;

  constructor(
    private readonly runtime: WasmRuntime,
    handle: number,
  ) {
    this.handle = handle;
  }

  firstMessage(): Uint8Array {
    this.ensureActive();
    return this.runtime.pairFirstMessage(this.handle);
  }

  handleHostReply(bytes: Uint8Array, nowMs?: bigint): { msg3: Uint8Array; transport: WasmTransport } {
    this.ensureActive();
    const handle = this.handle;
    this.handle = 0;
    return this.runtime.pairHandleReply(handle, bytes, nowMs);
  }

  dispose(): void {
    if (this.handle !== 0) {
      this.runtime.pairFree(this.handle);
      this.handle = 0;
    }
  }

  private ensureActive(): void {
    if (this.handle === 0) {
      throw new Error("WasmPairSession has already been consumed or disposed");
    }
  }
}

export class WasmResumeSession {
  private handle: number;

  constructor(
    private readonly runtime: WasmRuntime,
    handle: number,
  ) {
    this.handle = handle;
  }

  firstMessage(): Uint8Array {
    this.ensureActive();
    return this.runtime.resumeFirstMessage(this.handle);
  }

  handleHostReply(
    bytes: Uint8Array,
    nowMs?: bigint,
  ): { readyFrame: Uint8Array; transport: WasmTransport } {
    this.ensureActive();
    const handle = this.handle;
    this.handle = 0;
    return this.runtime.resumeHandleReply(handle, bytes, nowMs);
  }

  dispose(): void {
    if (this.handle !== 0) {
      this.runtime.resumeFree(this.handle);
      this.handle = 0;
    }
  }

  private ensureActive(): void {
    if (this.handle === 0) {
      throw new Error("WasmResumeSession has already been consumed or disposed");
    }
  }
}

export class WasmTransport {
  private handle: number;

  constructor(
    private readonly runtime: WasmRuntime,
    handle: number,
  ) {
    this.handle = handle;
  }

  encryptStream(bytes: Uint8Array, nowMs?: bigint): Uint8Array[] {
    this.ensureActive();
    return this.runtime.encryptStream(this.handle, bytes, nowMs);
  }

  decryptFrame(bytes: Uint8Array): DecryptedFrame {
    this.ensureActive();
    return this.runtime.decryptFrame(this.handle, bytes);
  }

  maybeRekey(nowMs?: bigint): Uint8Array | null {
    this.ensureActive();
    return this.runtime.maybeRekey(this.handle, nowMs);
  }

  dispose(): void {
    if (this.handle !== 0) {
      this.runtime.transportFree(this.handle);
      this.handle = 0;
    }
  }

  private ensureActive(): void {
    if (this.handle === 0) {
      throw new Error("WasmTransport has already been disposed");
    }
  }
}

export interface PledRemoteWasm {
  protocolVersion(): number;
  validateRelayUrl(url: string): void;
  validateRemoteUrl(url: string): void;
  parsePairingCode(code: string): ParsedPairingCode;
  generateDeviceKeypair(): GeneratedKeypair;
  createPairSession(
    devicePrivHex: string,
    deviceName: string,
    pairingCode: string,
    nowUnixSecs?: number,
  ): WasmPairSession;
  createResumeSession(devicePrivHex: string, hostPubHex: string, roomId: string): WasmResumeSession;
}

function createImports(getMemory: () => WebAssembly.Memory): WebAssembly.Imports {
  return {
    env: {
      pled_getrandom(ptr: number, len: number): number {
        if (len === 0) {
          return 0;
        }
        try {
          const memory = getMemory();
          const target = new Uint8Array(memory.buffer, ptr, len);
          // crypto.getRandomValues caps a single call at 65536 bytes.
          for (let offset = 0; offset < len; offset += 65536) {
            const end = Math.min(offset + 65536, len);
            globalThis.crypto.getRandomValues(target.subarray(offset, end));
          }
          return 0;
        } catch {
          return -1;
        }
      },
    },
  };
}

function wrapInstance(instance: WebAssembly.Instance): PledRemoteWasm {
  const runtime = new WasmRuntime(instance.exports as RawWasmExports);
  return {
    protocolVersion: () => runtime.protocolVersion(),
    validateRelayUrl: (url) => runtime.validateRelayUrl(url),
    validateRemoteUrl: (url) => runtime.validateRemoteUrl(url),
    parsePairingCode: (code) => runtime.parsePairingCode(code),
    generateDeviceKeypair: () => runtime.generateDeviceKeypair(),
    createPairSession: (devicePrivHex, deviceName, pairingCode, nowUnixSecs) =>
      runtime.newPairSession(devicePrivHex, deviceName, pairingCode, nowUnixSecs),
    createResumeSession: (devicePrivHex, hostPubHex, roomId) =>
      runtime.newResumeSession(devicePrivHex, hostPubHex, roomId),
  };
}

/** Instantiates the compiled WASM module from raw bytes. */
export async function initPledRemoteWasmFromBytes(bytes: BufferSource): Promise<PledRemoteWasm> {
  let memoryRef: WebAssembly.Memory | null = null;
  const imports = createImports(() => {
    if (!memoryRef) {
      throw new Error("WASM memory not initialized");
    }
    return memoryRef;
  });
  const { instance } = await WebAssembly.instantiate(bytes, imports);
  memoryRef = (instance.exports as RawWasmExports).memory;
  return wrapInstance(instance);
}

/** Fetches and instantiates `/pled_harness_remote_wasm.wasm` (or a custom URL). */
export async function initPledRemoteWasm(
  url = "/pled_harness_remote_wasm.wasm",
): Promise<PledRemoteWasm> {
  const response = await fetch(url);
  if (!response.ok) {
    throw new Error(`Failed to fetch ${url}: ${response.status} ${response.statusText}`);
  }
  const bytes = await response.arrayBuffer();
  return initPledRemoteWasmFromBytes(bytes);
}
