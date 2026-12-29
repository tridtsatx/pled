import { useEffect, useRef, useState } from "react";
import {
  Camera,
  Check,
  DownloadSimple,
  Image as ImageIcon,
  Lock,
  Plus,
  ShieldCheck,
  Trash,
  WarningCircle,
  X,
} from "@phosphor-icons/react";
import { parsePairingCode, type ConnectionState } from "../net/noiseClient";
import { formatFingerprint, relayHostLabel } from "../security/pairing";
import {
  exportHostMetadataJson,
  hostDisplayName,
  type HostMetadata,
  type VaultStorageInfo,
} from "../storage/vault";
import type { ParsedPairingCode } from "../wasm/pledRemoteWasm";

interface BarcodeDetectorLike {
  detect(source: ImageBitmapSource): Promise<Array<{ rawValue?: string }>>;
}

interface BarcodeDetectorConstructor {
  new (options?: { formats?: string[] }): BarcodeDetectorLike;
}

function getBarcodeDetector(): BarcodeDetectorConstructor | null {
  const ctor = (globalThis as { BarcodeDetector?: BarcodeDetectorConstructor }).BarcodeDetector;
  return typeof ctor === "function" ? ctor : null;
}

export function HostModal({
  open,
  onClose,
  hosts,
  vaultInfo,
  activeHostId,
  connectionState,
  hostError,
  initialPairingCode,
  onClearInitialCode,
  onConnectHost,
  onPairHost,
  onRemoveHost,
}: {
  open: boolean;
  onClose: () => void;
  hosts: HostMetadata[];
  vaultInfo: VaultStorageInfo;
  activeHostId: string | null;
  connectionState: ConnectionState;
  hostError: string | null;
  initialPairingCode: string | null;
  onClearInitialCode: () => void;
  onConnectHost: (hostId: string) => void;
  onPairHost: (opts: {
    code: string;
    deviceName: string;
    label?: string;
    ephemeral: boolean;
  }) => Promise<void>;
  onRemoveHost: (hostId: string) => void;
}) {
  const [rawCode, setRawCode] = useState("");
  const [deviceName, setDeviceName] = useState(() => {
    const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
    if (/Mobile|Android|iPhone/i.test(ua)) return "Pled Web Mobile";
    return "Pled Web";
  });
  const [label, setLabel] = useState("");
  const [ephemeral, setEphemeral] = useState(!vaultInfo.persistent);
  const [preview, setPreview] = useState<{ code: string; parsed: ParsedPairingCode } | null>(null);
  const [pairError, setPairError] = useState<string | null>(null);
  const [pairingBusy, setPairingBusy] = useState(false);

  const [scanning, setScanning] = useState(false);
  const [scanMessage, setScanMessage] = useState<string | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const streamRef = useRef<MediaStream | null>(null);
  const qrFileRef = useRef<HTMLInputElement | null>(null);

  const stopCamera = () => {
    if (streamRef.current) {
      for (const track of streamRef.current.getTracks()) track.stop();
      streamRef.current = null;
    }
    setScanning(false);
  };

  useEffect(() => {
    return () => stopCamera();
  }, []);

  // When a `#pair=` deep link arrives, parse it and ALWAYS pause at the fingerprint confirmation step.
  useEffect(() => {
    if (!open || !initialPairingCode) return;
    setRawCode(initialPairingCode);
    setPairError(null);
    void parsePairingCode(initialPairingCode)
      .then((parsed) => {
        setPreview({ code: initialPairingCode, parsed });
        setLabel(relayHostLabel(parsed.relayUrl));
      })
      .catch((err) => {
        setPairError(err instanceof Error ? err.message : String(err));
      });
  }, [initialPairingCode, open]);

  if (!open) return null;

  const inspectCode = async (code: string) => {
    setPairError(null);
    try {
      const parsed = await parsePairingCode(code);
      setPreview({ code: code.trim(), parsed });
      setLabel((prev) => prev || relayHostLabel(parsed.relayUrl));
    } catch (err) {
      setPairError(err instanceof Error ? err.message : String(err));
      setPreview(null);
    }
  };

  const startCameraScan = async () => {
    setScanMessage(null);
    const Detector = getBarcodeDetector();
    if (!Detector) {
      setScanMessage(
        "Native camera QR decoding is not supported in this browser. Paste the pled://pair/1/… code instead.",
      );
      return;
    }
    if (!navigator.mediaDevices?.getUserMedia) {
      setScanMessage("Camera access is unavailable (requires HTTPS or localhost).");
      return;
    }
    try {
      const stream = await navigator.mediaDevices.getUserMedia({
        video: { facingMode: "environment" },
      });
      streamRef.current = stream;
      setScanning(true);
      const video = videoRef.current;
      if (video) {
        video.srcObject = stream;
        await video.play();
      }
      const detector = new Detector({ formats: ["qr_code"] });
      const tick = async () => {
        if (!streamRef.current || !videoRef.current) return;
        try {
          const results = await detector.detect(videoRef.current);
          const hit = results.find((r) => r.rawValue?.toLowerCase().includes("pled://pair/1/"));
          if (hit?.rawValue) {
            stopCamera();
            setRawCode(hit.rawValue);
            await inspectCode(hit.rawValue);
            return;
          }
        } catch {
          // continue scanning
        }
        if (streamRef.current) {
          requestAnimationFrame(() => void tick());
        }
      };
      requestAnimationFrame(() => void tick());
    } catch (err) {
      stopCamera();
      setScanMessage(err instanceof Error ? err.message : "Could not open camera.");
    }
  };

  const decodeQrFromImage = async (file: File) => {
    setScanMessage(null);
    const Detector = getBarcodeDetector();
    if (!Detector) {
      setScanMessage("QR image decoding requires BarcodeDetector support; paste the code manually.");
      return;
    }
    try {
      const bitmap = await createImageBitmap(file);
      const detector = new Detector({ formats: ["qr_code"] });
      const results = await detector.detect(bitmap);
      bitmap.close();
      const hit = results.find((r) => r.rawValue?.toLowerCase().includes("pled://pair/1/"));
      if (hit?.rawValue) {
        setRawCode(hit.rawValue);
        await inspectCode(hit.rawValue);
      } else {
        setScanMessage("No Pled pairing QR code found in that image.");
      }
    } catch (err) {
      setScanMessage(err instanceof Error ? err.message : "Failed to decode QR image.");
    }
  };

  const downloadExport = (host: HostMetadata) => {
    const blob = new Blob([exportHostMetadataJson(host)], { type: "application/json" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `pled-host-${host.roomId.slice(0, 8)}.json`;
    a.click();
    URL.revokeObjectURL(url);
  };

  const confirmPair = async () => {
    if (!preview) return;
    setPairingBusy(true);
    setPairError(null);
    try {
      await onPairHost({
        code: preview.code,
        deviceName,
        label: label.trim() || undefined,
        ephemeral,
      });
      setPreview(null);
      setRawCode("");
      setLabel("");
      onClearInitialCode();
    } catch (err) {
      setPairError(err instanceof Error ? err.message : String(err));
    } finally {
      setPairingBusy(false);
    }
  };

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-[var(--scrim)] p-4">
      <div className="flex max-h-[90dvh] w-full max-w-xl flex-col overflow-hidden rounded-lg border border-line2 bg-raised shadow-[var(--shadow-modal)]">
        <div className="flex items-center justify-between border-b border-line px-4 py-3">
          <div>
            <h2 className="m-0 text-[14px] font-semibold text-strong">Hosts &amp; Pairing</h2>
            <p className="mt-0.5 font-mono text-[11px] text-dim">
              {vaultInfo.persistent
                ? "Encrypted vault: IndexedDB + non-extractable AES-GCM-256"
                : `Ephemeral memory vault: ${vaultInfo.reason ?? "session only"}`}
            </p>
          </div>
          <button
            type="button"
            onClick={() => {
              stopCamera();
              onClose();
            }}
            className="flex h-7 w-7 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong"
            aria-label="Close hosts dialog"
          >
            <X size={15} />
          </button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto p-4">
          {hostError && (
            <div className="flex items-start gap-2 rounded-md border border-danger/40 bg-danger-soft px-3 py-2 text-[12px] text-danger">
              <WarningCircle size={15} className="mt-0.5 shrink-0" />
              <span className="min-w-0 flex-1 break-words">{hostError}</span>
            </div>
          )}

          {hosts.length > 0 && (
            <section>
              <h3 className="mb-2 text-[11px] font-medium text-dim">
                Saved hosts
              </h3>
              <div className="space-y-1.5">
                {hosts.map((h) => {
                  const isActive = h.id === activeHostId;
                  const dot =
                    isActive && connectionState === "connected"
                      ? "bg-ok"
                      : isActive && (connectionState === "connecting" || connectionState === "reconnecting")
                        ? "bg-warn animate-pulse-dot"
                        : "bg-line2";
                  return (
                    <div
                      key={h.id}
                      className={`flex items-center gap-2.5 rounded-md border px-3 py-2 ${
                        isActive ? "border-accent-line bg-sel" : "border-line bg-surface"
                      }`}
                    >
                      <span className={`h-2 w-2 shrink-0 rounded-full ${dot}`} />
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center gap-2">
                          <span className="truncate text-[13px] font-medium text-strong">
                            {hostDisplayName(h)}
                          </span>
                          {h.machineName && h.machineName !== hostDisplayName(h) && (
                            <span className="truncate font-mono text-[10.5px] text-faint">
                              {h.machineName}
                            </span>
                          )}
                          {h.ephemeral && (
                            <span className="rounded-sm border border-warn/35 bg-warn-soft px-1.5 font-mono text-[10px] text-warn">
                              ephemeral
                            </span>
                          )}
                        </div>
                        <div className="truncate font-mono text-[11px] text-dim">
                          {relayHostLabel(h.relayUrl)} · {formatFingerprint(h.roomId, 3)}
                        </div>
                      </div>
                      <button
                        type="button"
                        onClick={() => {
                          onConnectHost(h.id);
                          onClose();
                        }}
                        className="tap h-7 shrink-0 rounded-md border border-line2 bg-transparent px-2.5 text-[11.5px] text-fg hover:border-faint hover:bg-hover hover:text-strong"
                      >
                        {isActive && connectionState === "connected" ? "Active" : "Connect"}
                      </button>
                      <button
                        type="button"
                        title="Export non-secret host metadata JSON"
                        aria-label={`Export metadata for ${hostDisplayName(h)}`}
                        onClick={() => downloadExport(h)}
                        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong"
                      >
                        <DownloadSimple size={14} />
                      </button>
                      <button
                        type="button"
                        title="Remove host"
                        aria-label={`Remove ${hostDisplayName(h)}`}
                        onClick={() => onRemoveHost(h.id)}
                        className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-dim hover:bg-danger-soft hover:text-danger"
                      >
                        <Trash size={14} />
                      </button>
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          <section className="rounded-md border border-line bg-surface p-3.5">
            <div className="mb-2.5 flex items-center gap-2">
              <Plus size={14} className="text-dim" />
              <h3 className="m-0 text-[13px] font-semibold text-strong">
                {preview ? "Verify host fingerprint" : "Pair a new host"}
              </h3>
            </div>

            {preview ? (
              <div className="space-y-3">
                <div className="rounded-md border border-accent-line bg-surface2 p-3">
                  <div className="mb-2 flex items-center gap-1.5 text-[12px] font-semibold text-strong">
                    <ShieldCheck size={15} className="text-ok" />
                    <span>Confirm this matches your host daemon before pairing</span>
                  </div>
                  <dl className="m-0 grid grid-cols-[96px_1fr] gap-y-1.5 font-mono text-[11.5px]">
                    <dt className="text-dim">Room ID</dt>
                    <dd className="m-0 break-all text-strong">
                      {formatFingerprint(preview.parsed.roomId, 8)}
                    </dd>
                    <dt className="text-dim">Host key</dt>
                    <dd className="m-0 break-all text-cyan">
                      {formatFingerprint(preview.parsed.hostKeyHex, 4)}…
                    </dd>
                    <dt className="text-dim">Relay URL</dt>
                    <dd className="m-0 break-all text-fg">{preview.parsed.relayUrl}</dd>
                    <dt className="text-dim">Expires</dt>
                    <dd className="m-0 text-fg">
                      {new Date(preview.parsed.expiresAt * 1000).toLocaleTimeString()}
                    </dd>
                  </dl>
                </div>

                <div className="grid gap-2 sm:grid-cols-2">
                  <label className="block text-[11.5px] text-dim">
                    Host label
                    <input
                      type="text"
                      value={label}
                      onChange={(e) => setLabel(e.target.value)}
                      className="mt-1 h-7 w-full rounded-sm border border-line2 bg-surface2 px-2 text-[12px] text-strong"
                    />
                  </label>
                  <label className="block text-[11.5px] text-dim">
                    Device name
                    <input
                      type="text"
                      maxLength={48}
                      value={deviceName}
                      onChange={(e) => setDeviceName(e.target.value)}
                      className="mt-1 h-7 w-full rounded-sm border border-line2 bg-surface2 px-2 text-[12px] text-strong"
                    />
                  </label>
                </div>

                <label className="flex cursor-pointer items-center gap-2 text-[12px] text-fg">
                  <input
                    type="checkbox"
                    checked={ephemeral || !vaultInfo.persistent}
                    disabled={!vaultInfo.persistent}
                    onChange={(e) => setEphemeral(e.target.checked)}
                  />
                  <span>Session only (ephemeral: do not save key in IndexedDB)</span>
                </label>

                {pairError && (
                  <p className="m-0 rounded-sm border border-danger/40 bg-danger-soft px-2.5 py-1.5 break-words text-[12px] text-danger">
                    {pairError}
                  </p>
                )}

                <div className="flex justify-end gap-2">
                  <button
                    type="button"
                    disabled={pairingBusy}
                    onClick={() => {
                      setPreview(null);
                      onClearInitialCode();
                    }}
                    className="h-7 rounded-md border border-line2 px-3 text-[12px] text-fg hover:bg-hover"
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    disabled={pairingBusy}
                    onClick={() => void confirmPair()}
                    className="tap inline-flex h-7 items-center gap-1.5 rounded-md bg-accent px-3 text-[12px] font-semibold text-accent-ink hover:bg-strong disabled:opacity-50"
                  >
                    <Check size={14} />
                    <span>{pairingBusy ? "Pairing…" : "Confirm & Pair"}</span>
                  </button>
                </div>
              </div>
            ) : (
              <div className="space-y-3">
                <label className="block text-[11.5px] text-dim">
                  Pairing code
                  <textarea
                    rows={3}
                    value={rawCode}
                    onChange={(e) => setRawCode(e.target.value)}
                    placeholder="Paste pled://pair/1/… code from `pled remote pair`"
                    className="mt-1 w-full rounded-sm border border-line2 bg-surface2 p-2 font-mono text-[12px] text-strong placeholder:text-faint"
                  />
                </label>

                {scanning && (
                  <div className="relative overflow-hidden rounded-md border border-line2 bg-side">
                    <video ref={videoRef} playsInline muted className="h-48 w-full object-cover" />
                    <button
                      type="button"
                      onClick={stopCamera}
                      className="absolute top-2 right-2 h-6 rounded-sm border border-line2 bg-raised px-2 text-[11px] text-strong"
                    >
                      Stop camera
                    </button>
                  </div>
                )}

                {scanMessage && (
                  <p className="m-0 break-words text-[11.5px] text-warn">{scanMessage}</p>
                )}

                {pairError && (
                  <p className="m-0 rounded-sm border border-danger/40 bg-danger-soft px-2.5 py-1.5 break-words text-[12px] text-danger">
                    {pairError}
                  </p>
                )}

                <div className="flex flex-wrap items-center gap-2">
                  <button
                    type="button"
                    onClick={() => void startCameraScan()}
                    className="tap inline-flex h-7 items-center gap-1.5 rounded-md border border-line2 bg-transparent px-2.5 text-[12px] text-fg hover:border-faint hover:bg-hover hover:text-strong"
                  >
                    <Camera size={14} />
                    <span>Scan QR</span>
                  </button>
                  <input
                    ref={qrFileRef}
                    type="file"
                    accept="image/*"
                    className="hidden"
                    onChange={(e) => {
                      const file = e.target.files?.[0];
                      if (file) void decodeQrFromImage(file);
                      e.target.value = "";
                    }}
                  />
                  <button
                    type="button"
                    onClick={() => qrFileRef.current?.click()}
                    className="tap inline-flex h-7 items-center gap-1.5 rounded-md border border-line2 bg-transparent px-2.5 text-[12px] text-fg hover:border-faint hover:bg-hover hover:text-strong"
                  >
                    <ImageIcon size={14} />
                    <span>QR image</span>
                  </button>
                  <button
                    type="button"
                    disabled={!rawCode.trim()}
                    onClick={() => void inspectCode(rawCode)}
                    className="tap ml-auto inline-flex h-7 items-center gap-1.5 rounded-md bg-accent px-3 text-[12px] font-semibold text-accent-ink hover:bg-strong disabled:opacity-40"
                  >
                    <Lock size={13} />
                    <span>Inspect code</span>
                  </button>
                </div>
              </div>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
