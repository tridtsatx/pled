// Telegram-style animated particle cloud masking for spoilered session titles.
// Port of crates/pled-harness-gui/src/widgets/spoiler.rs.

import { useEffect, useLayoutEffect, useRef, useState } from "react";

export const SPOILER_FPS = 24;
export const SPOILER_PERIOD_MS = 3200;
export const MAX_SPOILER_PARTICLES = 360;
const CELL_PX = 2.6;
const EDGE_FADE_PX = 1.5;
const MIN_SPOILER_WIDTH_PX = 52;
const MAX_SPOILER_WIDTH_PX = 184;
const SPOILER_DISSOLVE_SCATTER_PX = 3.0;
const REVEAL_DURATION_MS = 180;
const TAU = Math.PI * 2;
const FNV_OFFSET = 0xcbf29ce484222325n;
const FNV_PRIME = 0x0100000001b3n;
const GOLDEN_GAMMA = 0x9e3779b97f4a7c15n;
const MIX_1 = 0xbf58476d1ce4e5b9n;
const MIX_2 = 0x94d049bb133111ebn;
const MASK_64 = (1n << 64n) - 1n;
const SCALE_24 = 1 << 24;

export interface SpoilerParticle {
  x: number;
  y: number;
  diameter: number;
  alpha: number;
}

const encoder = new TextEncoder();

/** Deterministic FNV-1a 64-bit seed matching `spoiler.rs::spoiler_seed`. */
export function spoilerSeed(id: string): bigint {
  let hash = FNV_OFFSET;
  const bytes = encoder.encode(id);
  for (let i = 0; i < bytes.length; i += 1) {
    hash ^= BigInt(bytes[i]);
    hash = (hash * FNV_PRIME) & MASK_64;
  }
  return hash;
}

/** Approximate visual width matching `spoiler.rs::spoiler_width_px`. */
export function spoilerWidthPx(titleChars: number, seed: bigint): number {
  const chars = Math.min(26, Math.max(7, titleChars));
  const jitter = Number(seed % 13n) - 6;
  return Math.min(MAX_SPOILER_WIDTH_PX, Math.max(MIN_SPOILER_WIDTH_PX, chars * 6.8 + jitter));
}

interface RngState {
  value: bigint;
}

function splitmix64(state: RngState): bigint {
  state.value = (state.value + GOLDEN_GAMMA) & MASK_64;
  let z = state.value;
  z = ((z ^ (z >> 30n)) * MIX_1) & MASK_64;
  z = ((z ^ (z >> 27n)) * MIX_2) & MASK_64;
  return (z ^ (z >> 31n)) & MASK_64;
}

function unitF32(state: RngState): number {
  return Number(splitmix64(state) >> 40n) / SCALE_24;
}

function remEuclid1(v: number): number {
  const m = v % 1;
  return m < 0 ? m + 1 : m;
}

function tryEmitParticle(
  bx: number,
  by: number,
  diameter: number,
  life: number,
  vx: number,
  vy: number,
  dirX: number,
  dirY: number,
  peakAlpha: number,
  width: number,
  height: number,
  scatterPx: number,
  emit: (p: SpoilerParticle) => void,
): boolean {
  const r = diameter * 0.5;
  const x = bx + vx * (life - 0.5);
  const y = by + vy * (life - 0.5);
  if (x < r || x > width - r || y < r || y > height - r) return false;
  const env = Math.sin(Math.PI * life);
  const minEdge = Math.min(x - r, width - r - x, y - r, height - r - y);
  const edge = Math.min(1, Math.max(0, minEdge / EDGE_FADE_PX));
  const alpha = peakAlpha * env * edge;
  if (alpha < 0.05) return false;
  emit({
    x: x + dirX * scatterPx,
    y: y + dirY * 0.45 * scatterPx,
    diameter,
    alpha,
  });
  return true;
}

/** Deterministic particle emission matching `spoiler.rs::for_each_particle_dissolving`. */
export function forEachSpoilerParticle(
  seed: bigint,
  width: number,
  height: number,
  phase: number,
  scatterPx: number,
  emit: (p: SpoilerParticle) => void,
): void {
  if (!Number.isFinite(width) || !Number.isFinite(height) || width < 4 || height < 4) return;
  const normPhase = Number.isFinite(phase) ? remEuclid1(phase) : 0;
  const cols = Math.min(76, Math.max(1, Math.floor(width / CELL_PX)));
  const rows = Math.min(6, Math.max(1, Math.floor(height / CELL_PX)));
  const cellW = width / cols;
  const cellH = height / rows;
  let emitted = 0;

  for (let row = 0; row < rows; row += 1) {
    for (let col = 0; col < cols; col += 1) {
      if (emitted >= MAX_SPOILER_PARTICLES) return;
      const cellKey = (BigInt(row) << 16n) ^ BigInt(col);
      const rng: RngState = { value: (seed ^ ((cellKey * GOLDEN_GAMMA) & MASK_64)) & MASK_64 };
      if (unitF32(rng) < 0.15) continue;

      const dU = unitF32(rng);
      const diameter = 1.0 + 0.9 * dU * dU;
      const bx = (col + unitF32(rng)) * cellW;
      const by = (row + unitF32(rng)) * cellH;
      const freq = unitF32(rng) < 0.55 ? 2.0 : 3.0;
      const lifeOffset = unitF32(rng);
      const life = remEuclid1(normPhase * freq + lifeOffset);
      const theta = unitF32(rng) * TAU;
      const dirY = Math.sin(theta);
      const dirX = Math.cos(theta);
      const dist = 5.0 + unitF32(rng) * 9.0;
      const vx = dist * dirX;
      const vy = dist * 0.45 * dirY;
      const peak = 0.32 + unitF32(rng) * 0.63;

      if (
        tryEmitParticle(
          bx,
          by,
          diameter,
          life,
          vx,
          vy,
          dirX,
          dirY,
          peak,
          width,
          height,
          scatterPx,
          emit,
        )
      ) {
        emitted += 1;
      }

      if (emitted < MAX_SPOILER_PARTICLES && unitF32(rng) < 0.35) {
        const sDiameter = 0.85 + unitF32(rng) * 0.45;
        const sBx = (col + unitF32(rng)) * cellW;
        const sBy = (row + unitF32(rng)) * cellH;
        const sOffset = unitF32(rng);
        const sLife = remEuclid1(normPhase * 3.0 + sOffset);
        const sTheta = unitF32(rng) * TAU;
        const sDirY = Math.sin(sTheta);
        const sDirX = Math.cos(sTheta);
        const sDist = 5.0 + unitF32(rng) * 9.0;
        const sVx = sDist * sDirX;
        const sVy = sDist * 0.45 * sDirY;
        const sPeak = 0.24 + unitF32(rng) * 0.44;

        if (
          tryEmitParticle(
            sBx,
            sBy,
            sDiameter,
            sLife,
            sVx,
            sVy,
            sDirX,
            sDirY,
            sPeak,
            width,
            height,
            scatterPx,
            emit,
          )
        ) {
          emitted += 1;
        }
      }
    }
  }
}

// ---------------------------------------------------------------------------
// Shared 24fps rAF frame driver across every mounted animated spoiler
// ---------------------------------------------------------------------------

type FrameListener = (phase: number) => void;

const listeners = new Set<FrameListener>();
let rafId: number | null = null;
let lastFrameMs = 0;
let epochMs = 0;
let driverListenersBound = false;
let reducedMotionQuery: MediaQueryList | null = null;

function isReducedMotion(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  if (!reducedMotionQuery) {
    reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
  }
  return reducedMotionQuery.matches;
}

function shouldRunDriver(): boolean {
  if (listeners.size === 0) return false;
  if (typeof document !== "undefined" && document.hidden) return false;
  if (isReducedMotion()) return false;
  return true;
}

function stopDriver(): void {
  if (rafId !== null) {
    cancelAnimationFrame(rafId);
    rafId = null;
  }
}

function tickDriver(nowMs: number): void {
  rafId = null;
  if (!shouldRunDriver()) return;
  if (epochMs === 0) epochMs = nowMs;
  const minInterval = 1000 / SPOILER_FPS;
  if (nowMs - lastFrameMs >= minInterval) {
    lastFrameMs = nowMs;
    const phase = ((nowMs - epochMs) % SPOILER_PERIOD_MS) / SPOILER_PERIOD_MS;
    for (const cb of listeners) cb(phase);
  }
  rafId = requestAnimationFrame(tickDriver);
}

function handleVisibilityOrMotionChange(): void {
  if (isReducedMotion()) {
    stopDriver();
    for (const cb of listeners) cb(0);
    return;
  }
  if (typeof document !== "undefined" && document.hidden) {
    stopDriver();
    return;
  }
  if (shouldRunDriver() && rafId === null) {
    rafId = requestAnimationFrame(tickDriver);
  }
}

function ensureDriver(): void {
  if (!driverListenersBound && typeof document !== "undefined") {
    driverListenersBound = true;
    document.addEventListener("visibilitychange", handleVisibilityOrMotionChange);
    if (typeof window !== "undefined" && typeof window.matchMedia === "function") {
      if (!reducedMotionQuery) {
        reducedMotionQuery = window.matchMedia("(prefers-reduced-motion: reduce)");
      }
      reducedMotionQuery.addEventListener?.("change", handleVisibilityOrMotionChange);
    }
  }
  if (shouldRunDriver() && rafId === null) {
    rafId = requestAnimationFrame(tickDriver);
  }
}

function subscribeSpoilerFrame(cb: FrameListener): () => void {
  listeners.add(cb);
  ensureDriver();
  return () => {
    listeners.delete(cb);
    if (listeners.size === 0) stopDriver();
  };
}

function easeOutCubic(t: number): number {
  const inv = 1 - t;
  return 1 - inv * inv * inv;
}

const useIsomorphicLayoutEffect = typeof window !== "undefined" ? useLayoutEffect : useEffect;

export function SpoilerText({
  id,
  text,
  spoilered,
  cloudHeight = 14,
  fillWidth = true,
  className = "",
  interactive = false,
  revealedOverride,
}: {
  id: string;
  text: string;
  spoilered: boolean;
  cloudHeight?: number;
  fillWidth?: boolean;
  className?: string;
  /** Renders a focusable <button> when not already nested inside a button. */
  interactive?: boolean;
  /** Externally controlled reveal state (used by parent row buttons on touch/keyboard). */
  revealedOverride?: boolean;
}) {
  const containerRef = useRef<HTMLElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const textRef = useRef<HTMLSpanElement | null>(null);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const [tapped, setTapped] = useState(false);
  const [settledRevealed, setSettledRevealed] = useState(false);

  const prevIdRef = useRef(id);
  const widthRef = useRef(0);
  const colorRef = useRef("#d4d4d4");
  const lastOpacityRef = useRef("");
  const canvasSizeRef = useRef({ w: 0, h: 0 });
  const progressRef = useRef(0);
  const targetRef = useRef(0);
  const phaseRef = useRef(0);
  const dissolveRafRef = useRef<number | null>(null);
  const dissolveStartMsRef = useRef(0);
  const dissolveFromRef = useRef(0);

  const seed = spoilerSeed(id);
  const desiredWidth = spoilerWidthPx(text.length, seed);
  // Immediately treat a switched session id as hidden even before effects flush.
  const idMatches = prevIdRef.current === id;
  const revealed = idMatches && (hovered || focused || tapped || Boolean(revealedOverride));

  const drawFrame = useRef<() => void>(() => {});
  drawFrame.current = () => {
    const canvas = canvasRef.current;
    const textEl = textRef.current;
    if (!canvas || !textEl) return;

    const p = Math.min(1, Math.max(0, progressRef.current));
    const opacityStr = p.toFixed(3);
    if (lastOpacityRef.current !== opacityStr) {
      lastOpacityRef.current = opacityStr;
      textEl.style.opacity = opacityStr;
    }

    const veilOpacity = 1 - p;
    const containerW = widthRef.current;
    const width = Math.min(containerW, desiredWidth);
    if (width < 4 || cloudHeight < 4) return;

    const dpr = typeof window !== "undefined" ? Math.min(window.devicePixelRatio || 1, 3) : 1;
    const targetW = Math.max(1, Math.round(containerW * dpr));
    const targetH = Math.max(1, Math.round(cloudHeight * dpr));
    if (canvasSizeRef.current.w !== targetW || canvasSizeRef.current.h !== targetH) {
      canvasSizeRef.current = { w: targetW, h: targetH };
      canvas.width = targetW;
      canvas.height = targetH;
      canvas.style.width = `${containerW}px`;
      canvas.style.height = `${cloudHeight}px`;
    }

    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, containerW, cloudHeight);

    if (veilOpacity <= 0.005) return;

    const reduced = isReducedMotion();
    const phase = reduced ? 0 : phaseRef.current;
    const scatterPx = reduced ? 0 : p * SPOILER_DISSOLVE_SCATTER_PX;
    ctx.fillStyle = colorRef.current;

    forEachSpoilerParticle(seed, width, cloudHeight, phase, scatterPx, (pt) => {
      const alpha = pt.alpha * veilOpacity;
      if (alpha < 0.01) return;
      ctx.globalAlpha = alpha;
      ctx.beginPath();
      ctx.arc(pt.x, pt.y, pt.diameter * 0.5, 0, TAU);
      ctx.fill();
    });
    ctx.globalAlpha = 1;
  };

  // Reset reveal state and opacity whenever the session id changes or spoiler is turned off.
  useIsomorphicLayoutEffect(() => {
    const idChanged = prevIdRef.current !== id;
    prevIdRef.current = id;
    if (!spoilered || idChanged) {
      if (dissolveRafRef.current !== null) {
        cancelAnimationFrame(dissolveRafRef.current);
        dissolveRafRef.current = null;
      }
      setHovered(false);
      setFocused(false);
      setTapped(false);
      setSettledRevealed(false);
      progressRef.current = 0;
      targetRef.current = 0;
      lastOpacityRef.current = "0.000";
      if (textRef.current) textRef.current.style.opacity = "0";
      if (spoilered && idChanged) {
        drawFrame.current();
      }
    }
  }, [id, spoilered]);

  // Cache container width via ResizeObserver and resolved text color via theme/class MutationObserver.
  useIsomorphicLayoutEffect(() => {
    if (!spoilered) return;
    const el = containerRef.current;
    if (!el) return;

    const refreshMetrics = () => {
      widthRef.current = el.getBoundingClientRect().width;
      colorRef.current = getComputedStyle(el).color || "#d4d4d4";
      drawFrame.current();
    };
    const refreshColor = () => {
      colorRef.current = getComputedStyle(el).color || "#d4d4d4";
      drawFrame.current();
    };

    refreshMetrics();

    const ro =
      typeof ResizeObserver !== "undefined"
        ? new ResizeObserver((entries) => {
            const entry = entries[0];
            if (entry) {
              widthRef.current = entry.contentRect.width;
              drawFrame.current();
            }
          })
        : null;
    ro?.observe(el);

    const mo =
      typeof MutationObserver !== "undefined"
        ? new MutationObserver(() => refreshColor())
        : null;
    if (mo) {
      mo.observe(document.documentElement, {
        attributes: true,
        attributeFilter: ["data-theme", "class"],
      });
    }

    return () => {
      ro?.disconnect();
      mo?.disconnect();
    };
  }, [spoilered, id, className, cloudHeight, text]);

  // Dissolve animation between hidden (0) and revealed (1).
  useEffect(() => {
    if (!spoilered) return;
    targetRef.current = revealed ? 1 : 0;
    if (!revealed) setSettledRevealed(false);

    if (dissolveRafRef.current !== null) {
      cancelAnimationFrame(dissolveRafRef.current);
      dissolveRafRef.current = null;
    }

    if (isReducedMotion()) {
      progressRef.current = targetRef.current;
      drawFrame.current();
      setSettledRevealed(revealed);
      return;
    }

    dissolveFromRef.current = progressRef.current;
    dissolveStartMsRef.current = performance.now();

    const step = (nowMs: number) => {
      const elapsed = nowMs - dissolveStartMsRef.current;
      const t = Math.min(1, elapsed / REVEAL_DURATION_MS);
      const eased = easeOutCubic(t);
      progressRef.current =
        dissolveFromRef.current + (targetRef.current - dissolveFromRef.current) * eased;
      drawFrame.current();
      if (t < 1) {
        dissolveRafRef.current = requestAnimationFrame(step);
      } else {
        dissolveRafRef.current = null;
        if (targetRef.current >= 1) setSettledRevealed(true);
      }
    };
    dissolveRafRef.current = requestAnimationFrame(step);

    return () => {
      if (dissolveRafRef.current !== null) {
        cancelAnimationFrame(dissolveRafRef.current);
        dissolveRafRef.current = null;
      }
    };
  }, [revealed, spoilered, id]);

  // Subscribe to the shared 24fps driver only while the cloud is visible (not settled revealed).
  useEffect(() => {
    if (!spoilered || settledRevealed) return;
    const unsubscribe = subscribeSpoilerFrame((phase) => {
      phaseRef.current = phase;
      if (progressRef.current < 0.99) {
        drawFrame.current();
      }
    });
    return unsubscribe;
  }, [spoilered, settledRevealed, id]);

  if (!spoilered) {
    return <span className={className}>{text}</span>;
  }

  const content = (
    <>
      {!interactive && !revealed && <span className="sr-only">Hidden session title</span>}
      <span
        ref={textRef}
        aria-hidden={!revealed}
        className={`w-full min-w-0 opacity-0 ${className}`}
      >
        {text}
      </span>
      <canvas
        ref={canvasRef}
        aria-hidden="true"
        className="pointer-events-none absolute top-1/2 left-0 -translate-y-1/2"
      />
    </>
  );

  if (interactive) {
    return (
      <button
        type="button"
        ref={(el) => {
          containerRef.current = el;
        }}
        data-spoiler="true"
        data-revealed={revealed ? "true" : "false"}
        aria-label={revealed ? text : "Hidden session title. Hover, focus, or click to reveal."}
        onPointerEnter={(e) => {
          if (e.pointerType === "mouse") setHovered(true);
        }}
        onPointerLeave={(e) => {
          if (e.pointerType === "mouse") setHovered(false);
        }}
        onFocus={() => setFocused(true)}
        onBlur={() => setFocused(false)}
        onClick={() => setTapped((v) => !v)}
        style={fillWidth ? undefined : { minWidth: `${Math.min(desiredWidth, 64)}px` }}
        className={`relative inline-flex max-w-full min-w-0 cursor-pointer items-center overflow-hidden border-0 bg-transparent p-0 text-left align-middle ${
          fillWidth ? "flex-1" : "shrink"
        }`}
      >
        {content}
      </button>
    );
  }

  return (
    <span
      ref={(el) => {
        containerRef.current = el;
      }}
      data-spoiler="true"
      data-revealed={revealed ? "true" : "false"}
      onPointerEnter={(e) => {
        if (e.pointerType === "mouse") setHovered(true);
      }}
      onPointerLeave={(e) => {
        if (e.pointerType === "mouse") setHovered(false);
      }}
      style={fillWidth ? undefined : { minWidth: `${Math.min(desiredWidth, 64)}px` }}
      className={`relative inline-flex max-w-full min-w-0 items-center overflow-hidden align-middle ${
        fillWidth ? "flex-1" : "shrink"
      }`}
    >
      {content}
    </span>
  );
}
