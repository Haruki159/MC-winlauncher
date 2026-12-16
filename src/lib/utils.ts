import { clsx, type ClassValue } from "clsx";

export function cn(...inputs: ClassValue[]): string {
  return clsx(inputs);
}

export const LOADER_LABELS: Record<string, string> = {
  vanilla: "Vanilla",
  fabric: "Fabric",
  quilt: "Quilt",
  forge: "Forge",
  neoforge: "NeoForge",
};

export function formatLoader(loader: string): string {
  return LOADER_LABELS[loader] ?? loader;
}

/** Clamp a number into an inclusive range. */
export function clamp(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

/** GB with at most one decimal, locale independent (UI formats it itself). */
export function mbToGb(mb: number): number {
  return Math.round((mb / 1024) * 10) / 10;
}

export function formatGb(mb: number): string {
  const gb = mbToGb(mb);
  return Number.isInteger(gb) ? String(gb) : gb.toFixed(1);
}
