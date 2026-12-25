import type { ParsedPairingCode } from "../wasm/pledRemoteWasm";

export const PAIR_CODE_PREFIX = "pled://pair/1/";
export const REMOTE_RELAY_URL_MAX_CHARS = 256;
export const KEY_LEN = 32;
export const TCP_BROWSER_UNSUPPORTED_MSG =
  "Direct localhost TCP is only supported in the native Pled mobile/desktop app — use a wss:// relay code in the browser.";

const PAIR_HASH_KEY = "pair";

export type UrlValidationResult =
  | { ok: true }
  | { ok: false; reason: string; isTcp?: boolean };

/**
 * Extracts a `pled://pair/1/...` code from pasted text (message, terminal output, trailing period).
 * Mirrors `pled_harness_remote_client::code_in`.
 */
export function extractCodeFromText(text: string): string {
  const trimmed = text.trim();
  const lower = trimmed.toLowerCase();
  const idx = lower.indexOf(PAIR_CODE_PREFIX);
  if (idx === -1) return trimmed;
  const tail = trimmed.slice(idx + PAIR_CODE_PREFIX.length);
  const token = tail.split(/\s+/)[0] ?? "";
  const cleaned = token.replace(/[^A-Za-z0-9_-]+$/, "");
  return `${PAIR_CODE_PREFIX}${cleaned}`;
}

/**
 * Reads a pairing code strictly from the URL hash fragment (`#pair=pled://pair/1/...`).
 * Never inspects query parameters so pairing secrets are not sent to servers or logged in Referer.
 */
export function extractPairHashFragment(hash: string): string | null {
  if (!hash || !hash.startsWith("#")) return null;
  const raw = hash.slice(1);
  for (const part of raw.split("&")) {
    const eq = part.indexOf("=");
    if (eq === -1) continue;
    const key = part.slice(0, eq);
    if (key !== PAIR_HASH_KEY) continue;
    const encodedVal = part.slice(eq + 1);
    if (!encodedVal) return null;
    try {
      const decoded = decodeURIComponent(encodedVal);
      const code = extractCodeFromText(decoded);
      if (code.toLowerCase().startsWith(PAIR_CODE_PREFIX)) {
        return code;
      }
      return null;
    } catch {
      return null;
    }
  }
  return null;
}

/**
 * Extracts `#pair=...` from `window.location.hash` and immediately strips the fragment
 * via `history.replaceState` before returning the code for explicit user confirmation.
 */
export function consumePairDeepLink(
  win: {
    location: Pick<Location, "hash" | "pathname" | "search">;
    history: Pick<History, "replaceState">;
  } = window,
): string | null {
  const code = extractPairHashFragment(win.location.hash);
  if (code !== null) {
    win.history.replaceState(null, "", `${win.location.pathname}${win.location.search}`);
  }
  return code;
}

function validPort(port: string): boolean {
  if (!/^[0-9]+$/.test(port)) return false;
  const num = Number(port);
  return Number.isInteger(num) && num >= 1 && num <= 65535;
}

function validDnsOrIpv4Host(host: string): boolean {
  if (!host || host.startsWith(".") || host.endsWith(".") || host.includes("..")) {
    return false;
  }
  return /^[A-Za-z0-9.-]+$/.test(host);
}

/**
 * Browser-side validation matching `pled_harness_remote_proto::validate_relay_url`
 * with a clear error message when given a `tcp://` local endpoint.
 */
export function validateBrowserRelayUrl(url: string): UrlValidationResult {
  if (!url) {
    return { ok: false, reason: "Relay URL is empty." };
  }
  if (url.length > REMOTE_RELAY_URL_MAX_CHARS) {
    return {
      ok: false,
      reason: `Relay URL is longer than ${REMOTE_RELAY_URL_MAX_CHARS} characters.`,
    };
  }
  if (/[\s\u0000-\u001f\u007f]/.test(url)) {
    return { ok: false, reason: "Relay URL must not contain whitespace or control characters." };
  }
  if (url.includes("\\")) {
    return { ok: false, reason: "Relay URL must not contain backslashes." };
  }
  if (url.startsWith("tcp://")) {
    return { ok: false, reason: TCP_BROWSER_UNSUPPORTED_MSG, isTcp: true };
  }

  let secure = false;
  let rest = "";
  if (url.startsWith("wss://")) {
    secure = true;
    rest = url.slice("wss://".length);
  } else if (url.startsWith("ws://")) {
    secure = false;
    rest = url.slice("ws://".length);
  } else {
    return { ok: false, reason: "Relay URL must start with wss:// (or loopback ws://)." };
  }

  if (/[?#@]/.test(rest)) {
    return { ok: false, reason: "Relay URL takes no query, fragment, or credentials." };
  }

  const slashIdx = rest.indexOf("/");
  const authority = slashIdx === -1 ? rest : rest.slice(0, slashIdx);
  let host = "";
  let isIpv6 = false;

  if (authority.startsWith("[")) {
    const closeIdx = authority.indexOf("]");
    if (closeIdx === -1) {
      return { ok: false, reason: "Relay URL has an unclosed IPv6 bracket." };
    }
    host = authority.slice(1, closeIdx);
    const tail = authority.slice(closeIdx + 1);
    if (tail.startsWith(":")) {
      if (!validPort(tail.slice(1))) {
        return { ok: false, reason: "Relay URL has an invalid port." };
      }
    } else if (tail.length > 0) {
      return { ok: false, reason: "Relay URL has an invalid IPv6 authority." };
    }
    if (!/^[0-9a-fA-F:]+$/.test(host) || !host.includes(":")) {
      return { ok: false, reason: "Relay URL has an invalid IPv6 host." };
    }
    isIpv6 = true;
  } else {
    if (authority.includes("[") || authority.includes("]")) {
      return { ok: false, reason: "Relay URL has malformed brackets." };
    }
    const colonIdx = authority.lastIndexOf(":");
    if (colonIdx !== -1) {
      const port = authority.slice(colonIdx + 1);
      if (!validPort(port)) {
        return { ok: false, reason: "Relay URL has an invalid port." };
      }
      host = authority.slice(0, colonIdx);
    } else {
      host = authority;
    }
    if (host.includes(":")) {
      return { ok: false, reason: "Relay URL has an unbracketed IPv6 host." };
    }
  }

  if (!host) {
    return { ok: false, reason: "Relay URL has no host." };
  }
  if (!isIpv6 && !validDnsOrIpv4Host(host)) {
    return { ok: false, reason: "Relay URL has an invalid host." };
  }
  if (!secure) {
    const loopback = isIpv6 ? host === "::1" : host === "localhost" || host === "127.0.0.1";
    if (!loopback) {
      return { ok: false, reason: "ws:// is allowed for loopback only; use wss://." };
    }
  }
  return { ok: true };
}

/**
 * Formats a hex key or room ID as grouped 4-char chunks for easy visual verification.
 */
export function formatFingerprint(hex: string, groups = 4): string {
  const clean = hex.toLowerCase().replace(/[^0-9a-f]/g, "");
  const out: string[] = [];
  for (let i = 0; i < clean.length && out.length < groups; i += 4) {
    out.push(clean.slice(i, i + 4));
  }
  return out.join(" ");
}

/**
 * Builds the relay WebSocket endpoint URL for a device role.
 * Mirrors `pled_harness_remote::relay_wire::endpoint`.
 */
export function buildRelayEndpoint(relayUrl: string, roomId: string): string {
  return `${relayUrl.replace(/\?+$/, "")}?room=${roomId.toLowerCase()}&role=device`;
}

/**
 * Helper to display a concise host name derived from a relay URL.
 */
export function relayHostLabel(relayUrl: string): string {
  try {
    return new URL(relayUrl).host;
  } catch {
    return relayUrl;
  }
}

/**
 * Base64url decoder without padding, matching `pled-harness-remote-proto::keys::from_b64`.
 */
export function fromBase64Url(input: string): Uint8Array {
  if (!/^[A-Za-z0-9_-]*$/.test(input)) {
    throw new Error("Invalid base64url character in pairing code");
  }
  const padLen = (4 - (input.length % 4)) % 4;
  const b64 = input.replace(/-/g, "+").replace(/_/g, "/") + "=".repeat(padLen);
  const bin = atob(b64);
  const bytes = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) {
    bytes[i] = bin.charCodeAt(i);
  }
  return bytes;
}

/**
 * Base64url encoder without padding, useful for constructing test pairing codes.
 */
export function toBase64Url(bytes: Uint8Array): string {
  let bin = "";
  for (let i = 0; i < bytes.length; i++) {
    bin += String.fromCharCode(bytes[i]);
  }
  return btoa(bin).replace(/\+/g, "-").replace(/\//g, "_").replace(/=+$/, "");
}

function bytesToHex(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i].toString(16).padStart(2, "0");
  }
  return out;
}

/**
 * Lightweight pre-validation of a pairing code before passing it to WASM.
 * Returns decoded fields (without roomId, which WASM derives via BLAKE2s) so
 * `tcp://` codes can surface a clear browser-specific error immediately.
 */
export function inspectPairingCodeFormat(code: string): {
  hostKeyHex: string;
  pskHex: string;
  expiresAt: number;
  relayUrl: string;
} {
  const cleaned = extractCodeFromText(code);
  if (!cleaned.startsWith(PAIR_CODE_PREFIX)) {
    throw new Error("Not a Pled Harness pairing code (expected pled://pair/1/...).");
  }
  const raw = fromBase64Url(cleaned.slice(PAIR_CODE_PREFIX.length));
  const fixed = KEY_LEN * 2 + 8;
  if (raw.length <= fixed) {
    throw new Error("Pairing code is too short or truncated.");
  }
  const hostKey = raw.slice(0, KEY_LEN);
  const secret = raw.slice(KEY_LEN, KEY_LEN * 2);
  const view = new DataView(raw.buffer, raw.byteOffset + KEY_LEN * 2, 8);
  const expiresBig = view.getBigInt64(0, false);
  const relayUrl = new TextDecoder("utf-8", { fatal: true }).decode(raw.slice(fixed));
  return {
    hostKeyHex: bytesToHex(hostKey),
    pskHex: bytesToHex(secret),
    expiresAt: Number(expiresBig),
    relayUrl,
  };
}

/**
 * Parses and browser-validates a pairing code using the real WASM module.
 * Checks `tcp://` first to give browsers an explicit, actionable explanation.
 */
export function parsePairingCodeForBrowser(
  code: string,
  parseWithWasm: (code: string) => ParsedPairingCode,
): ParsedPairingCode {
  const cleaned = extractCodeFromText(code);
  const preview = inspectPairingCodeFormat(cleaned);
  const urlCheck = validateBrowserRelayUrl(preview.relayUrl);
  if (!urlCheck.ok) {
    throw new Error(urlCheck.reason);
  }
  return parseWithWasm(cleaned);
}
