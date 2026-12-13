// The Pled mark ("Pixel" from the Pled icon set): a "P" woven like a blanket, with a fringe.
// Rectangles in the 256-unit artwork space; later layers paint over earlier ones.
type Rect = [x: number, y: number, w: number, h: number];
const LAYERS: { color: string; rects: Rect[]; holes?: Rect[] }[] = [
  {
    color: "var(--leaf)",
    rects: [
      [64, 56, 96, 16],
      [64, 72, 120, 64],
      [64, 136, 104, 16],
      [64, 152, 40, 48],
      [64, 200, 8, 8],
      [80, 200, 8, 16],
      [96, 200, 8, 8],
    ],
    holes: [[104, 88, 40, 32]],
  },
  {
    color: "var(--sage)",
    rects: [
      [64, 56, 40, 32],
      [144, 72, 40, 16],
      [160, 88, 24, 16],
      [104, 120, 32, 32],
      [64, 152, 40, 32],
    ],
  },
  {
    color: "var(--wool)",
    rects: [
      [64, 104, 40, 16],
      [136, 56, 16, 32],
      [152, 120, 16, 16],
      [80, 136, 16, 16],
      [80, 184, 16, 16],
    ],
  },
];

const CELL = 8;
const inside = ([x, y, w, h]: Rect, cx: number, cy: number) =>
  cx >= x && cx < x + w && cy >= y && cy < y + h;

/** The mark as 8-unit cells, each with its final color. */
function cells() {
  const out: { x: number; y: number; color: string }[] = [];
  for (let y = 48; y < 224; y += CELL) {
    for (let x = 56; x < 192; x += CELL) {
      let color: string | null = null;
      for (const layer of LAYERS) {
        if (layer.holes?.some((r) => inside(r, x, y))) {
          color = null;
          continue;
        }
        if (layer.rects.some((r) => inside(r, x, y))) color = layer.color;
      }
      if (color) out.push({ x, y, color });
    }
  }
  return out;
}
const CELLS = cells();
/** The static mark as one path per color (only the hero's weave needs a node per cell). */
const BY_COLOR: Record<string, string> = {};
for (const { x, y, color } of CELLS) BY_COLOR[color] = `${BY_COLOR[color] ?? ""}M${x} ${y}h${CELL}v${CELL}h-${CELL}z`;

/**
 * The mark on its moss tile. `weave` fades the cells in along a diagonal, like threads
 * filling a loom, once on load: plain CSS (`.weave-cell`, a per-cell delay), so it runs
 * before any script and is skipped under reduced motion.
 */
export function PledMark({
  size = 64,
  weave = false,
  badge,
  radius = 57,
  className,
}: {
  size?: number;
  weave?: boolean;
  badge?: "prompt" | "braces";
  /** Tile corner radius in the 256-unit artwork (57 = the app icon, smaller = squarer). */
  radius?: number;
  className?: string;
}) {
  return (
    <svg
      viewBox="0 0 256 256"
      width={size}
      height={size}
      shapeRendering="crispEdges"
      role="img"
      aria-label="Pled"
      className={className}
    >
      <rect width="256" height="256" rx={radius} fill="var(--moss)" shapeRendering="geometricPrecision" />
      {weave
        ? CELLS.map(({ x, y, color }) => (
            <rect
              key={`${x}-${y}`}
              x={x}
              y={y}
              width={CELL}
              height={CELL}
              fill={color}
              className="weave-cell"
              style={{ animationDelay: `${(0.2 + ((x - 56) / CELL + (y - 48) / CELL) * 0.035).toFixed(3)}s` }}
            />
          ))
        : Object.entries(BY_COLOR).map(([color, d]) => <path key={color} d={d} fill={color} />)}
      {badge && <Badge kind={badge} />}
    </svg>
  );
}

const BADGES: Record<"prompt" | "braces", string[]> = {
  prompt: ["X_____", "_X____", "__X___", "_X____", "X__XXX"],
  braces: ["_XX_XX_", "_X___X_", "X_____X", "_X___X_", "_XX_XX_"],
};

/** The edition badge in the lower right: `>_` for Harness, `{ }` for IDE. */
function Badge({ kind }: { kind: "prompt" | "braces" }) {
  const rows = BADGES[kind];
  const cell = 7;
  const x0 = 160;
  const y0 = 168;
  const w = rows[0].length * cell + 16;
  const h = rows.length * cell + 16;
  return (
    <g>
      <rect x={x0 - 8} y={y0 - 8} width={w} height={h} rx="3" fill="#1a1d18" stroke="var(--moss)" strokeWidth="4" />
      {rows.flatMap((row, ry) =>
        [...row].map((ch, rx) =>
          ch === "X" ? (
            <rect key={`${rx}-${ry}`} x={x0 + rx * cell} y={y0 + ry * cell} width={cell} height={cell} fill="var(--wool)" />
          ) : null,
        ),
      )}
    </g>
  );
}
