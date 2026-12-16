import { useTranslation } from "react-i18next";
import type { LucideIcon } from "lucide-react";

interface WipPageProps {
  sectionKey: "nav.modpacks" | "nav.mods";
  descriptionKey: "wip.modpacks" | "wip.mods";
  icon: LucideIcon;
}

/** Centered "WIP (Work In Progress)" screen for sections that are intentionally not built yet. */
export function WipPage({ sectionKey, descriptionKey, icon: Icon }: WipPageProps) {
  const { t } = useTranslation();

  return (
    <div className="flex h-full flex-col items-center justify-center px-8 text-center">
      <div className="relative mb-6">
        <div className="absolute inset-0 rounded-2xl bg-[#0078D4]/25 blur-2xl" />
        <div className="relative flex h-16 w-16 items-center justify-center rounded-2xl border border-white/[0.08] bg-white/[0.04] text-white/60">
          <Icon size={27} strokeWidth={1.5} />
        </div>
      </div>

      <div className="rounded-full border border-[#0078D4]/25 bg-[#0078D4]/10 px-3 py-1 text-[10px] font-semibold uppercase tracking-[0.18em] text-[#6fb6ec]">
        {t(sectionKey)}
      </div>

      <h1 className="mt-4 font-display text-[30px] font-semibold leading-tight text-white">
        {t("wip.title")}
      </h1>
      <p className="mt-3 max-w-md text-[13px] leading-relaxed text-white/40">
        {t(descriptionKey)}
      </p>

      <div className="mt-8 flex items-center gap-1.5" aria-hidden="true">
        {[0, 1, 2].map((index) => (
          <span
            key={index}
            className="h-1.5 w-1.5 animate-pulse-soft rounded-full bg-white/25"
            style={{ animationDelay: `${index * 220}ms` }}
          />
        ))}
      </div>
    </div>
  );
}
