import { useEffect, useState } from "react";

// Exact 10-frame 2x3 braille "snake" spinner mirroring
// crates/pled-harness-gui/src/widgets/activity.rs.
const DOT_FRAMES = [0x0b, 0x19, 0x39, 0x38, 0x3c, 0x34, 0x26, 0x27, 0x07, 0x0f] as const;

export function PledBrailleSpinner({
  size = 13,
  live = true,
  className = "shrink-0 text-dim",
}: {
  size?: number;
  live?: boolean;
  className?: string;
}) {
  const [frame, setFrame] = useState(0);

  useEffect(() => {
    if (!live) {
      setFrame(0);
      return;
    }
    const timer = window.setInterval(() => {
      setFrame((prev) => (prev + 1) % DOT_FRAMES.length);
    }, 100);
    return () => window.clearInterval(timer);
  }, [live]);

  const mask = DOT_FRAMES[frame];
  const dots: Array<{ cx: number; cy: number }> = [];
  const pitch = 24 / 3;
  const radius = (pitch * 0.62) / 2;
  const ox = (24 - pitch * 2) / 2 + pitch / 2;
  const oy = (24 - pitch * 3) / 2 + pitch / 2;
  for (let bit = 0; bit < 6; bit += 1) {
    if ((mask & (1 << bit)) !== 0) {
      const col = Math.floor(bit / 3);
      const row = bit % 3;
      dots.push({ cx: ox + col * pitch, cy: oy + row * pitch });
    }
  }

  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 24 24"
      fill="currentColor"
      className={className}
      aria-hidden="true"
    >
      {dots.map((d, i) => (
        <circle key={i} cx={d.cx} cy={d.cy} r={radius} />
      ))}
    </svg>
  );
}
