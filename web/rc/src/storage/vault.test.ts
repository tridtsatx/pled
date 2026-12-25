import { webcrypto } from "node:crypto";
import { describe, expect, it } from "vitest";
import {
  exportHostMetadataJson,
  generateMasterKey,
  HostVault,
  unwrapPrivateKey,
  wrapPrivateKey,
  type HostIdentity,
} from "./vault";

const subtle = webcrypto.subtle as unknown as SubtleCrypto;
const getRandomValues = (arr: Uint8Array<ArrayBuffer>): Uint8Array<ArrayBuffer> =>
  webcrypto.getRandomValues(arr);

const sampleMeta = {
  id: "host_1",
  hostKeyHex: "aa".repeat(32),
  roomId: "bb".repeat(16),
};

describe("vault WebCrypto wrapping", () => {
  it("generates a non-extractable AES-GCM-256 key and round-trips wrapped private keys", async () => {
    const key = await generateMasterKey(subtle);
    expect(key.extractable).toBe(false);
    expect(key.algorithm.name).toBe("AES-GCM");

    const privHex = "cc".repeat(32);
    const wrapped = await wrapPrivateKey(key, privHex, sampleMeta, subtle, getRandomValues);
    expect(wrapped.iv.byteLength).toBe(12);
    expect(wrapped.ciphertext.byteLength).toBeGreaterThan(privHex.length);

    const unwrapped = await unwrapPrivateKey(key, wrapped, sampleMeta, subtle);
    expect(unwrapped).toBe(privHex);
  });

  it("rejects tampered ciphertext and mismatched AAD metadata", async () => {
    const key = await generateMasterKey(subtle);
    const wrapped = await wrapPrivateKey(key, "dd".repeat(32), sampleMeta, subtle, getRandomValues);

    await expect(
      unwrapPrivateKey(key, wrapped, { ...sampleMeta, roomId: "ee".repeat(16) }, subtle),
    ).rejects.toThrow();

    const tampered = new Uint8Array(wrapped.ciphertext);
    tampered[0] ^= 0xff;
    await expect(
      unwrapPrivateKey(key, { ...wrapped, ciphertext: tampered }, sampleMeta, subtle),
    ).rejects.toThrow();
  });

  it("falls back cleanly to in-memory ephemeral store when IndexedDB is unavailable", async () => {
    const vault = new HostVault({ indexedDB: null, subtle, getRandomValues });
    expect(vault.storageInfo().persistent).toBe(false);
    expect(vault.storageInfo().mode).toBe("memory-ephemeral");

    const identity: HostIdentity = {
      id: "host_ephemeral",
      label: "Local Host",
      deviceName: "Pled Web",
      deviceId: "dev_123",
      relayUrl: "wss://relay.pled.sh/ws",
      hostKeyHex: "11".repeat(32),
      roomId: "22".repeat(16),
      privateKeyHex: "33".repeat(32),
      createdAt: 1000,
      lastConnectedAt: 1000,
      ephemeral: false,
    };

    const saved = await vault.saveHost(identity);
    expect(saved.ephemeral).toBe(true);
    expect(await vault.listHosts()).toHaveLength(1);
    expect((await vault.loadHostIdentity(identity.id))?.privateKeyHex).toBe(identity.privateKeyHex);

    const exported = exportHostMetadataJson(saved);
    expect(exported).not.toContain(identity.privateKeyHex);
    expect(exported).toContain(identity.roomId);

    await vault.removeHost(identity.id);
    expect(await vault.listHosts()).toHaveLength(0);
    expect(await vault.loadHostIdentity(identity.id)).toBeNull();
  });
});
