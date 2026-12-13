/** Cell colors: ink, a dimmer ink for the far limbs, and the blanket greens of the Pled mark. */
const PALETTE: Record<string, string> = {
  "#": "var(--strong)",
  d: "#7c7c7c",
  a: "var(--sage)",
  b: "var(--leaf)",
  c: "var(--wool)",
};

/**
 * A tiny pixel animation drawn in code, in the same cells as the Pled mark: a list of
 * frames, each a list of rows of palette letters ([`PALETTE`]); anything else is empty.
 * Every frame is in the markup and CSS shows one at a time (`.sprite-frame`, keyframes
 * `sprite-N` in index.css): no script, and reduced motion keeps the first frame.
 */
export function PixelSprite({ frames, fps, size = 128, label }: { frames: string[][]; fps: number; size?: number; label: string }) {
  const n = frames.length;
  const step = 1 / fps;
  const w = Math.max(...frames.flatMap((f) => f.map((r) => r.length)));
  const h = Math.max(...frames.map((f) => f.length));
  return (
    <svg viewBox={`0 0 ${w} ${h}`} width={size} height={(size * h) / w} shapeRendering="crispEdges" role="img" aria-label={label}>
      {frames.map((rows, k) => (
        <g
          key={k}
          className="sprite-frame"
          style={{
            animationName: `sprite-${n}`,
            animationDuration: `${(n * step).toFixed(3)}s`,
            // Frame k shows during [k, k+1) steps of each cycle.
            animationDelay: `${(-((n - k) % n) * step).toFixed(3)}s`,
          }}
        >
          {Object.entries(runPaths(rows)).map(([ch, d]) => (
            <path key={ch} d={d} fill={PALETTE[ch]} />
          ))}
        </g>
      ))}
    </svg>
  );
}

/**
 * One `d` per palette letter: each horizontal run of a letter becomes one rectangle, so a
 * frame is a handful of paths instead of a node per cell.
 */
export function runPaths(rows: string[]): Record<string, string> {
  const out: Record<string, string> = {};
  rows.forEach((row, y) => {
    let x = 0;
    while (x < row.length) {
      const ch = row[x];
      let end = x + 1;
      while (end < row.length && row[end] === ch) end++;
      if (PALETTE[ch]) out[ch] = `${out[ch] ?? ""}M${x} ${y}h${end - x}v1h-${end - x}z`;
      x = end;
    }
  });
  return out;
}

/** A coin of half-width `rx` cells (an edge when 0), 16x12. */
function coin(rx: number): string[] {
  const rows: string[] = [];
  const ry = 5;
  for (let y = 0; y < 12; y++) {
    let row = "";
    for (let x = 0; x < 16; x++) {
      const dx = x + 0.5 - 8;
      const dy = y + 0.5 - 6;
      const r = rx === 0 ? 0.6 : rx;
      const d = (dx * dx) / (r * r) + (dy * dy) / (ry * ry);
      const inner = rx > 1.5 ? (dx * dx) / ((r - 1.2) * (r - 1.2)) + (dy * dy) / ((ry - 1.2) * (ry - 1.2)) : 2;
      row += d <= 1 ? (inner <= 1 ? "a" : "#") : "_";
    }
    rows.push(row);
  }
  return rows;
}

/** Free: a coin spinning on its axis. */
export const COIN = [coin(5), coin(3.5), coin(1.5), coin(0), coin(1.5), coin(3.5)];

/** A grid of `w`×`h` empty cells to paint on. */
const blank = (w: number, h: number) => Array.from({ length: h }, () => Array<string>(w).fill("_"));
const rows = (g: string[][]) => g.map((r) => r.join(""));
function stamp(g: string[][], art: string[], ox: number, oy: number, ink = "#") {
  art.forEach((row, y) =>
    [...row].forEach((ch, x) => {
      if (ch !== "_" && g[oy + y]?.[ox + x] !== undefined) g[oy + y][ox + x] = ch === "#" ? ink : ch;
    }),
  );
}

/** The key: a 2-cell ring, a 2-cell shaft and 2-cell teeth, so no part looks heavier. */
function keyBase(): string[][] {
  const g = blank(26, 13);
  for (let y = 0; y < 13; y++)
    for (let x = 0; x < 11; x++) {
      const d = Math.hypot(x + 0.5 - 5, y + 0.5 - 6.5);
      if (d >= 2.6 && d <= 4.6) g[y][x] = "#";
    }
  for (let x = 9; x < 24; x++) g[6][x] = g[7][x] = "#";
  for (const [x0, h] of [
    [15, 3],
    [18, 4],
    [21, 3],
  ])
    for (const x of [x0, x0 + 1]) for (let y = 8; y < 8 + h - 1; y++) g[y][x] = "#";
  return g;
}
/** Your keys: a key with a glint running down its shaft. */
export const KEY = [10, 12, 14, 16, 18, 20, 22, 99].map((gx) => {
  const g = keyBase();
  if (gx < 24) g[6][gx] = "a";
  return rows(g);
});

const MOON = ["__###_", "_##___", "##____", "##____", "_##___", "__###_"];
const Z_SMALL = ["####", "__#_", "_#__", "####"];
const Z_MID = ["#####", "___#_", "__#__", "_#___", "#####"];
const Z_BIG = ["######", "____#_", "___#__", "__#___", "_#____", "######"];
/** Idle: z, z, Z rise one by one from a sleeping moon, then fade the same way. */
export const SLEEP = [[], [0], [0, 1], [0, 1, 2], [1, 2], [2], []].map((shown) => {
  const g = blank(24, 18);
  stamp(g, MOON, 1, 11);
  if (shown.includes(0)) stamp(g, Z_SMALL, 8, 9);
  if (shown.includes(1)) stamp(g, Z_MID, 12, 4);
  if (shown.includes(2)) stamp(g, Z_BIG, 17, 0, "a");
  return rows(g);
});

/** A line of cells from (x0, y0) to (x1, y1) (Bresenham). */
function line(g: string[][], x0: number, y0: number, x1: number, y1: number, ink: string) {
  let [x, y] = [Math.round(x0), Math.round(y0)];
  const [tx, ty] = [Math.round(x1), Math.round(y1)];
  const dx = Math.abs(tx - x);
  const dy = -Math.abs(ty - y);
  const sx = x < tx ? 1 : -1;
  const sy = y < ty ? 1 : -1;
  let err = dx + dy;
  for (;;) {
    if (g[y]?.[x] !== undefined) g[y][x] = ink;
    if (x === tx && y === ty) break;
    const e2 = 2 * err;
    if (e2 >= dy) {
      err += dy;
      x += sx;
    }
    if (e2 <= dx) {
      err += dx;
      y += sy;
    }
  }
}
const rad = (deg: number) => (deg * Math.PI) / 180;
/** End of a segment of `len` cells at `deg` from straight down (positive = forward). */
const reach = (x: number, y: number, len: number, deg: number): [number, number] => [x + len * Math.sin(rad(deg)), y + len * Math.cos(rad(deg))];

type Limb = [upper: number, lower: number];
/** One running pose: thigh/shin and upper-arm/forearm angles for the near and far side, and a bob. */
type Pose = { nearLeg: Limb; farLeg: Limb; nearArm: Limb; farArm: Limb; bob: number };
const STRIDE_A: Pose = { nearLeg: [45, 15], farLeg: [-40, -95], nearArm: [-60, -20], farArm: [65, 160], bob: 0 };
const PASS_A: Pose = { nearLeg: [0, -25], farLeg: [30, -60], nearArm: [-15, 30], farArm: [20, -30], bob: -1 };
const swap = (p: Pose): Pose => ({ nearLeg: p.farLeg, farLeg: p.nearLeg, nearArm: p.farArm, farArm: p.nearArm, bob: p.bob });

/** Light: a runner leaning into a stride, a Pled scarf flying behind. */
export const RUNNER = [STRIDE_A, PASS_A, swap(STRIDE_A), swap(PASS_A)].map((pose, frame) => {
  const g = blank(28, 26);
  const b = pose.bob;
  const hip: [number, number] = [12, 14 + b];
  const neck: [number, number] = [15, 7 + b];
  const shoulder: [number, number] = [14.5, 8 + b];
  // Far limbs first, in the dimmer ink, so the near ones paint over them.
  for (const [limbs, ink] of [
    [[pose.farLeg, pose.farArm], "d"],
    [[pose.nearLeg, pose.nearArm], "#"],
  ] as const) {
    const [leg, arm] = limbs;
    // Two cells thick, so the figure reads at small sizes instead of as a stick man.
    const thick = (ax: number, ay: number, bx: number, by: number) => {
      line(g, ax, ay, bx, by, ink);
      line(g, ax + 1, ay, bx + 1, by, ink);
    };
    const knee = reach(...hip, 5, leg[0]);
    thick(...hip, ...knee);
    thick(...knee, ...reach(...knee, 5, leg[1]));
    const elbow = reach(...shoulder, 3.5, arm[0]);
    thick(...shoulder, ...elbow);
    thick(...elbow, ...reach(...elbow, 3, arm[1]));
    if (ink === "d") {
      // Torso and head between the far and the near side.
      for (let dx = 0; dx < 3; dx++) line(g, hip[0] + dx, hip[1], neck[0] + dx, neck[1], "#");
      stamp(g, ["####", "####", "####", "####"], 15, 2 + b);
    }
  }
  // The scarf: from the neck straight back, nearly level, a two-cell ribbon in the blanket
  // colors whose flutter grows toward the free end.
  const plaid = ["b", "a", "c", "a", "b", "c"];
  const pts: [number, number][] = [];
  for (let i = 0; i <= 8; i++) {
    const wave = Math.sin(frame * (Math.PI / 2) - i * 0.9) * (0.15 + i * 0.13);
    pts.push([15 - i * 1.2, 6.6 + b + i * 0.12 + wave]);
  }
  for (let i = 0; i < pts.length - 1; i++) {
    const [[x0, y0], [x1, y1]] = [pts[i], pts[i + 1]];
    line(g, x0, y0, x1, y1, plaid[i % 6]);
    if (i < 6) line(g, x0, y0 + 1, x1, y1 + 1, plaid[(i + 1) % 6]);
  }
  // Speed lines, drifting back.
  const off = frame % 2;
  stamp(g, ["aaaa"], 0 + off, 15 + b);
  stamp(g, ["aaa"], 2 - off, 19 + b);
  return rows(g);
});
