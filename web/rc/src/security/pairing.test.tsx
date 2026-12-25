import { describe, expect, it, vi } from "vitest";
import {
  buildRelayEndpoint,
  consumePairDeepLink,
  extractCodeFromText,
  extractPairHashFragment,
  inspectPairingCodeFormat,
  PAIR_CODE_PREFIX,
  parsePairingCodeForBrowser,
  TCP_BROWSER_UNSUPPORTED_MSG,
  toBase64Url,
  validateBrowserRelayUrl,
} from "./pairing";
import { sanitizeHref } from "./url";

function makePairingCode(relayUrl: string, expiresAt = Math.floor(Date.now() / 1000) + 600): string {
  const relayBytes = new TextEncoder().encode(relayUrl);
  const raw = new Uint8Array(32 + 32 + 8 + relayBytes.length);
  raw.fill(0x11, 0, 32);
  raw.fill(0x22, 32, 64);
  new DataView(raw.buffer).setBigInt64(64, BigInt(expiresAt), false);
  raw.set(relayBytes, 72);
  return `${PAIR_CODE_PREFIX}${toBase64Url(raw)}`;
}

describe("pairing deep link handling", () => {
  it("extracts pairing code strictly from hash fragment #pair=", () => {
    const code = makePairingCode("wss://relay.example.com/ws");
    const hash = `#pair=${encodeURIComponent(code)}`;
    expect(extractPairHashFragment(hash)).toBe(code);
  });

  it("ignores non-pair hash params and malformed values", () => {
    expect(extractPairHashFragment("")).toBeNull();
    expect(extractPairHashFragment("#other=abc")).toBeNull();
    expect(extractPairHashFragment("#pair=https://evil.example")).toBeNull();
    expect(extractPairHashFragment("#pair=%E0%A4%A")).toBeNull();
  });

  it("immediately strips #pair= fragment via history.replaceState", () => {
    const code = makePairingCode("wss://relay.example.com/ws");
    const replaceState = vi.fn();
    const fakeWin = {
      location: {
        pathname: "/app",
        search: "?keep=1",
        hash: `#pair=${encodeURIComponent(code)}`,
      },
      history: { replaceState },
    };

    const result = consumePairDeepLink(fakeWin);
    expect(result).toBe(code);
    expect(replaceState).toHaveBeenCalledTimes(1);
    expect(replaceState).toHaveBeenCalledWith(null, "", "/app?keep=1");
  });

  it("never reads pairing codes from query params", () => {
    const code = makePairingCode("wss://relay.example.com/ws");
    const replaceState = vi.fn();
    const fakeWin = {
      location: {
        pathname: "/",
        search: `?pair=${encodeURIComponent(code)}`,
        hash: "",
      },
      history: { replaceState },
    };

    expect(consumePairDeepLink(fakeWin)).toBeNull();
    expect(replaceState).not.toHaveBeenCalled();
  });

  it("extracts pairing code pasted inside surrounding text", () => {
    const code = makePairingCode("wss://relay.example.com/ws");
    expect(extractCodeFromText(`Run this: ${code.toUpperCase().slice(0, 14)}${code.slice(14)}.`)).toBe(code);
  });
});

describe("browser relay URL validation", () => {
  it("accepts wss:// and loopback ws:// URLs", () => {
    expect(validateBrowserRelayUrl("wss://relay.pled.sh/ws")).toEqual({ ok: true });
    expect(validateBrowserRelayUrl("ws://127.0.0.1:8080/ws")).toEqual({ ok: true });
    expect(validateBrowserRelayUrl("ws://localhost:9000")).toEqual({ ok: true });
    expect(validateBrowserRelayUrl("ws://[::1]:8080/ws")).toEqual({ ok: true });
  });

  it("rejects tcp:// with a clear browser-specific message", () => {
    const res = validateBrowserRelayUrl("tcp://127.0.0.1:9999");
    expect(res.ok).toBe(false);
    if (!res.ok) {
      expect(res.isTcp).toBe(true);
      expect(res.reason).toBe(TCP_BROWSER_UNSUPPORTED_MSG);
    }

    const tcpCode = makePairingCode("tcp://127.0.0.1:9999");
    expect(() =>
      parsePairingCodeForBrowser(tcpCode, () => {
        throw new Error("should not reach wasm");
      }),
    ).toThrow(TCP_BROWSER_UNSUPPORTED_MSG);
  });

  it("rejects insecure non-loopback ws://, queries, fragments, credentials, and bad schemes", () => {
    expect(validateBrowserRelayUrl("ws://relay.example.com/ws").ok).toBe(false);
    expect(validateBrowserRelayUrl("wss://relay.example.com/ws?x=1").ok).toBe(false);
    expect(validateBrowserRelayUrl("wss://relay.example.com/ws#frag").ok).toBe(false);
    expect(validateBrowserRelayUrl("wss://user:pass@relay.example.com/ws").ok).toBe(false);
    expect(validateBrowserRelayUrl("https://relay.example.com/ws").ok).toBe(false);
    expect(validateBrowserRelayUrl("wss://relay.example.com\\bad").ok).toBe(false);
  });

  it("decodes pairing code layout and builds room WebSocket endpoint", () => {
    const code = makePairingCode("wss://relay.pled.sh/ws", 1_900_000_000);
    const info = inspectPairingCodeFormat(code);
    expect(info.hostKeyHex).toBe("11".repeat(32));
    expect(info.pskHex).toBe("22".repeat(32));
    expect(info.expiresAt).toBe(1_900_000_000);
    expect(info.relayUrl).toBe("wss://relay.pled.sh/ws");
    expect(buildRelayEndpoint("wss://relay.pled.sh/ws", "ABCDEF")).toBe(
      "wss://relay.pled.sh/ws?room=abcdef&role=device",
    );
  });
});

describe("sanitizeHref", () => {
  it("allows only http, https, and mailto", () => {
    expect(sanitizeHref("https://pled.sh/docs")).toBe("https://pled.sh/docs");
    expect(sanitizeHref("http://localhost:8000/")).toBe("http://localhost:8000/");
    expect(sanitizeHref("mailto:hi@pled.sh")).toBe("mailto:hi@pled.sh");
  });

  it("rejects javascript:, data:, vbscript:, and obfuscated schemes", () => {
    expect(sanitizeHref("javascript:alert(1)")).toBeNull();
    expect(sanitizeHref("JaVaScRiPt:alert(1)")).toBeNull();
    expect(sanitizeHref("java\tscript:alert(1)")).toBeNull();
    expect(sanitizeHref("data:text/html,<script>alert(1)</script>")).toBeNull();
    expect(sanitizeHref("vbscript:msgbox(1)")).toBeNull();
    expect(sanitizeHref("file:///etc/passwd")).toBeNull();
    expect(sanitizeHref("//evil.example/x")).toBeNull();
  });
});
