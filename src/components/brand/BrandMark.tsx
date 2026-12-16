import { useId } from "react";

/** Compact 2D grass-block mark used in the titlebar and instance tiles. */
export function BrandMark({ className }: { className?: string }) {
  const clipId = useId().replace(/:/g, "");

  return (
    <svg viewBox="0 0 32 32" className={className} aria-hidden="true" focusable="false">
      <defs>
        <clipPath id={clipId}>
          <rect width="32" height="32" rx="7" />
        </clipPath>
      </defs>
      <g clipPath={`url(#${clipId})`}>
        <rect width="32" height="32" fill="#8a5a35" />
        <rect width="32" height="13" fill="#6fae3e" />
        <path d="M0 13h4v3H0zM8 13h6v2H8zM18 13h4v3h-4zM26 13h6v2h-6z" fill="#5e9633" />
        <path
          d="M2 6h4v4H2zM10 3h6v3h-6zM20 5h4v4h-4zM26 9h3v3h-3z"
          fill="#7cc24a"
          opacity=".7"
        />
        <path
          d="M3 19h4v3H3zM12 22h5v3h-5zM22 18h4v4h-4zM9 27h4v3H9zM25 26h4v4h-4z"
          fill="#6e4526"
          opacity=".65"
        />
        <rect
          x="0.5"
          y="0.5"
          width="31"
          height="31"
          rx="6.5"
          fill="none"
          stroke="rgba(0,0,0,0.35)"
        />
      </g>
    </svg>
  );
}
