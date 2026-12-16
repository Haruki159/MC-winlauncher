import { useTranslation } from "react-i18next";
import { useAppStore } from "@/store/appStore";

/**
 * Thin progress strip under the titlebar. It appears only while a backend task
 * (install, verification, launch) is emitting `launcher://progress` events.
 */
export function ProgressStrip() {
  const { t } = useTranslation();
  const progress = useAppStore((state) => state.progress);

  if (!progress) return null;

  const fraction =
    progress.total !== null && progress.total > 0
      ? Math.min(1, Math.max(0, progress.current / progress.total))
      : null;
  const label = progress.message ?? t(`progress.${progress.stage}`);

  return (
    <div
      className="relative z-10 h-[3px] shrink-0 overflow-hidden bg-white/[0.05]"
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={fraction !== null ? Math.round(fraction * 100) : undefined}
      title={label}
    >
      {fraction !== null ? (
        <div
          className="h-full rounded-r-full bg-gradient-to-r from-[#0a84e0] to-[#22d3ee] transition-[width] duration-200 ease-out"
          style={{ width: `${Math.max(2, fraction * 100)}%` }}
        />
      ) : (
        <div className="progress-indeterminate h-full w-1/3 rounded-full bg-gradient-to-r from-transparent via-[#22a7ee] to-transparent" />
      )}
    </div>
  );
}
