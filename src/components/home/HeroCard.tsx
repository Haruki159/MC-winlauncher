import { Layers, Loader2, Play, ScrollText, Settings2, Sparkles } from "lucide-react";
import { useTranslation } from "react-i18next";
import { GrassBlockHero } from "@/components/brand/GrassBlockHero";
import { cn, formatLoader } from "@/lib/utils";
import type { GameState, Instance } from "@/types";

interface HeroCardProps {
  instance: Instance | null;
  gameState?: GameState;
  hasLogs: boolean;
  onPlay: () => void;
  onEdit: () => void;
  onShowLogs: () => void;
  onOpenVersions: () => void;
}

export function HeroCard({
  instance,
  gameState,
  hasLogs,
  onPlay,
  onEdit,
  onShowLogs,
  onOpenVersions,
}: HeroCardProps) {
  const { t } = useTranslation();

  if (!instance) {
    return (
      <section className="relative overflow-hidden rounded-card border border-white/[0.08] bg-[#232323] p-7">
        <div className="pointer-events-none absolute inset-0 bg-[radial-gradient(120%_140%_at_85%_10%,rgba(0,120,212,0.18),transparent_55%)]" />
        <div className="relative flex flex-col items-start gap-4">
          <span className="text-[10.5px] font-semibold uppercase tracking-[0.18em] text-[#5aa9e6]">
            {t("home.hero.label")}
          </span>
          <h2 className="font-display text-2xl font-semibold text-white/90">
            {t("home.instances.empty")}
          </h2>
          <p className="max-w-md text-sm text-white/45">{t("home.instances.emptyHint")}</p>
          <button
            type="button"
            onClick={onOpenVersions}
            className="inline-flex h-10 items-center gap-2 rounded-lg bg-accent px-5 text-sm font-semibold text-white transition-colors hover:bg-accent-hover"
          >
            <Layers size={16} />
            {t("nav.versions")}
          </button>
        </div>
      </section>
    );
  }

  const launching = gameState === "launching";
  const running = gameState === "running";
  const busy = launching || running;
  const playLabel = launching
    ? t("home.hero.launching")
    : running
      ? t("home.hero.running")
      : t("home.hero.play");

  const modsLabel = t("home.hero.mods", { count: instance.modsCount });
  const meta = [formatLoader(instance.loader), instance.mcVersion, modsLabel].join(" · ");

  return (
    <section className="group/hero relative overflow-hidden rounded-card border border-white/[0.08] bg-[#232323] shadow-hero">
      <div className="pointer-events-none absolute inset-0 bg-[radial-gradient(120%_140%_at_85%_10%,rgba(0,120,212,0.24),transparent_58%)]" />
      <div className="pointer-events-none absolute inset-0 bg-[linear-gradient(115deg,rgba(255,255,255,0.05),transparent_42%)]" />
      <div className="pointer-events-none absolute -right-6 top-1/2 h-64 w-64 -translate-y-1/2 rounded-full bg-[#3fbf6a]/10 blur-3xl" />

      <div className="relative flex flex-col gap-6 p-7 md:flex-row md:items-center md:justify-between">
        <div className="min-w-0 max-w-lg">
          <div className="flex items-center gap-2 text-[10.5px] font-semibold uppercase tracking-[0.18em] text-[#5aa9e6]">
            <Sparkles size={12} strokeWidth={2} />
            {t("home.hero.label")}
          </div>

          <h2 className="mt-2.5 truncate font-display text-[30px] font-semibold leading-tight text-white">
            {instance.name}
          </h2>

          <p className="mt-1.5 text-[13px] text-white/45">{meta}</p>

          <div className="mt-6 flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={onPlay}
              disabled={busy}
              aria-busy={busy}
              className={cn(
                "inline-flex h-10 min-w-[112px] items-center justify-center gap-2 rounded-lg px-6 text-[13.5px] font-semibold text-white transition-all active:scale-[0.985]",
                running
                  ? "cursor-default bg-emerald-500 shadow-[0_8px_20px_-8px_rgba(16,185,129,0.9)]"
                  : launching
                    ? "cursor-default bg-accent/80 shadow-[0_8px_20px_-8px_rgba(0,120,212,0.95)]"
                    : "bg-accent shadow-[0_8px_20px_-8px_rgba(0,120,212,0.95)] hover:bg-accent-hover",
              )}
            >
              {busy ? (
                <Loader2 size={15} className="animate-spin" />
              ) : (
                <Play size={15} fill="currentColor" className="translate-x-[1px]" />
              )}
              {playLabel}
            </button>
            <button
              type="button"
              onClick={onOpenVersions}
              className="inline-flex h-10 items-center gap-2 rounded-lg border border-white/[0.1] bg-white/[0.06] px-4 text-[13px] font-medium text-white/80 transition-colors hover:border-white/[0.16] hover:bg-white/[0.1] hover:text-white"
            >
              <Layers size={15} />
              {t("home.hero.versions")}
            </button>
            <button
              type="button"
              onClick={onShowLogs}
              disabled={!hasLogs}
              aria-label={t("home.hero.logs")}
              title={t("home.hero.logs")}
              className="inline-flex h-10 w-10 items-center justify-center rounded-lg border border-white/[0.1] bg-white/[0.06] text-white/65 transition-colors hover:border-white/[0.16] hover:bg-white/[0.1] hover:text-white disabled:cursor-default disabled:opacity-35 disabled:hover:border-white/[0.1] disabled:hover:bg-white/[0.06] disabled:hover:text-white/65"
            >
              <ScrollText size={16} />
            </button>
            <button
              type="button"
              onClick={onEdit}
              aria-label={t("home.hero.settings")}
              title={t("home.hero.settings")}
              className="inline-flex h-10 w-10 items-center justify-center rounded-lg border border-white/[0.1] bg-white/[0.06] text-white/65 transition-colors hover:border-white/[0.16] hover:bg-white/[0.1] hover:text-white"
            >
              <Settings2 size={16} />
            </button>
          </div>
        </div>

        <GrassBlockHero className="mx-auto w-[190px] shrink-0 drop-shadow-[0_24px_36px_rgba(0,0,0,0.45)] transition-transform duration-500 ease-out group-hover/hero:scale-[1.03] md:mx-0 md:w-[210px]" />
      </div>
    </section>
  );
}
