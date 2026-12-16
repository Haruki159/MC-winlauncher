import { useEffect, useState } from "react";
import { AlertTriangle, Loader2, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import { HeroCard } from "@/components/home/HeroCard";
import { InstanceCard } from "@/components/home/InstanceCard";
import { LastLaunchedCard } from "@/components/home/LastLaunchedCard";
import { MemoryCard } from "@/components/home/MemoryCard";
import { EditInstanceDialog } from "@/components/home/EditInstanceDialog";
import { LogViewerDialog } from "@/components/home/LogViewerDialog";
import { useActiveAccount, useActiveInstance, useAppStore } from "@/store/appStore";
import { cn } from "@/lib/utils";
import type { Instance } from "@/types";

function HomeLoading() {
  const { t } = useTranslation();

  return (
    <div className="mx-auto flex w-full max-w-[1180px] flex-col gap-5 px-7 py-6 xl:px-9">
      <div className="flex items-center gap-2 text-[12.5px] text-white/40">
        <Loader2 size={14} className="animate-spin" />
        {t("home.loading")}
      </div>
      <div className="h-[218px] animate-pulse rounded-card border border-white/[0.06] bg-white/[0.03]" />
      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3">
        {[0, 1, 2].map((index) => (
          <div
            key={index}
            className="h-[128px] animate-pulse rounded-card border border-white/[0.06] bg-white/[0.03]"
            style={{ animationDelay: `${index * 120}ms` }}
          />
        ))}
      </div>
    </div>
  );
}

function HomeError({ onRetry }: { onRetry: () => void }) {
  const { t } = useTranslation();

  return (
    <div className="flex h-full flex-col items-center justify-center px-8 text-center">
      <div className="flex h-14 w-14 items-center justify-center rounded-2xl border border-[#c42b1c]/30 bg-[#c42b1c]/10 text-[#ff8a80]">
        <AlertTriangle size={24} strokeWidth={1.6} />
      </div>
      <h1 className="mt-4 font-display text-[22px] font-semibold text-white/90">
        {t("home.loadFailed")}
      </h1>
      <p className="mt-2 max-w-sm text-[12.5px] leading-relaxed text-white/40">
        {t("home.loadFailedHint")}
      </p>
      <button
        type="button"
        onClick={onRetry}
        className="mt-5 inline-flex h-9 items-center gap-2 rounded-lg bg-accent px-4 text-[12.5px] font-semibold text-white transition-colors hover:bg-accent-hover"
      >
        <RefreshCw size={14} />
        {t("home.retry")}
      </button>
    </div>
  );
}

export function HomePage() {
  const { t } = useTranslation();
  const status = useAppStore((state) => state.status);
  const refresh = useAppStore((state) => state.refresh);
  const instances = useAppStore((state) => state.instances);
  const activeInstanceId = useAppStore((state) => state.activeInstanceId);
  const selectInstance = useAppStore((state) => state.selectInstance);
  const deleteInstance = useAppStore((state) => state.deleteInstance);
  const launchInstance = useAppStore((state) => state.launchInstance);
  const setTab = useAppStore((state) => state.setTab);
  const showToast = useAppStore((state) => state.showToast);
  const account = useActiveAccount();
  const gameStates = useAppStore((state) => state.gameStates);
  const logs = useAppStore((state) => state.logs);
  const logInstanceId = useAppStore((state) => state.logInstanceId);
  const active = useActiveInstance();

  const [editing, setEditing] = useState<Instance | null>(null);
  const [logsOpen, setLogsOpen] = useState(false);

  // Close the edit dialog if the instance being edited disappears.
  useEffect(() => {
    if (editing && !instances.some((instance) => instance.id === editing.id)) {
      setEditing(null);
    }
  }, [editing, instances]);

  if (status === "idle" || status === "loading") return <HomeLoading />;
  if (status === "error") return <HomeError onRetry={() => void refresh()} />;

  const launch = (id: string) => {
    void launchInstance(id);
  };

  const handleDelete = async (id: string) => {
    const deleted = await deleteInstance(id);
    if (deleted) showToast(t("toast.instanceDeleted"), "success");
  };

  const handleSelect = (id: string) => {
    if (id === activeInstanceId) return;
    void selectInstance(id);
  };

  const activeState = active ? gameStates[active.id] : undefined;
  const logInstance = instances.find((instance) => instance.id === logInstanceId) ?? null;
  const logState = logInstanceId ? gameStates[logInstanceId] : undefined;
  const logRunning = logState === "running" || logState === "launching";

  return (
    <div className="mx-auto flex w-full max-w-[1180px] flex-col gap-5 px-7 py-6 xl:px-9">
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <h1 className="font-display text-[25px] font-semibold leading-tight text-white">
            {t("home.greeting", { name: account?.username ?? t("account.guest") })}
          </h1>
          <p className="mt-1 text-[12.5px] text-white/40">{t("home.subtitle")}</p>
        </div>

        {active && (
          <div className="flex items-center gap-2 rounded-full border border-white/[0.08] bg-white/[0.04] px-3 py-1.5">
            <span className="relative flex h-2 w-2">
              <span className="absolute inline-flex h-full w-full animate-ping rounded-full bg-emerald-400 opacity-60" />
              <span className="relative inline-flex h-2 w-2 rounded-full bg-emerald-400" />
            </span>
            <span className="text-[11px] text-white/40">{t("home.activeInstance")}</span>
            <span className="max-w-[180px] truncate text-[11.5px] font-medium text-white/85">
              {active.name}
            </span>
          </div>
        )}
      </header>

      <HeroCard
        instance={active}
        gameState={activeState}
        hasLogs={logs.length > 0}
        onPlay={() => active && launch(active.id)}
        onEdit={() => active && setEditing(active)}
        onShowLogs={() => setLogsOpen(true)}
        onOpenVersions={() => setTab("versions")}
      />

      <section>
        <div className="mb-3 flex items-end justify-between gap-3">
          <div>
            <h2 className="text-[14.5px] font-semibold text-white/90">
              {t("home.instances.title")}
            </h2>
            <p className="mt-0.5 text-[11.5px] text-white/35">
              {t("home.instances.subtitle")}
            </p>
          </div>
          <span
            className={cn(
              "rounded-full border border-white/[0.06] bg-white/[0.04] px-2 py-0.5 text-[10.5px] font-medium text-white/40",
              instances.length === 0 && "hidden",
            )}
          >
            {instances.length}
          </span>
        </div>

        {instances.length > 0 ? (
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2 xl:grid-cols-3">
            {instances.map((instance) => (
              <InstanceCard
                key={instance.id}
                instance={instance}
                isActive={instance.id === activeInstanceId}
                gameState={gameStates[instance.id]}
                onSelect={() => handleSelect(instance.id)}
                onPlay={() => launch(instance.id)}
                onEdit={() => setEditing(instance)}
                onDelete={() => void handleDelete(instance.id)}
              />
            ))}
          </div>
        ) : (
          <div className="flex flex-col items-center justify-center rounded-card border border-dashed border-white/[0.12] bg-white/[0.02] px-6 py-10 text-center">
            <p className="text-[13.5px] font-semibold text-white/70">
              {t("home.instances.empty")}
            </p>
            <p className="mt-1 text-[11.5px] text-white/35">{t("home.instances.emptyHint")}</p>
            <button
              type="button"
              onClick={() => setTab("versions")}
              className="mt-4 h-8 rounded-md bg-accent px-4 text-[12px] font-semibold text-white transition-colors hover:bg-accent-hover"
            >
              {t("nav.versions")}
            </button>
          </div>
        )}
      </section>

      <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
        <LastLaunchedCard
          lastLaunchedAt={active?.lastLaunchedAt ?? null}
          instanceName={active?.name ?? null}
        />
        <MemoryCard />
      </div>

      {editing && <EditInstanceDialog instance={editing} onClose={() => setEditing(null)} />}

      {logsOpen && (
        <LogViewerDialog
          title={logInstance?.name ?? t("logs.title")}
          running={logRunning}
          logs={logs}
          onClose={() => setLogsOpen(false)}
        />
      )}
    </div>
  );
}
