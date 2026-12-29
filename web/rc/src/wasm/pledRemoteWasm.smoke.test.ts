import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { PROTOCOL_VERSION } from "../protocol/types";
import {
  PAIR_CODE_PREFIX,
  parsePairingCodeForBrowser,
  TCP_BROWSER_UNSUPPORTED_MSG,
  toBase64Url,
} from "../security/pairing";
import { initPledRemoteWasmFromBytes } from "./pledRemoteWasm";

function makeCode(relayUrl: string, hostPubHex: string): string {
  const relayBytes = new TextEncoder().encode(relayUrl);
  const raw = new Uint8Array(32 + 32 + 8 + relayBytes.length);
  for (let i = 0; i < 32; i++) {
    raw[i] = parseInt(hostPubHex.slice(i * 2, i * 2 + 2), 16);
  }
  raw.fill(0x55, 32, 64);
  const futureSecs = Math.floor(Date.now() / 1000) + 600;
  new DataView(raw.buffer).setBigInt64(64, BigInt(futureSecs), false);
  raw.set(relayBytes, 72);
  return `${PAIR_CODE_PREFIX}${toBase64Url(raw)}`;
}

describe("pled_harness_remote_wasm smoke test", () => {
  it("loads the real WASM binary and runs keygen, validation, pairing and resume session init", async () => {
    const wasmPath = resolve(process.cwd(), "public/pled_harness_remote_wasm.wasm");
    const bytes = readFileSync(wasmPath);
    const wasm = await initPledRemoteWasmFromBytes(bytes);

    expect(wasm.protocolVersion()).toBe(PROTOCOL_VERSION);

    const hostKp = wasm.generateDeviceKeypair();
    const deviceKp = wasm.generateDeviceKeypair();
    expect(hostKp.publicKeyHex).toHaveLength(64);
    expect(deviceKp.privateKeyHex).toHaveLength(64);
    expect(deviceKp.deviceId.length).toBeGreaterThan(0);

    wasm.validateRelayUrl("wss://relay.pled.sh/ws");
    wasm.validateRemoteUrl("tcp://127.0.0.1:9999");

    const wssCode = makeCode("wss://relay.pled.sh/ws", hostKp.publicKeyHex);
    const parsed = parsePairingCodeForBrowser(wssCode, (c) => wasm.parsePairingCode(c));
    expect(parsed.relayUrl).toBe("wss://relay.pled.sh/ws");
    expect(parsed.hostKeyHex).toBe(hostKp.publicKeyHex);
    expect(parsed.roomId).toHaveLength(32);

    const tcpCode = makeCode("tcp://127.0.0.1:9999", hostKp.publicKeyHex);
    expect(() => parsePairingCodeForBrowser(tcpCode, (c) => wasm.parsePairingCode(c))).toThrow(
      TCP_BROWSER_UNSUPPORTED_MSG,
    );

    const pair = wasm.createPairSession(deviceKp.privateKeyHex, "Vitest Web", wssCode);
    const pairMsg1 = pair.firstMessage();
    expect(pairMsg1[0]).toBe(1); // Mode::Pair
    pair.dispose();

    const resume = wasm.createResumeSession(
      deviceKp.privateKeyHex,
      hostKp.publicKeyHex,
      parsed.roomId,
    );
    const resumeMsg1 = resume.firstMessage();
    expect(resumeMsg1[0]).toBe(2); // Mode::Resume
    resume.dispose();
  });
});
