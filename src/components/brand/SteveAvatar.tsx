const COLORS: Record<string, string> = {
  H: "#3b2a1e", // hair
  S: "#c68642", // skin
  W: "#f2f2f2", // eye white
  B: "#4a6fa5", // iris
  M: "#6b4a2f", // mouth
};

/** 8x8 pixel-art Steve avatar (pure SVG, no external assets). */
const FACE = [
  "HHHHHHHH",
  "HHSSSSHH",
  "HSSSSSSH",
  "HSWBSWBH",
  "HSSSSSSH",
  "HSSMMSSH",
  "HSSSSSSH",
  "HHSSSSHH",
];

export function SteveAvatar({ className }: { className?: string }) {
  return (
    <svg viewBox="0 0 8 8" className={className} shapeRendering="crispEdges" aria-hidden="true">
      <rect width="8" height="8" fill={COLORS.S} />
      {FACE.flatMap((row, y) =>
        row.split("").map((pixel, x) => (
          <rect key={`${x}-${y}`} x={x} y={y} width="1" height="1" fill={COLORS[pixel]} />
        )),
      )}
    </svg>
  );
}
