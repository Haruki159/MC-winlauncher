import { useEffect, useState } from "react";
import { AlertTriangle, Download, Loader2, RefreshCw } from "lucide-react";
import { useTranslation } from "react-i18next";
import i18n from "@/i18n";
import { api } from "@/lib/api";
import { localizeAppError } from "@/lib/errors";
import { cn, formatLoader } from "@/lib/utils";
import { useAppStore } from "@/store/appStore";
import type { LoaderId, LoaderVersionInfo, VersionSummary } from "@/types";

const LOADER_OPTIONS: LoaderId[] = ["vanilla", "fabric", "forge", "neoforge", "quilt"];

type LoadersStatus = "idle" | "loading" | "ready" | "error";

interface CreateInstancePanelProps {
  version: VersionSummary | null;
  onCreated: () => void;
}

/**
 * Right-hand panel of the Versions tab: names the new instance, picks a loader
 * (and its version) and runs `createAndInstallInstance` from the store.
 */
export function CreateInstancePanel({ version, onCreated }: CreateInstancePanelProps) {
  const { t } = useTranslation();
  const createAndInstallInstance = useAppStore((state) => state.createAndInstallInstance);
  const showToast = useAppStore((state) => state.showToast);
  const progress = useAppStore((state) => state.progress);

  const [loader, setLoader] = useState<LoaderId>("fabric");
  const [loaderVersions, setLoaderVersions] = useState<LoaderVersionInfo[]>([]);
  const [loaderVersion, setLoaderVersion] = useState("");
  const [loadersStatus, setLoadersStatus] = useState<LoadersStatus>("idle");
  const [loadersError, setLoadersError] = useState<string | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [instanceName, setInstanceName] = useState("");
  const [nameEdited, setNameEdited] = useState(false);
  const [creating, setCreating] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  const versionId = version?.id ?? null;
  const defaultName = version ? `${formatLoader(loader)} ${version.id}` : "";

  // A new version or loader resets the suggested name and any previous error.
  useEffect(() => {
    setNameEdited(false);
    setErrorMessage(null);
  }, [versionId, loader]);

  useEffect(() => {
    if (!nameEdited) setInstanceName(defaultName);
  }, [defaultName, nameEdited]);

  // Load loader versions for the current selection (vanilla needs none).
  useEffect(() => {
    if (!versionId) {
      setLoaderVersions([]);
      setLoaderVersion("");
      setLoadersStatus("idle");
      setLoadersError(null);
      return;
    }
    if (loader === "vanilla") {
      setLoaderVersions([]);
      setLoaderVersion("");
      setLoadersStatus("ready");
      setLoadersError(null);
      return;
    }

    let cancelled = false;
    setLoadersStatus("loading");
    setLoaderVersions([]);
    setLoaderVersion("");
    setLoadersError(null);

    api
      .listLoaderVersions(versionId, loader)
      .then((list) => {
        if (cancelled) return;
        setLoaderVersions(list);
        const preferred = list.find((entry) => entry.recommended) ?? list[0];
        setLoaderVersion(preferred?.version ?? "");
        setLoadersStatus("ready");
      })
      .catch((error: unknown) => {
        if (cancelled) return;
        setLoadersStatus("error");
        setLoadersError(localizeAppError(error, i18n.t));
      });

    return () => {
      cancelled = true;
    };
  }, [versionId, loader, reloadToken]);

  const trimmedName = instanceName.trim();
  const loaderReady =
    loader === "vanilla" || (loadersStatus === "ready" && loaderVersion.length > 0);
  const canCreate = version !== null && trimmedName.length > 0 && loaderReady && !creating;

  const percent =
    progress && progress.total !== null && progress.total > 0
      ? Math.min(100, Math.round((progress.current / progress.total) * 100))
      : null;
  const stageLabel = progress ? t(`progress.${progress.stage}`) : t("versions.panel.installing");

  const handleCreate = async () => {
    if (!version || !canCreate) return;

    setCreating(true);
    setErrorMessage(null);
    const result = await createAndInstallInstance({
      name: trimmedName,
      mcVersion: version.id,
      loader,
      loaderVersion: loader === "vanilla" ? "" : loaderVersion,
    });
    setCreating(false);

    if (result.ok) {
      showToast(t("versions.created", { name: trimmedName }));
      onCreated();
    } else {
      setErrorMessage(result.message ?? t("errors.unknown"));
    }
  };

  if (!version) {
    return (
      <aside className="flex w-[320px] shrink-0 flex-col rounded-card border border-white/[0.08] bg-surface-card p-5">
        <h2 className="font-display text-[15px] font-semibold text-white/90">
          {t("versions.panel.title")}
        </h2>
        <p className="mt-3 text-[12.5px] leading-relaxed text-white/40">
          {t("versions.panel.noVersion")}
        </p>
      </aside>
    );
  }

  const typeLabel = t(`versions.types.${version.type}`, { defaultValue: version.type });

  return (
    <aside className="flex w-[320px] shrink-0 flex-col overflow-y-auto rounded-card border border-white/[0.08] bg-surface-card p-5">
      <div className="flex items-center justify-between gap-2">
        <h2 className="font-display text-[15px] font-semibold text-white/90">
          {t("versions.panel.title")}
        </h2>
        <span className="shrink-0 rounded-md border border-white/[0.08] bg-white/[0.04] px-2 py-0.5 text-[10.5px] font-medium text-white/50">
          {typeLabel}
        </span>
      </div>

      <div className="mt-3 rounded-lg border border-white/[0.06] bg-white/[0.03] px-3 py-2.5">
        <div className="text-[10px] font-medium uppercase tracking-[0.14em] text-white/30">
          {t("versions.panel.selected")}
        </div>
        <div className="mt-0.5 truncate text-[17px] font-semibold text-white/90">{version.id}</div>
      </div>

      <div className="mt-4 flex flex-col gap-4">
        <label className="flex flex-col gap-1.5">
          <span className="text-[11.5px] font-medium text-white/50">
            {t("versions.panel.name")}
          </span>
          <input
            value={instanceName}
            onChange={(event) => {
              setInstanceName(event.target.value);
              setNameEdited(true);
            }}
            placeholder={t("versions.panel.namePlaceholder")}
            disabled={creating}
            maxLength={64}
            aria-invalid={trimmedName.length === 0}
            className="h-9 rounded-md border border-white/[0.1] bg-[#181818] px-3 text-[13px] text-white/90 outline-none transition-colors placeholder:text-white/25 focus:border-[#0078D4] focus:ring-1 focus:ring-[#0078D4]/40 disabled:opacity-50"
          />
          {trimmedName.length === 0 && (
            <span className="text-[11px] text-[#ff8a80]">{t("versions.panel.missingName")}</span>
          )}
        </label>

        <div className="flex flex-col gap-1.5">
          <span className="text-[11.5px] font-medium text-white/50">
            {t("versions.panel.loader")}
          </span>
          <div
            className="grid grid-cols-3 gap-1.5"
            role="group"
            aria-label={t("versions.panel.loader")}
          >
            {LOADER_OPTIONS.map((option) => {
              const active = option === loader;
              return (
                <button
                  key={option}
                  type="button"
                  disabled={creating}
                  aria-pressed={active}
                  onClick={() => setLoader(option)}
                  className={cn(
                    "h-8 rounded-md border text-[11.5px] font-medium transition-colors disabled:opacity-50",
                    active
                      ? "border-[#0078D4]/60 bg-[#0078D4]/20 text-white ring-1 ring-inset ring-[#0078D4]/30"
                      : "border-white/[0.08] bg-white/[0.04] text-white/60 hover:border-white/[0.16] hover:bg-white/[0.07] hover:text-white/90",
                  )}
                >
                  {formatLoader(option)}
                </button>
              );
            })}
          </div>
        </div>

        {loader !== "vanilla" && (
          <div className="flex flex-col gap-1.5">
            <span className="text-[11.5px] font-medium text-white/50">
              {t("versions.panel.loaderVersion")}
            </span>

            {loadersStatus === "loading" && (
              <div className="flex h-9 items-center gap-2 rounded-md border border-white/[0.08] bg-[#181818] px-3 text-[12px] text-white/40">
                <Loader2 size={13} className="animate-spin" />
                {t("versions.panel.loadingLoaders")}
              </div>
            )}

            {loadersStatus === "error" && (
              <div className="flex items-center justify-between gap-2 rounded-md border border-[#e05a4f]/30 bg-[#e05a4f]/10 px-3 py-2 text-[11.5px] text-[#ff8a80]">
                <span className="min-w-0 break-words">
                  {loadersError ?? t("versions.panel.loadersFailed")}
                </span>
                <button
                  type="button"
                  onClick={() => setReloadToken((value) => value + 1)}
                  className="flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 font-medium transition-colors hover:bg-white/[0.08]"
                >
                  <RefreshCw size={11} />
                  {t("versions.retry")}
                </button>
              </div>
            )}

            {loadersStatus === "ready" && loaderVersions.length === 0 && (
              <div className="rounded-md border border-amber-400/25 bg-amber-400/10 px-3 py-2 text-[11.5px] leading-relaxed text-amber-200/90">
                {t("versions.panel.noLoaders")}
              </div>
            )}

            {loadersStatus === "ready" && loaderVersions.length > 0 && (
              <select
                value={loaderVersion}
                onChange={(event) => setLoaderVersion(event.target.value)}
                disabled={creating}
                aria-label={t("versions.panel.loaderVersion")}
                className="h-9 rounded-md border border-white/[0.1] bg-[#181818] px-2.5 text-[12.5px] text-white/90 outline-none transition-colors focus:border-[#0078D4] focus:ring-1 focus:ring-[#0078D4]/40 disabled:opacity-50"
              >
                {loaderVersions.map((entry) => (
                  <option key={entry.version} value={entry.version} className="bg-[#1b1b1b]">
                    {entry.label ?? entry.version}
                    {entry.recommended ? ` · ${t("versions.panel.recommended")}` : ""}
                  </option>
                ))}
              </select>
            )}
          </div>
        )}

        {creating && (
          <div className="rounded-lg border border-[#0078D4]/25 bg-[#0078D4]/10 p-3">
            <div className="flex items-center gap-2 text-[12px] font-medium text-[#8cc8f2]">
              <Loader2 size={13} className="shrink-0 animate-spin" />
              <span className="truncate">{stageLabel}</span>
              {percent !== null && (
                <span className="ml-auto shrink-0 tabular-nums text-white/60">{percent}%</span>
              )}
            </div>
            <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-white/[0.08]">
              <div
                className={cn(
                  "h-full rounded-full bg-gradient-to-r from-[#0a84e0] to-[#22d3ee] transition-[width] duration-200",
                  percent === null && "animate-pulse-soft",
                )}
                style={{ width: percent !== null ? `${Math.max(3, percent)}%` : "35%" }}
              />
            </div>
          </div>
        )}

        {errorMessage && (
          <div
            role="alert"
            className="flex items-start gap-2 rounded-lg border border-[#e05a4f]/30 bg-[#e05a4f]/10 p-3 text-[11.5px] leading-relaxed text-[#ff9d94]"
          >
            <AlertTriangle size={14} className="mt-0.5 shrink-0" />
            <span className="min-w-0 break-words">{errorMessage}</span>
          </div>
        )}

        <button
          type="button"
          onClick={() => void handleCreate()}
          disabled={!canCreate}
          className="inline-flex h-10 w-full items-center justify-center gap-2 rounded-lg bg-accent px-4 text-[13px] font-semibold text-white shadow-[0_8px_20px_-8px_rgba(0,120,212,0.95)] transition-colors hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-50 disabled:shadow-none"
        >
          {creating ? <Loader2 size={15} className="animate-spin" /> : <Download size={15} />}
          {creating ? t("versions.panel.installing") : t("versions.panel.submit")}
        </button>

        <p className="text-[10.5px] leading-relaxed text-white/30">{t("versions.panel.note")}</p>
      </div>
    </aside>
  );
}
