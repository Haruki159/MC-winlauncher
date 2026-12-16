import type { TFunction } from "i18next";

/**
 * Formats a Unix-epoch millisecond timestamp as a localized relative time
 * ("2 hours ago"). Returns the "never launched" copy for null/invalid values.
 */
export function formatRelativeTime(timestampMs: number | null, t: TFunction): string {
  if (timestampMs === null || !Number.isFinite(timestampMs) || timestampMs <= 0) {
    return t("home.lastLaunched.never");
  }

  const diffMs = Math.max(0, Date.now() - timestampMs);
  const minutes = Math.floor(diffMs / 60_000);

  if (minutes < 1) return t("home.lastLaunched.justNow");
  if (minutes < 60) return t("home.lastLaunched.minutesAgo", { count: minutes });

  const hours = Math.floor(minutes / 60);
  if (hours < 24) return t("home.lastLaunched.hoursAgo", { count: hours });

  const days = Math.floor(hours / 24);
  return t("home.lastLaunched.daysAgo", { count: days });
}
