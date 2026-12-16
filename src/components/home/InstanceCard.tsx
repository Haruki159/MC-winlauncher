import { useState } from "react";
import { Loader2, Pencil, Play, Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { BrandMark } from "@/components/brand/BrandMark";
import { cn, formatLoader } from "@/lib/utils";
import type { GameState, Instance } from "@/types";

interface InstanceCardProps {
  instance: Instance;
  isActive: boolean;
  gameState?: GameState;
  onSelect: () => void;
  onPlay: () => void;
  onEdit: () => void;
  onDelete: () => void;
}

export function InstanceCard({
  instance,
  isActive,
  gameState,
  onSelect,
  onPlay,
  onEdit,
  onDelete,
}: InstanceCardProps) {
  const { t } = useTranslation();
  const [confirming, setConfirming] = useState(false);

  const launching = gameState === "launching";
  const running = gameState === "running";
  const busy = launching || running;

  const modsLabel = t("home.hero.mods", { count: instance.modsCount });
  const meta = [formatLoader(instance.loader), instance.mcVersion, modsLabel].join(" · ");

  const playLabel = launching
    ? t("home.instances.launching")
    : running
      ? t("home.instances.running")
      : t("home.instances.play");

  return (
    <article
      onClick={onSelect}
      onKeyDown={(event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          onSelect();
        }
      }}
      role="button"
      tabIndex={0}
      aria-pressed={isActive}
      className={cn(
        "group relative flex flex-col rounded-card border p-4 text-left transition-all duration-150",
        isActive
          ? "border-[#0078D4]/60 bg-[#242a30] ring-1 ring-inset ring-[#0078D4]/25"
          : "border-white/[0.08] bg-surface-card hover:border-white/[0.16] hover:bg-[#282828]",
      )}
    >
      <div className="flex items-start gap-3">
        <div className="relative">
          <BrandMark className="h-10 w-10 shadow-card" />
          {isActive && (
            <span className="absolute -right-1 -top-1 h-2.5 w-2.5 rounded-full border-2 border-[#242a30] bg-emerald-400" />
          )}
        </div>
        <div className="min-w-0 flex-1">
          <div className="flex items-center gap-2">
            <h3 className="truncate text-[13.5px] font-semibold text-white/90">{instance.name}</h3>
            {isActive && (
              <span className="shrink-0 rounded-full bg-[#0078D4]/20 px-2 py-[1px] text-[9.5px] font-semibold uppercase tracking-wide text-[#6fb6ec]">
                {t("home.instances.active")}
              </span>
            )}
            {running && (
              <span className="shrink-0 rounded-full bg-emerald-400/15 px-2 py-[1px] text-[9.5px] font-semibold uppercase tracking-wide text-emerald-300">
                {t("home.instances.runningBadge")}
              </span>
            )}
          </div>
          <p className="mt-1 truncate text-[11.5px] text-white/40">{meta}</p>
        </div>
      </div>

      <div className="mt-4 flex items-center gap-1.5">
        <button
          type="button"
          disabled={busy}
          onClick={(event) => {
            event.stopPropagation();
            onPlay();
          }}
          className={cn(
            "inline-flex h-8 min-w-[86px] items-center justify-center gap-1.5 rounded-md border px-3 text-[12px] font-medium transition-colors",
            running
              ? "cursor-default border-emerald-400/30 bg-emerald-500/15 text-emerald-300"
              : launching
                ? "cursor-default border-white/[0.08] bg-white/[0.08] text-white/75"
                : "border-white/[0.08] bg-white/[0.05] text-white/75 hover:border-[#0078D4]/50 hover:bg-[#0078D4] hover:text-white",
          )}
        >
          {busy ? (
            <Loader2 size={12} className="animate-spin" />
          ) : (
            <Play size={12} fill="currentColor" />
          )}
          {playLabel}
        </button>

        <div className="ml-auto flex items-center gap-1">
          <button
            type="button"
            disabled={busy}
            aria-label={t("home.instances.edit")}
            title={t("home.instances.edit")}
            onClick={(event) => {
              event.stopPropagation();
              onEdit();
            }}
            className="flex h-8 w-8 items-center justify-center rounded-md text-white/40 transition-colors hover:bg-white/[0.08] hover:text-white/90 disabled:cursor-default disabled:opacity-30 disabled:hover:bg-transparent disabled:hover:text-white/40"
          >
            <Pencil size={13.5} />
          </button>
          <button
            type="button"
            disabled={busy}
            aria-label={t("home.instances.delete")}
            title={t("home.instances.delete")}
            onClick={(event) => {
              event.stopPropagation();
              setConfirming(true);
            }}
            className="flex h-8 w-8 items-center justify-center rounded-md text-white/40 transition-colors hover:bg-[#c42b1c]/20 hover:text-[#ff8a80] disabled:cursor-default disabled:opacity-30 disabled:hover:bg-transparent disabled:hover:text-white/40"
          >
            <Trash2 size={13.5} />
          </button>
        </div>
      </div>

      {confirming && (
        <div
          className="absolute inset-0 z-10 flex flex-col items-center justify-center gap-3 rounded-card bg-[#1b1b1b]/95 px-4 backdrop-blur-sm"
          onClick={(event) => event.stopPropagation()}
        >
          <p className="text-center text-[12.5px] font-medium text-white/85">
            {t("home.instances.confirmDelete")}
          </p>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => {
                setConfirming(false);
                onDelete();
              }}
              className="h-8 rounded-md bg-[#c42b1c] px-3.5 text-[12px] font-semibold text-white transition-colors hover:bg-[#d13424]"
            >
              {t("home.instances.delete")}
            </button>
            <button
              type="button"
              onClick={() => setConfirming(false)}
              className="h-8 rounded-md border border-white/[0.12] bg-white/[0.06] px-3.5 text-[12px] font-medium text-white/80 transition-colors hover:bg-white/[0.1]"
            >
              {t("editInstance.cancel")}
            </button>
          </div>
        </div>
      )}
    </article>
  );
}
