import type { CSSProperties } from "react";
import { MemoryStick } from "lucide-react";
import { useTranslation } from "react-i18next";
import { MEMORY_STEP_MB, MIN_MEMORY_MB, useActiveInstance, useAppStore } from "@/store/appStore";
import { formatGb } from "@/lib/utils";

const FALLBACK_TOTAL_MEMORY_MB = 16 * 1024;

export function MemoryCard() {
  const { t } = useTranslation();
  const activeInstance = useActiveInstance();
  const settings = useAppStore((state) => state.settings);
  const systemInfo = useAppStore((state) => state.systemInfo);
  const setAllocatedMemory = useAppStore((state) => state.setAllocatedMemory);

  const totalMemoryMb = Math.max(
    MIN_MEMORY_MB,
    systemInfo?.totalMemoryMb ?? FALLBACK_TOTAL_MEMORY_MB,
  );
  // With an active instance the slider edits its allocation; otherwise it
  // edits the default memory used for newly created instances.
  const allocatedMemoryMb = Math.min(
    activeInstance?.memoryMb ?? settings.defaultMemoryMb,
    totalMemoryMb,
  );
  const percent = Math.min(100, Math.max(0, (allocatedMemoryMb / totalMemoryMb) * 100));
  const sliderStyle = {
    "--slider-track": `linear-gradient(to right, #34d399 0%, #22d3ee ${percent}%, rgba(255,255,255,0.12) ${percent}%)`,
  } as CSSProperties;

  return (
    <div className="rounded-card border border-white/[0.08] bg-surface-card p-5">
      <div className="flex items-start justify-between gap-3">
        <div>
          <div className="flex items-center gap-1.5 text-[10.5px] font-medium uppercase tracking-[0.14em] text-white/35">
            <MemoryStick size={12} strokeWidth={1.9} />
            {t("home.memory.title")}
          </div>
          <div className="mt-1 text-[19px] font-semibold leading-tight text-white/90">
            {t("home.memory.value", {
              used: formatGb(allocatedMemoryMb),
              total: formatGb(totalMemoryMb),
            })}
          </div>
        </div>
        <div className="text-right text-[10.5px] leading-relaxed text-white/35">
          {t("home.memory.allocated")}
          <div className="text-[12px] font-semibold text-[#5eead4]">
            {formatGb(allocatedMemoryMb)} {t("common.gb")}
          </div>
        </div>
      </div>

      <div className="mt-3.5 h-2 w-full overflow-hidden rounded-full bg-white/[0.08]">
        <div
          className="h-full rounded-full bg-gradient-to-r from-emerald-400 to-cyan-400 transition-[width] duration-300 ease-out"
          style={{ width: `${percent}%` }}
        />
      </div>

      <input
        type="range"
        className="win-slider mt-3"
        min={MIN_MEMORY_MB}
        max={totalMemoryMb}
        step={MEMORY_STEP_MB}
        value={allocatedMemoryMb}
        onChange={(event) => setAllocatedMemory(Number(event.target.value))}
        aria-label={t("home.memory.allocated")}
        style={sliderStyle}
      />

      <div className="mt-1 flex items-center justify-between text-[10px] text-white/25">
        <span>
          {formatGb(MIN_MEMORY_MB)} {t("common.gb")}
        </span>
        <span>
          {formatGb(totalMemoryMb)} {t("common.gb")}
        </span>
      </div>

      <p className="mt-2 text-[10.5px] leading-relaxed text-white/30">{t("home.memory.hint")}</p>
    </div>
  );
}
