import { useId } from "react";

/**
 * Isometric grass block rendered with pure SVG (no Three.js).
 * The pixel grain is produced by skewed <pattern> fills so it follows
 * each isometric face instead of looking like a flat overlay.
 */
export function GrassBlockHero({ className }: { className?: string }) {
  const uid = useId().replace(/:/g, "");
  const topGrain = `top-grain-${uid}`;
  const leftGrain = `left-grain-${uid}`;
  const rightGrain = `right-grain-${uid}`;
  const topFace = `top-face-${uid}`;
  const leftFace = `left-face-${uid}`;
  const rightFace = `right-face-${uid}`;
  const shadow = `shadow-${uid}`;
  const topGradient = `top-gradient-${uid}`;
  const leftGradient = `left-gradient-${uid}`;
  const rightGradient = `right-gradient-${uid}`;

  return (
    <svg
      viewBox="0 0 240 240"
      className={className}
      role="img"
      aria-hidden="true"
      focusable="false"
    >
      <defs>
        <linearGradient id={topGradient} x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#8fd45a" />
          <stop offset="55%" stopColor="#6fb63f" />
          <stop offset="100%" stopColor="#5b9c33" />
        </linearGradient>
        <linearGradient id={leftGradient} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#9a6a3e" />
          <stop offset="100%" stopColor="#6b4020" />
        </linearGradient>
        <linearGradient id={rightGradient} x1="0" y1="0" x2="0" y2="1">
          <stop offset="0%" stopColor="#7d5330" />
          <stop offset="100%" stopColor="#57331a" />
        </linearGradient>
        <radialGradient id={shadow} cx="0.5" cy="0.5" r="0.5">
          <stop offset="0%" stopColor="rgba(0,0,0,0.55)" />
          <stop offset="70%" stopColor="rgba(0,0,0,0.22)" />
          <stop offset="100%" stopColor="rgba(0,0,0,0)" />
        </radialGradient>

        <pattern
          id={topGrain}
          width="14"
          height="14"
          patternUnits="userSpaceOnUse"
          patternTransform="matrix(1 0.5 -1 0.5 120 22)"
        >
          <rect width="7" height="7" fill="#ffffff" opacity="0.07" />
          <rect x="7" y="7" width="7" height="7" fill="#000000" opacity="0.06" />
          <rect x="2" y="9" width="3" height="3" fill="#d8ffb0" opacity="0.18" />
          <rect x="9" y="2" width="3" height="3" fill="#3f7a22" opacity="0.2" />
        </pattern>

        <pattern
          id={leftGrain}
          width="12"
          height="12"
          patternUnits="userSpaceOnUse"
          patternTransform="matrix(1 0.5 0 1 28 68)"
        >
          <rect x="1" y="1" width="4" height="4" fill="#ffffff" opacity="0.06" />
          <rect x="7" y="5" width="3" height="3" fill="#000000" opacity="0.12" />
          <rect x="3" y="8" width="3" height="3" fill="#000000" opacity="0.08" />
        </pattern>

        <pattern
          id={rightGrain}
          width="12"
          height="12"
          patternUnits="userSpaceOnUse"
          patternTransform="matrix(-1 0.5 0 1 212 68)"
        >
          <rect x="2" y="2" width="4" height="4" fill="#ffffff" opacity="0.05" />
          <rect x="8" y="6" width="3" height="3" fill="#000000" opacity="0.14" />
          <rect x="1" y="9" width="3" height="3" fill="#000000" opacity="0.1" />
        </pattern>

        <clipPath id={topFace}>
          <path d="M120 22 L212 68 L120 114 L28 68 Z" />
        </clipPath>
        <clipPath id={leftFace}>
          <path d="M28 68 L120 114 L120 206 L28 160 Z" />
        </clipPath>
        <clipPath id={rightFace}>
          <path d="M212 68 L120 114 L120 206 L212 160 Z" />
        </clipPath>
      </defs>

      {/* ground shadow */}
      <ellipse cx="120" cy="214" rx="82" ry="17" fill={`url(#${shadow})`} />

      {/* top face */}
      <path d="M120 22 L212 68 L120 114 L28 68 Z" fill={`url(#${topGradient})`} />
      <g clipPath={`url(#${topFace})`}>
        <rect x="0" y="0" width="240" height="140" fill={`url(#${topGrain})`} />
        <path
          d="M120 22 L212 68 L120 114 L28 68 Z"
          fill="none"
          stroke="rgba(255,255,255,0.22)"
          strokeWidth="2"
        />
      </g>

      {/* left face: dirt + grass band */}
      <path d="M28 68 L120 114 L120 206 L28 160 Z" fill={`url(#${leftGradient})`} />
      <g clipPath={`url(#${leftFace})`}>
        <rect x="0" y="0" width="240" height="240" fill={`url(#${leftGrain})`} />
        <path
          d="M28 68 L120 114 L120 136 L112 131 L104 133 L96 127 L86 122 L78 118 L68 112 L58 108 L48 102 L38 98 L28 90 Z"
          fill="#69a93b"
        />
        <path
          d="M28 68 L120 114 L120 120 L108 114 L98 112 L88 107 L76 102 L64 96 L52 91 L40 85 L28 79 Z"
          fill="#79bd46"
          opacity="0.85"
        />
        <path
          d="M28 68 L120 114 L120 206 L28 160 Z"
          fill="none"
          stroke="rgba(0,0,0,0.28)"
          strokeWidth="1.5"
        />
      </g>

      {/* right face: dirt + grass band */}
      <path d="M212 68 L120 114 L120 206 L212 160 Z" fill={`url(#${rightGradient})`} />
      <g clipPath={`url(#${rightFace})`}>
        <rect x="0" y="0" width="240" height="240" fill={`url(#${rightGrain})`} />
        <path
          d="M212 68 L120 114 L120 136 L128 132 L136 127 L146 125 L156 120 L164 112 L174 107 L184 106 L194 97 L204 96 L212 90 Z"
          fill="#5d9833"
        />
        <path
          d="M212 68 L120 114 L120 120 L132 115 L142 112 L152 106 L164 100 L176 94 L188 87 L200 81 L212 74 Z"
          fill="#6cab3e"
          opacity="0.9"
        />
        <path
          d="M212 68 L120 114 L120 206 L212 160 Z"
          fill="none"
          stroke="rgba(0,0,0,0.32)"
          strokeWidth="1.5"
        />
      </g>

      {/* top rim highlight */}
      <path
        d="M28 68 L120 22 L212 68"
        fill="none"
        stroke="rgba(255,255,255,0.28)"
        strokeWidth="2"
        strokeLinecap="round"
      />
      {/* center edge highlight */}
      <path
        d="M120 114 L120 206"
        fill="none"
        stroke="rgba(0,0,0,0.35)"
        strokeWidth="1.5"
      />
    </svg>
  );
}
