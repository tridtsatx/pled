// The Pled mark ("Pixel"): a "P" woven like a blanket, matching web/pled.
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

const BY_COLOR: Record<string, string> = {};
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
    if (color) {
      BY_COLOR[color] = `${BY_COLOR[color] ?? ""}M${x} ${y}h${CELL}v${CELL}h-${CELL}z`;
    }
  }
}

export function PledMark({ size = 28, className }: { size?: number; className?: string }) {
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
      <rect
        width="256"
        height="256"
        rx={54}
        fill="var(--moss)"
        shapeRendering="geometricPrecision"
      />
      {Object.entries(BY_COLOR).map(([color, d]) => (
        <path key={color} d={d} fill={color} />
      ))}
    </svg>
  );
}
