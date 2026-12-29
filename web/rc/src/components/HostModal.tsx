import { useEffect, useRef, useState } from "react";
import {
  AlertTriangleIcon,
  CameraIcon,
  CheckIcon,
  DownloadIcon,
  ImageIcon,
  LockIcon,
  PlusIcon,
  ShieldIcon,
  TrashIcon,
  XIcon,
} from "./PledIcons";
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

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: globalThis.KeyboardEvent) => {
      if (e.key === "Escape" && !e.defaultPrevented) {
        e.preventDefault();
        e.stopImmediatePropagation();
        stopCamera();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, onClose]);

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
    <div
      className="fixed inset-0 z-50 flex items-end justify-center bg-[var(--scrim)] sm:items-center sm:p-4"
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          stopCamera();
          onClose();
        }
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="host-modal-title"
        className="flex max-h-[92dvh] w-full max-w-xl flex-col overflow-hidden rounded-t-lg border border-line2 bg-raised pb-[env(safe-area-inset-bottom)] shadow-[var(--shadow-modal)] sm:max-h-[90dvh] sm:rounded-lg sm:pb-0"
      >
        <div className="flex items-center justify-between gap-2 border-b border-line px-4 py-3">
          <div className="min-w-0">
            <h2 id="host-modal-title" className="m-0 text-[14px] font-semibold text-strong">Hosts &amp; Pairing</h2>
            <p className="mt-0.5 break-words font-mono text-[11px] text-dim">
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
            className="tap flex h-10 w-10 shrink-0 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong sm:h-7 sm:w-7"
            aria-label="Close hosts dialog"
          >
            <XIcon size={16} />
          </button>
        </div>

        <div className="flex-1 space-y-5 overflow-y-auto p-4">
          {hostError && (
            <div className="flex items-start gap-2 rounded-md border border-danger/40 bg-danger-soft px-3 py-2 text-[12px] text-danger">
              <AlertTriangleIcon size={15} className="mt-0.5 shrink-0" />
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
                      className={`flex flex-wrap items-center gap-2 rounded-md border px-3 py-2 sm:flex-nowrap sm:gap-2.5 ${
                        isActive ? "border-accent-line bg-sel" : "border-line bg-surface"
                      }`}
                    >
                      <span className={`h-2 w-2 shrink-0 rounded-full ${dot}`} />
                      <div className="min-w-0 flex-1 basis-[180px]">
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
                            <span className="shrink-0 rounded-sm border border-warn/35 bg-warn-soft px-1.5 font-mono text-[10px] text-warn">
                              ephemeral
                            </span>
                          )}
                        </div>
                        <div className="truncate font-mono text-[11px] text-dim">
                          {relayHostLabel(h.relayUrl)} · {formatFingerprint(h.roomId, 3)}
                        </div>
                      </div>
                      <div className="ml-auto flex shrink-0 items-center gap-1">
                        <button
                          type="button"
                          onClick={() => {
                            onConnectHost(h.id);
                            onClose();
                          }}
                          className="tap h-10 shrink-0 rounded-md border border-line2 bg-transparent px-3 text-[12px] text-fg hover:border-faint hover:bg-hover hover:text-strong sm:h-7 sm:px-2.5 sm:text-[11.5px]"
                        >
                          {isActive && connectionState === "connected" ? "Active" : "Connect"}
                        </button>
                        <button
                          type="button"
                          title="Export non-secret host metadata JSON"
                          aria-label={`Export metadata for ${hostDisplayName(h)}`}
                          onClick={() => downloadExport(h)}
                          className="tap flex h-10 w-10 shrink-0 items-center justify-center rounded-md text-dim hover:bg-hover hover:text-strong sm:h-7 sm:w-7"
                        >
                          <DownloadIcon size={15} />
                        </button>
                        <button
                          type="button"
                          title="Remove host"
                          aria-label={`Remove ${hostDisplayName(h)}`}
                          onClick={() => onRemoveHost(h.id)}
                          className="tap flex h-10 w-10 shrink-0 items-center justify-center rounded-md text-dim hover:bg-danger-soft hover:text-danger sm:h-7 sm:w-7"
                        >
                          <TrashIcon size={15} />
                        </button>
                      </div>
                    </div>
                  );
                })}
              </div>
            </section>
          )}

          <section className="rounded-md border border-line bg-surface p-3.5">
            <div className="mb-2.5 flex items-center gap-2">
              <PlusIcon size={14} className="text-dim" />
              <h3 className="m-0 text-[13px] font-semibold text-strong">
                {preview ? "Verify host fingerprint" : "Pair a new host"}
              </h3>
            </div>

            {preview ? (
              <div className="space-y-3">
                <div className="rounded-md border border-accent-line bg-surface2 p-3">
                  <div className="mb-2 flex items-center gap-1.5 text-[12px] font-semibold text-strong">
                    <ShieldIcon size={15} className="text-ok" />
                    <span>Confirm this matches your host daemon before pairing</span>
                  </div>
                  <dl className="m-0 grid grid-cols-1 gap-y-1 font-mono text-[11.5px] sm:grid-cols-[96px_1fr] sm:gap-y-1.5">
                    <dt className="text-dim">Room ID</dt>
                    <dd className="m-0 break-all text-strong">
                      {formatFingerprint(preview.parsed.roomId, 8)}
                    </dd>
                    <dt className="mt-1 text-dim sm:mt-0">Host key</dt>
                    <dd className="m-0 break-all text-cyan">
                      {formatFingerprint(preview.parsed.hostKeyHex, 4)}…
                    </dd>
                    <dt className="mt-1 text-dim sm:mt-0">Relay URL</dt>
                    <dd className="m-0 break-all text-fg">{preview.parsed.relayUrl}</dd>
                    <dt className="mt-1 text-dim sm:mt-0">Expires</dt>
                    <dd className="m-0 text-fg">
                      {new Date(preview.parsed.expiresAt * 1000).toLocaleTimeString()}
                    </dd>
                  </dl>
                </div>

                <div className="grid gap-2.5 sm:grid-cols-2 sm:gap-2">
                  <label className="block text-[12px] text-dim sm:text-[11.5px]">
                    Host label
                    <input
                      type="text"
                      value={label}
                      onChange={(e) => setLabel(e.target.value)}
                      className="mt-1 h-11 w-full rounded-sm border border-line2 bg-surface2 px-2.5 text-[16px] text-strong sm:h-8 sm:px-2 sm:text-[13px]"
                    />
                  </label>
                  <label className="block text-[12px] text-dim sm:text-[11.5px]">
                    Device name
                    <input
                      type="text"
                      maxLength={48}
                      value={deviceName}
                      onChange={(e) => setDeviceName(e.target.value)}
                      className="mt-1 h-11 w-full rounded-sm border border-line2 bg-surface2 px-2.5 text-[16px] text-strong sm:h-8 sm:px-2 sm:text-[13px]"
                    />
                  </label>
                </div>

                <label className="flex min-h-[44px] cursor-pointer items-center gap-2.5 text-[12.5px] text-fg sm:min-h-0 sm:gap-2 sm:text-[12px]">
                  <input
                    type="checkbox"
                    className="h-4 w-4 shrink-0"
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

                <div className="flex flex-wrap justify-end gap-2">
                  <button
                    type="button"
                    disabled={pairingBusy}
                    onClick={() => {
                      setPreview(null);
                      onClearInitialCode();
                    }}
                    className="tap h-11 rounded-md border border-line2 px-4 text-[13px] text-fg hover:bg-hover sm:h-7 sm:px-3 sm:text-[12px]"
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    disabled={pairingBusy}
                    onClick={() => void confirmPair()}
                    className="tap inline-flex h-11 flex-1 items-center justify-center gap-1.5 rounded-md bg-accent px-4 text-[13px] font-semibold text-accent-ink hover:bg-strong disabled:opacity-50 sm:h-7 sm:flex-none sm:px-3 sm:text-[12px]"
                  >
                    <CheckIcon size={15} />
                    <span>{pairingBusy ? "Pairing…" : "Confirm & Pair"}</span>
                  </button>
                </div>
              </div>
            ) : (
              <div className="space-y-3">
                <label className="block text-[12px] text-dim sm:text-[11.5px]">
                  Pairing code
                  <textarea
                    rows={3}
                    value={rawCode}
                    onChange={(e) => setRawCode(e.target.value)}
                    placeholder="Paste pled://pair/1/… code from `pled remote pair`"
                    className="mt-1 min-h-[88px] w-full rounded-sm border border-line2 bg-surface2 p-2.5 font-mono text-[16px] text-strong placeholder:text-faint sm:p-2 sm:text-[13px]"
                  />
                </label>

                {scanning && (
                  <div className="relative overflow-hidden rounded-md border border-line2 bg-side">
                    <video ref={videoRef} playsInline muted className="h-48 w-full object-cover" />
                    <button
                      type="button"
                      onClick={stopCamera}
                      className="tap absolute top-2 right-2 h-10 rounded-sm border border-line2 bg-raised px-3 text-[12px] text-strong sm:h-6 sm:px-2 sm:text-[11px]"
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
                    className="tap inline-flex h-10 flex-1 items-center justify-center gap-1.5 rounded-md border border-line2 bg-transparent px-3 text-[12.5px] text-fg hover:border-faint hover:bg-hover hover:text-strong sm:h-7 sm:flex-none sm:px-2.5 sm:text-[12px]"
                  >
                    <CameraIcon size={15} />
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
                    className="tap inline-flex h-10 flex-1 items-center justify-center gap-1.5 rounded-md border border-line2 bg-transparent px-3 text-[12.5px] text-fg hover:border-faint hover:bg-hover hover:text-strong sm:h-7 sm:flex-none sm:px-2.5 sm:text-[12px]"
                  >
                    <ImageIcon size={15} />
                    <span>QR image</span>
                  </button>
                  <button
                    type="button"
                    disabled={!rawCode.trim()}
                    onClick={() => void inspectCode(rawCode)}
                    className="tap inline-flex h-11 w-full items-center justify-center gap-1.5 rounded-md bg-accent px-4 text-[13px] font-semibold text-accent-ink hover:bg-strong disabled:opacity-40 sm:ml-auto sm:h-7 sm:w-auto sm:px-3 sm:text-[12px]"
                  >
                    <LockIcon size={14} />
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
