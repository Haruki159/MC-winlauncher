import { useEffect, useMemo, useState } from "react";
import {
  AlertTriangle,
  Archive,
  FlaskConical,
  Hourglass,
  PackageCheck,
  RefreshCw,
  Search,
  X,
} from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { useTranslation } from "react-i18next";
import { CreateInstancePanel } from "@/components/versions/CreateInstancePanel";
import { api } from "@/lib/api";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/store/appStore";
import type { MinecraftVersionType, VersionManifest } from "@/types";

type FilterId = "all" | "release" | "snapshot" | "old_beta" | "old_alpha";

const FILTERS: Array<{ id: FilterId; labelKey: string }> = [
  { id: "release", labelKey: "versions.filters.release" },
  { id: "all", labelKey: "versions.filters.all" },
  { id: "snapshot", labelKey: "versions.filters.snapshot" },
  { id: "old_beta", labelKey: "versions.filters.old_beta" },
  { id: "old_alpha", labelKey: "versions.filters.old_alpha" },
];

const FALLBACK_TYPE_STYLE: { icon: LucideIcon; className: string } = {
  icon: PackageCheck,
  className: "bg-white/[0.06] text-white/60",
};

const TYPE_STYLES: Record<string, { icon: LucideIcon; className: string }> = {
  release: { icon: PackageCheck, className: "bg-emerald-400/10 text-emerald-300" },
  snapshot: { icon: FlaskConical, className: "bg-amber-400/10 text-amber-300" },
  old_beta: { icon: Archive, className: "bg-sky-400/10 text-sky-300" },
  old_alpha: { icon: Hourglass, className: "bg-purple-400/10 text-purple-300" },
};

function formatReleaseDate(value: string, formatter: Intl.DateTimeFormat): string {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? "" : formatter.format(date);
}

export function VersionsPage() {
  const { t, i18n } = useTranslation();
  const setTab = useAppStore((state) => state.setTab);

  const [manifest, setManifest] = useState<VersionManifest | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  const [reloadToken, setReloadToken] = useState(0);
  const [filter, setFilter] = useState<FilterId>("release");
  const [search, setSearch] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);

  // Loads the Mojang manifest (cached by the backend) with stale-response protection.
  useEffect(() => {
    let cancelled = false;
    setStatus("loading");

    api
      .getVersionManifest()
      .then((result) => {
        if (cancelled) return;
        setManifest(result);
        setStatus("ready");
        setSelectedId((current) => {
          if (current && result.versions.some((version) => version.id === current)) return current;
          if (result.versions.some((version) => version.id === result.latest.release)) {
            return result.latest.release;
          }
          return result.versions[0]?.id ?? null;
        });
      })
      .catch((error: unknown) => {
        if (cancelled) return;
        console.warn("Failed to load the version manifest", error);
        setStatus("error");
      });

    return () => {
      cancelled = true;
    };
  }, [reloadToken]);

  const dateFormatter = useMemo(
    () =>
      new Intl.DateTimeFormat(i18n.language.startsWith("ru") ? "ru-RU" : "en-US", {
        year: "numeric",
        month: "short",
        day: "numeric",
      }),
    [i18n.language],
  );

  const filtered = useMemo(() => {
    if (!manifest) return [];
    const query = search.trim().toLowerCase();
    return manifest.versions.filter((version) => {
      if (filter !== "all" && version.type !== filter) return false;
      if (query && !version.id.toLowerCase().includes(query)) return false;
      return true;
    });
  }, [manifest, filter, search]);

  const selected = manifest?.versions.find((version) => version.id === selectedId) ?? null;

  const typeLabel = (type: MinecraftVersionType) =>
    t(`versions.types.${type}`, { defaultValue: type });

  return (
    <div className="mx-auto flex h-full w-full max-w-[1320px] flex-col gap-4 px-7 py-6 xl:px-9">
      <header>
        <h1 className="font-display text-[25px] font-semibold leading-tight text-white">
          {t("versions.title")}
        </h1>
        <p className="mt-1 text-[12.5px] text-white/40">{t("versions.subtitle")}</p>
      </header>

      <div className="flex min-h-0 flex-1 gap-4">
        <section className="flex min-h-0 min-w-0 flex-1 flex-col overflow-hidden rounded-card border border-white/[0.08] bg-surface-card">
          <div className="flex flex-col gap-3 border-b border-white/[0.06] p-4">
            <div className="relative">
              <Search
                size={14}
                className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-white/30"
              />
              <input
                value={search}
                onChange={(event) => setSearch(event.target.value)}
                placeholder={t("versions.searchPlaceholder")}
                aria-label={t("versions.searchPlaceholder")}
                className="h-9 w-full rounded-md border border-white/[0.1] bg-[#181818] pl-9 pr-9 text-[13px] text-white/90 outline-none transition-colors placeholder:text-white/25 focus:border-[#0078D4] focus:ring-1 focus:ring-[#0078D4]/40"
              />
              {search.length > 0 && (
                <button
                  type="button"
                  onClick={() => setSearch("")}
                  aria-label={t("versions.clearSearch")}
                  className="absolute right-2 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-white/35 transition-colors hover:bg-white/[0.08] hover:text-white/80"
                >
                  <X size={13} />
                </button>
              )}
            </div>

            <div className="flex flex-wrap gap-1.5" role="group" aria-label={t("versions.title")}>
              {FILTERS.map((item) => {
                const active = filter === item.id;
                return (
                  <button
                    key={item.id}
                    type="button"
                    aria-pressed={active}
                    onClick={() => setFilter(item.id)}
                    className={cn(
                      "h-7 rounded-full border px-3 text-[11.5px] font-medium transition-colors",
                      active
                        ? "border-[#0078D4]/60 bg-[#0078D4]/20 text-white"
                        : "border-white/[0.08] bg-white/[0.03] text-white/55 hover:border-white/[0.16] hover:bg-white/[0.06] hover:text-white/85",
                    )}
                  >
                    {t(item.labelKey)}
                  </button>
                );
              })}
            </div>
          </div>

          <div className="min-h-0 flex-1 overflow-y-auto p-2">
            {status === "loading" && (
              <div className="flex flex-col gap-2 p-2" aria-hidden="true">
                {Array.from({ length: 8 }).map((_, index) => (
                  <div
                    key={index}
                    className="h-[52px] animate-pulse rounded-lg bg-white/[0.03]"
                    style={{ animationDelay: `${index * 70}ms` }}
                  />
                ))}
              </div>
            )}

            {status === "error" && (
              <div className="flex h-full flex-col items-center justify-center gap-3 px-6 py-10 text-center">
                <div className="flex h-11 w-11 items-center justify-center rounded-xl border border-[#c42b1c]/30 bg-[#c42b1c]/10 text-[#ff8a80]">
                  <AlertTriangle size={20} strokeWidth={1.7} />
                </div>
                <p className="text-[13px] font-medium text-white/80">{t("versions.loadFailed")}</p>
                <button
                  type="button"
                  onClick={() => setReloadToken((value) => value + 1)}
                  className="inline-flex h-8 items-center gap-1.5 rounded-md bg-accent px-3.5 text-[12px] font-semibold text-white transition-colors hover:bg-accent-hover"
                >
                  <RefreshCw size={13} />
                  {t("versions.retry")}
                </button>
              </div>
            )}

            {status === "ready" && filtered.length === 0 && (
              <div className="flex h-full items-center justify-center px-6 py-10 text-center text-[12.5px] text-white/40">
                {t("versions.empty")}
              </div>
            )}

            {status === "ready" && filtered.length > 0 && (
              <div className="flex flex-col gap-1">
                {filtered.map((version) => {
                  const style = TYPE_STYLES[version.type] ?? FALLBACK_TYPE_STYLE;
                  const Icon = style.icon;
                  const isSelected = version.id === selectedId;
                  return (
                    <button
                      key={version.id}
                      type="button"
                      aria-pressed={isSelected}
                      onClick={() => setSelectedId(version.id)}
                      className={cn(
                        "flex w-full items-center gap-3 rounded-lg px-2.5 py-2 text-left transition-colors",
                        isSelected
                          ? "bg-[#0078D4]/20 ring-1 ring-inset ring-[#0078D4]/50"
                          : "hover:bg-white/[0.05]",
                      )}
                    >
                      <span
                        className={cn(
                          "flex h-8 w-8 shrink-0 items-center justify-center rounded-md",
                          style.className,
                        )}
                      >
                        <Icon size={15} strokeWidth={1.8} />
                      </span>
                      <span className="min-w-0 flex-1">
                        <span className="flex flex-wrap items-center gap-1.5">
                          <span className="truncate text-[13px] font-semibold text-white/90">
                            {version.id}
                          </span>
                          {manifest && version.id === manifest.latest.release && (
                            <span className="rounded-full bg-emerald-400/15 px-2 py-[1px] text-[9.5px] font-semibold uppercase tracking-wide text-emerald-300">
                              {t("versions.latestRelease")}
                            </span>
                          )}
                          {manifest && version.id === manifest.latest.snapshot && (
                            <span className="rounded-full bg-amber-400/15 px-2 py-[1px] text-[9.5px] font-semibold uppercase tracking-wide text-amber-300">
                              {t("versions.latestSnapshot")}
                            </span>
                          )}
                        </span>
                        <span className="mt-0.5 block truncate text-[11px] text-white/35">
                          {typeLabel(version.type)} ·{" "}
                          {formatReleaseDate(version.releaseTime, dateFormatter)}
                        </span>
                      </span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>

          {status === "ready" && manifest && (
            <div className="border-t border-white/[0.06] px-4 py-2 text-[10.5px] text-white/30">
              {t("versions.shownCount", {
                shown: filtered.length,
                total: manifest.versions.length,
              })}
            </div>
          )}
        </section>

        <CreateInstancePanel version={selected} onCreated={() => setTab("home")} />
      </div>
    </div>
  );
}
