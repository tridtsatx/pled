/**
 * Multi-host credential vault backed by IndexedDB + a non-extractable AES-GCM-256
 * WebCrypto key (`extractable: false`).
 *
 * Supports an explicit "Session only (ephemeral)" mode and degrades cleanly to
 * in-memory storage when IndexedDB or WebCrypto is unavailable.
 */

export interface HostMetadata {
  id: string;
  label: string;
  machineName?: string;
  deviceName: string;
  deviceId: string;
  relayUrl: string;
  hostKeyHex: string;
  roomId: string;
  createdAt: number;
  lastConnectedAt: number;
  ephemeral: boolean;
}

export function isGenericHostLabel(label: string): boolean {
  const lower = label.trim().toLowerCase();
  return lower === "default" || lower.startsWith("default-");
}

export function hostDisplayName(host: Pick<HostMetadata, "label" | "machineName">): string {
  const machine = host.machineName?.trim();
  if (machine && isGenericHostLabel(host.label)) {
    return machine;
  }
  return host.label;
}

export interface HostIdentity extends HostMetadata {
  privateKeyHex: string;
}

export interface WrappedSecret {
  iv: Uint8Array;
  ciphertext: Uint8Array;
  version: 1;
}

interface StoredHostEntry {
  meta: HostMetadata;
  secret: WrappedSecret;
}

export interface VaultStorageInfo {
  persistent: boolean;
  mode: "indexeddb-aes-gcm" | "memory-ephemeral";
  reason?: string;
}

export type RandomValuesFn = (array: Uint8Array<ArrayBuffer>) => Uint8Array<ArrayBuffer>;

export interface VaultOptions {
  dbName?: string;
  subtle?: SubtleCrypto;
  getRandomValues?: RandomValuesFn;
  indexedDB?: IDBFactory | null;
}

const DEFAULT_DB_NAME = "pled-rc-vault-v1";
const DB_VERSION = 1;
const STORE_KEYS = "keys";
const STORE_HOSTS = "hosts";
const MASTER_KEY_ID = "master-wrap-key";

const encoder = new TextEncoder();
const decoder = new TextDecoder();

function secretAad(meta: Pick<HostMetadata, "id" | "hostKeyHex" | "roomId">): Uint8Array<ArrayBuffer> {
  const bytes = encoder.encode(`pled-rc-host:v1:${meta.id}:${meta.hostKeyHex}:${meta.roomId}`);
  const out = new Uint8Array(bytes.byteLength);
  out.set(bytes);
  return out;
}

function toArrayBufferView(bytes: Uint8Array): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(bytes.byteLength);
  out.set(bytes);
  return out;
}

/**
 * Wraps a host private key hex string using AES-GCM-256 with a random 12-byte IV
 * and AAD bound to the host's id, hostKeyHex, and roomId.
 */
export async function wrapPrivateKey(
  key: CryptoKey,
  privateKeyHex: string,
  meta: Pick<HostMetadata, "id" | "hostKeyHex" | "roomId">,
  subtle: SubtleCrypto,
  getRandomValues: RandomValuesFn,
): Promise<WrappedSecret> {
  const iv = new Uint8Array(12);
  getRandomValues(iv);
  const plaintext = encoder.encode(privateKeyHex);
  const cipherBuf = await subtle.encrypt(
    { name: "AES-GCM", iv, additionalData: secretAad(meta) },
    key,
    plaintext,
  );
  return {
    iv,
    ciphertext: new Uint8Array(cipherBuf),
    version: 1,
  };
}

/**
 * Unwraps a wrapped private key hex string, rejecting tampered ciphertext or mismatched AAD.
 */
export async function unwrapPrivateKey(
  key: CryptoKey,
  wrapped: WrappedSecret,
  meta: Pick<HostMetadata, "id" | "hostKeyHex" | "roomId">,
  subtle: SubtleCrypto,
): Promise<string> {
  if (wrapped.version !== 1) {
    throw new Error(`Unsupported vault secret version: ${String(wrapped.version)}`);
  }
  const plainBuf = await subtle.decrypt(
    {
      name: "AES-GCM",
      iv: toArrayBufferView(wrapped.iv),
      additionalData: secretAad(meta),
    },
    key,
    toArrayBufferView(wrapped.ciphertext),
  );
  return decoder.decode(new Uint8Array(plainBuf));
}

/**
 * Generates a non-extractable AES-GCM-256 wrapping key.
 */
export async function generateMasterKey(subtle: SubtleCrypto): Promise<CryptoKey> {
  return subtle.generateKey({ name: "AES-GCM", length: 256 }, false, ["encrypt", "decrypt"]);
}

function idbRequest<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("IndexedDB request failed"));
  });
}

function openVaultDb(idb: IDBFactory, name: string): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = idb.open(name, DB_VERSION);
    req.onupgradeneeded = () => {
      const db = req.result;
      if (!db.objectStoreNames.contains(STORE_KEYS)) {
        db.createObjectStore(STORE_KEYS);
      }
      if (!db.objectStoreNames.contains(STORE_HOSTS)) {
        db.createObjectStore(STORE_HOSTS, { keyPath: "meta.id" });
      }
    };
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error ?? new Error("Failed to open IndexedDB vault"));
    req.onblocked = () => reject(new Error("IndexedDB vault open blocked"));
  });
}

/**
 * Safe non-secret host metadata export (never leaks the device private key).
 */
export function exportHostMetadataJson(meta: HostMetadata): string {
  return JSON.stringify(
    {
      format: "pled-rc-host-metadata",
      version: 1,
      id: meta.id,
      label: meta.label,
      deviceName: meta.deviceName,
      deviceId: meta.deviceId,
      relayUrl: meta.relayUrl,
      hostKeyHex: meta.hostKeyHex,
      roomId: meta.roomId,
      createdAt: meta.createdAt,
      lastConnectedAt: meta.lastConnectedAt,
    },
    null,
    2,
  );
}

export class HostVault {
  private readonly dbName: string;
  private readonly subtle: SubtleCrypto | null;
  private readonly getRandomValues: RandomValuesFn | null;
  private readonly idb: IDBFactory | null;

  private dbPromise: Promise<IDBDatabase> | null = null;
  private keyPromise: Promise<CryptoKey> | null = null;
  private persistenceFailedReason: string | null = null;
  private readonly ephemeralHosts = new Map<string, HostIdentity>();

  constructor(options: VaultOptions = {}) {
    this.dbName = options.dbName ?? DEFAULT_DB_NAME;
    this.subtle = options.subtle ?? globalThis.crypto?.subtle ?? null;
    this.getRandomValues =
      options.getRandomValues ??
      (globalThis.crypto?.getRandomValues
        ? (arr) => globalThis.crypto.getRandomValues(arr)
        : null);
    this.idb =
      options.indexedDB !== undefined
        ? options.indexedDB
        : (globalThis.indexedDB ?? null);
  }

  storageInfo(): VaultStorageInfo {
    if (!this.idb) {
      return {
        persistent: false,
        mode: "memory-ephemeral",
        reason: "IndexedDB is unavailable in this browser context.",
      };
    }
    if (!this.subtle || !this.getRandomValues) {
      return {
        persistent: false,
        mode: "memory-ephemeral",
        reason: "WebCrypto AES-GCM is unavailable (requires HTTPS or localhost).",
      };
    }
    if (this.persistenceFailedReason) {
      return {
        persistent: false,
        mode: "memory-ephemeral",
        reason: this.persistenceFailedReason,
      };
    }
    return { persistent: true, mode: "indexeddb-aes-gcm" };
  }

  private async ensureDbAndKey(): Promise<{
    db: IDBDatabase;
    key: CryptoKey;
    subtle: SubtleCrypto;
    getRandomValues: RandomValuesFn;
  } | null> {
    if (!this.idb || !this.subtle || !this.getRandomValues || this.persistenceFailedReason) {
      return null;
    }
    try {
      if (!this.dbPromise) {
        this.dbPromise = openVaultDb(this.idb, this.dbName);
      }
      const db = await this.dbPromise;

      if (!this.keyPromise) {
        this.keyPromise = (async () => {
          const readTx = db.transaction(STORE_KEYS, "readonly");
          const existing = (await idbRequest(
            readTx.objectStore(STORE_KEYS).get(MASTER_KEY_ID),
          )) as CryptoKey | undefined;
          if (existing) {
            return existing;
          }
          const created = await generateMasterKey(this.subtle!);
          const writeTx = db.transaction(STORE_KEYS, "readwrite");
          await idbRequest(writeTx.objectStore(STORE_KEYS).put(created, MASTER_KEY_ID));
          return created;
        })();
      }
      const key = await this.keyPromise;
      return { db, key, subtle: this.subtle, getRandomValues: this.getRandomValues };
    } catch (err) {
      this.persistenceFailedReason =
        err instanceof Error ? err.message : "Failed to initialize encrypted IndexedDB vault.";
      this.dbPromise = null;
      this.keyPromise = null;
      return null;
    }
  }

  async listHosts(): Promise<HostMetadata[]> {
    const out: HostMetadata[] = [];
    for (const host of this.ephemeralHosts.values()) {
      out.push(stripSecret(host));
    }
    const ctx = await this.ensureDbAndKey();
    if (ctx) {
      const tx = ctx.db.transaction(STORE_HOSTS, "readonly");
      const entries = (await idbRequest(
        tx.objectStore(STORE_HOSTS).getAll(),
      )) as StoredHostEntry[];
      for (const entry of entries) {
        if (!this.ephemeralHosts.has(entry.meta.id)) {
          out.push({ ...entry.meta, ephemeral: false });
        }
      }
    }
    return out.sort((a, b) => b.lastConnectedAt - a.lastConnectedAt);
  }

  async saveHost(identity: HostIdentity): Promise<HostMetadata> {
    if (identity.ephemeral) {
      this.ephemeralHosts.set(identity.id, { ...identity, ephemeral: true });
      return stripSecret({ ...identity, ephemeral: true });
    }

    const ctx = await this.ensureDbAndKey();
    if (!ctx) {
      const ephemeralCopy: HostIdentity = { ...identity, ephemeral: true };
      this.ephemeralHosts.set(ephemeralCopy.id, ephemeralCopy);
      return stripSecret(ephemeralCopy);
    }

    const meta: HostMetadata = stripSecret({ ...identity, ephemeral: false });
    const secret = await wrapPrivateKey(
      ctx.key,
      identity.privateKeyHex,
      meta,
      ctx.subtle,
      ctx.getRandomValues,
    );
    const entry: StoredHostEntry = { meta, secret };
    const tx = ctx.db.transaction(STORE_HOSTS, "readwrite");
    await idbRequest(tx.objectStore(STORE_HOSTS).put(entry));
    return meta;
  }

  async loadHostIdentity(hostId: string): Promise<HostIdentity | null> {
    const mem = this.ephemeralHosts.get(hostId);
    if (mem) return { ...mem };

    const ctx = await this.ensureDbAndKey();
    if (!ctx) return null;

    const tx = ctx.db.transaction(STORE_HOSTS, "readonly");
    const entry = (await idbRequest(
      tx.objectStore(STORE_HOSTS).get(hostId),
    )) as StoredHostEntry | undefined;
    if (!entry) return null;

    const privateKeyHex = await unwrapPrivateKey(ctx.key, entry.secret, entry.meta, ctx.subtle);
    return {
      ...entry.meta,
      ephemeral: false,
      privateKeyHex,
    };
  }

  async removeHost(hostId: string): Promise<void> {
    this.ephemeralHosts.delete(hostId);
    const ctx = await this.ensureDbAndKey();
    if (!ctx) return;
    const tx = ctx.db.transaction(STORE_HOSTS, "readwrite");
    await idbRequest(tx.objectStore(STORE_HOSTS).delete(hostId));
  }

  async renameHost(hostId: string, label: string): Promise<void> {
    const trimmed = label.trim();
    if (!trimmed) return;
    const mem = this.ephemeralHosts.get(hostId);
    if (mem) {
      this.ephemeralHosts.set(hostId, { ...mem, label: trimmed });
      return;
    }
    const ctx = await this.ensureDbAndKey();
    if (!ctx) return;
    const tx = ctx.db.transaction(STORE_HOSTS, "readwrite");
    const store = tx.objectStore(STORE_HOSTS);
    const entry = (await idbRequest(store.get(hostId))) as StoredHostEntry | undefined;
    if (!entry) return;
    await idbRequest(store.put({ ...entry, meta: { ...entry.meta, label: trimmed } }));
  }

  async touchHost(hostId: string, ts = Date.now()): Promise<void> {
    const mem = this.ephemeralHosts.get(hostId);
    if (mem) {
      this.ephemeralHosts.set(hostId, { ...mem, lastConnectedAt: ts });
      return;
    }
    const ctx = await this.ensureDbAndKey();
    if (!ctx) return;
    const tx = ctx.db.transaction(STORE_HOSTS, "readwrite");
    const store = tx.objectStore(STORE_HOSTS);
    const entry = (await idbRequest(store.get(hostId))) as StoredHostEntry | undefined;
    if (!entry) return;
    await idbRequest(store.put({ ...entry, meta: { ...entry.meta, lastConnectedAt: ts } }));
  }

  async updateHostMachineName(hostId: string, machineName: string): Promise<void> {
    const cleaned = machineName.trim().slice(0, 128);
    if (!cleaned) return;
    const mem = this.ephemeralHosts.get(hostId);
    if (mem) {
      this.ephemeralHosts.set(hostId, { ...mem, machineName: cleaned });
      return;
    }
    const ctx = await this.ensureDbAndKey();
    if (!ctx) return;
    const tx = ctx.db.transaction(STORE_HOSTS, "readwrite");
    const store = tx.objectStore(STORE_HOSTS);
    const entry = (await idbRequest(store.get(hostId))) as StoredHostEntry | undefined;
    if (!entry) return;
    if (entry.meta.machineName === cleaned) return;
    await idbRequest(store.put({ ...entry, meta: { ...entry.meta, machineName: cleaned } }));
  }

  close(): void {
    if (this.dbPromise) {
      void this.dbPromise.then((db) => db.close()).catch(() => {});
      this.dbPromise = null;
    }
    this.keyPromise = null;
  }
}

function stripSecret(identity: HostIdentity): HostMetadata {
  const { privateKeyHex: _omit, ...meta } = identity;
  return meta;
}
