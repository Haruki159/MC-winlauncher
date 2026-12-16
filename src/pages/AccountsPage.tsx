import { useState } from "react";
import { useTranslation } from "react-i18next";
import {
  AlertTriangle,
  Check,
  Copy,
  ExternalLink,
  Eye,
  EyeOff,
  FlaskConical,
  Loader2,
  RefreshCw,
  Trash2,
  UserRound,
} from "lucide-react";
import { SteveAvatar } from "@/components/brand/SteveAvatar";
import { AccountTypeIcon } from "@/components/account/AccountTypeIcon";
import { openExternal } from "@/lib/external";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/store/appStore";
import { formatRelativeTime } from "@/lib/time";
import type { Account, DeviceCodeInfo } from "@/types";

type Tab = "microsoft" | "elyby" | "offline";

/** Vanilla Minecraft nickname rule for offline profiles. */
const OFFLINE_NICKNAME = /^[A-Za-z0-9_]{3,16}$/;

/** Localized error/message box used by both login panels. */
function AlertBox({ message }: { message: string | null }) {
  if (!message) return null;
  return (
    <div
      role="alert"
      className="flex items-start gap-2 rounded-lg border border-[#e05a4f]/30 bg-[#e05a4f]/10 p-3 text-[11.5px] leading-relaxed text-[#ff9d94]"
    >
      <AlertTriangle size={14} className="mt-0.5 shrink-0" />
      <span className="min-w-0 break-words">{message}</span>
    </div>
  );
}

function MicrosoftPanel({ onAdded }: { onAdded: () => void }) {
  const { t } = useTranslation();
  const microsoftStartLogin = useAppStore((state) => state.microsoftStartLogin);
  const microsoftCompleteLogin = useAppStore((state) => state.microsoftCompleteLogin);
  const microsoftCancelLogin = useAppStore((state) => state.microsoftCancelLogin);
  const showToast = useAppStore((state) => state.showToast);

  const [code, setCode] = useState<DeviceCodeInfo | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const handleStart = async () => {
    setError(null);
    const result = await microsoftStartLogin();
    if (result.ok && result.code) {
      setCode(result.code);
      setBusy(true);
      const completion = await microsoftCompleteLogin();
      setBusy(false);
      if (completion.ok) {
        showToast(t("toast.accountAdded"), "success");
        onAdded();
        setCode(null);
      } else {
        setError(completion.message ?? t("errors.unknown"));
        setCode(null);
      }
    } else {
      setError(result.message ?? t("errors.unknown"));
    }
  };

  const handleCancel = async () => {
    await microsoftCancelLogin();
    setCode(null);
    setBusy(false);
  };

  const copyCode = async () => {
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code.userCode);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable; the code is visible for typing anyway.
    }
  };

  if (code) {
    return (
      <div className="flex flex-col gap-3">
        <p className="text-[11.5px] leading-relaxed text-white/50">{t("accounts.ms.prompt")}</p>
        <div className="rounded-lg border border-[#0078D4]/30 bg-[#0078D4]/10 p-3 text-center">
          <div className="font-mono text-[26px] font-bold tracking-[0.35em] text-white">
            {code.userCode}
          </div>
          <a
            href={code.verificationUri}
            onClick={(event) => {
              event.preventDefault();
              openExternal(code.verificationUri);
            }}
            className="mt-1 inline-flex items-center gap-1.5 text-[12px] font-medium text-[#6fb6ec] hover:text-[#8cc8f2]"
          >
            <ExternalLink size={13} />
            {code.verificationUri.replace(/^https?:\/\//, "")}
          </a>
        </div>
        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={() => void copyCode()}
            className="flex h-9 items-center gap-2 rounded-md border border-white/[0.1] bg-white/[0.05] px-3 text-[12px] font-medium text-white/85 transition-colors hover:bg-white/[0.1]"
          >
            {copied ? <Check size={14} className="text-emerald-400" /> : <Copy size={14} />}
            {copied ? t("accounts.ms.copied") : t("accounts.ms.copy")}
          </button>
          <button
            type="button"
            onClick={() => openExternal(code.verificationUri)}
            className="flex h-9 items-center gap-2 rounded-md border border-white/[0.1] bg-white/[0.05] px-3 text-[12px] font-medium text-white/85 transition-colors hover:bg-white/[0.1]"
          >
            <ExternalLink size={14} />
            {t("accounts.ms.openLink")}
          </button>
          <button
            type="button"
            onClick={() => void handleCancel()}
            className="ml-auto flex h-9 items-center gap-2 rounded-md px-3 text-[12px] font-medium text-white/50 transition-colors hover:bg-white/[0.06] hover:text-white/85"
          >
            {t("accounts.ms.cancel")}
          </button>
        </div>
        <div className="flex items-center gap-2 text-[11.5px] text-white/45">
          <Loader2 size={13} className="animate-spin" />
          {t("accounts.ms.waiting")}
        </div>
      </div>
    );
  }

  return (
    <div className="flex flex-col gap-3">
      <p className="text-[11.5px] leading-relaxed text-white/50">{t("accounts.ms.description")}</p>
      <AlertBox message={error} />
      <button
        type="button"
        disabled={busy}
        onClick={() => void handleStart()}
        className="inline-flex h-9 items-center justify-center gap-2 rounded-md bg-accent px-4 text-[12.5px] font-semibold text-white transition-colors hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-60"
      >
        {busy ? <Loader2 size={14} className="animate-spin" /> : <FlaskConical size={14} />}
        {t("accounts.ms.signIn")}
      </button>
    </div>
  );
}

function ElyByPanel({ onAdded }: { onAdded: () => void }) {
  const { t } = useTranslation();
  const loginElyBy = useAppStore((state) => state.loginElyBy);
  const showToast = useAppStore((state) => state.showToast);

  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const canSubmit = username.trim().length > 0 && password.length > 0 && !busy;

  const handleSubmit = async () => {
    if (!canSubmit) return;
    setBusy(true);
    setError(null);
    const result = await loginElyBy(username, password);
    setBusy(false);
    if (result.ok) {
      showToast(t("toast.accountAdded"), "success");
      onAdded();
      setUsername("");
      setPassword("");
    } else {
      setError(result.message ?? t("errors.unknown"));
    }
  };

  const inputClass =
    "h-9 w-full rounded-md border border-white/[0.1] bg-[#181818] px-3 text-[13px] text-white/90 outline-none transition-colors placeholder:text-white/25 focus:border-[#0078D4] focus:ring-1 focus:ring-[#0078D4]/40";

  return (
    <div className="flex flex-col gap-3">
      <p className="text-[11.5px] leading-relaxed text-white/50">{t("accounts.elyby.description")}</p>
      <label className="flex flex-col gap-1.5">
        <span className="text-[11px] font-medium text-white/50">{t("accounts.elyby.username")}</span>
        <input
          value={username}
          onChange={(event) => setUsername(event.target.value)}
          placeholder={t("accounts.elyby.usernamePlaceholder")}
          autoComplete="username"
          disabled={busy}
          className={inputClass}
        />
      </label>
      <label className="flex flex-col gap-1.5">
        <span className="text-[11px] font-medium text-white/50">{t("accounts.elyby.password")}</span>
        <div className="relative">
          <input
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            placeholder="••••••••"
            type={showPassword ? "text" : "password"}
            autoComplete="current-password"
            disabled={busy}
            className={cn(inputClass, "pr-10")}
            onKeyDown={(event) => {
              if (event.key === "Enter") void handleSubmit();
            }}
          />
          <button
            type="button"
            onClick={() => setShowPassword((value) => !value)}
            aria-label={showPassword ? t("accounts.elyby.hidePassword") : t("accounts.elyby.showPassword")}
            className="absolute right-2 top-1/2 flex h-6 w-6 -translate-y-1/2 items-center justify-center rounded text-white/40 transition-colors hover:text-white/80"
          >
            {showPassword ? <EyeOff size={14} /> : <Eye size={14} />}
          </button>
        </div>
      </label>
      <AlertBox message={error} />
      <button
        type="button"
        disabled={!canSubmit}
        onClick={() => void handleSubmit()}
        className="inline-flex h-9 items-center justify-center gap-2 rounded-md bg-accent px-4 text-[12.5px] font-semibold text-white transition-colors hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-60"
      >
        {busy ? <Loader2 size={14} className="animate-spin" /> : <UserRound size={14} />}
        {busy ? t("accounts.elyby.signingIn") : t("accounts.elyby.submit")}
      </button>
      <p className="text-[10.5px] leading-relaxed text-white/30">{t("accounts.elyby.privacyNote")}</p>
    </div>
  );
}

function OfflinePanel({ onAdded }: { onAdded: () => void }) {
  const { t } = useTranslation();
  const addOfflineAccount = useAppStore((state) => state.addOfflineAccount);
  const showToast = useAppStore((state) => state.showToast);

  const [username, setUsername] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const name = username.trim();
  const canSubmit = name.length > 0 && !busy;

  const handleSubmit = async () => {
    if (!canSubmit) return;
    if (!OFFLINE_NICKNAME.test(name)) {
      setError(t("accounts.offline.invalid"));
      return;
    }
    setBusy(true);
    setError(null);
    const result = await addOfflineAccount(name);
    setBusy(false);
    if (result.ok) {
      showToast(t("toast.accountAdded"), "success");
      onAdded();
      setUsername("");
    } else {
      setError(result.message ?? t("errors.unknown"));
    }
  };

  const inputClass =
    "h-9 w-full rounded-md border border-white/[0.1] bg-[#181818] px-3 text-[13px] text-white/90 outline-none transition-colors placeholder:text-white/25 focus:border-[#0078D4] focus:ring-1 focus:ring-[#0078D4]/40";

  return (
    <div className="flex flex-col gap-3">
      <p className="text-[11.5px] leading-relaxed text-white/50">{t("accounts.offline.description")}</p>
      <label className="flex flex-col gap-1.5">
        <span className="text-[11px] font-medium text-white/50">{t("accounts.offline.nickname")}</span>
        <input
          value={username}
          onChange={(event) => setUsername(event.target.value)}
          placeholder={t("accounts.offline.nicknamePlaceholder")}
          autoComplete="off"
          spellCheck={false}
          maxLength={16}
          disabled={busy}
          className={inputClass}
          onKeyDown={(event) => {
            if (event.key === "Enter") void handleSubmit();
          }}
        />
      </label>
      <AlertBox message={error} />
      <button
        type="button"
        disabled={!canSubmit}
        onClick={() => void handleSubmit()}
        className="inline-flex h-9 items-center justify-center gap-2 rounded-md bg-accent px-4 text-[12.5px] font-semibold text-white transition-colors hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-60"
      >
        {busy ? <Loader2 size={14} className="animate-spin" /> : <UserRound size={14} />}
        {busy ? t("accounts.offline.adding") : t("accounts.offline.submit")}
      </button>
      <p className="text-[10.5px] leading-relaxed text-white/30">{t("accounts.offline.privacyNote")}</p>
    </div>
  );
}

function AccountCard({
  account,
  isActive,
  onSelect,
  onRefresh,
  onRemove,
  refreshing,
}: {
  account: Account;
  isActive: boolean;
  onSelect: () => void;
  onRefresh: () => void;
  onRemove: () => void;
  refreshing: boolean;
}) {
  const { t } = useTranslation();
  const [confirming, setConfirming] = useState(false);

  return (
    <div
      className={cn(
        "flex flex-col gap-3 rounded-card border p-4 transition-colors sm:flex-row sm:items-center",
        isActive
          ? "border-[#0078D4]/60 bg-[#242a30] ring-1 ring-inset ring-[#0078D4]/25"
          : "border-white/[0.08] bg-surface-card",
      )}
    >
      <div className="flex min-w-0 flex-1 items-center gap-3">
        <SteveAvatar className="h-11 w-11 shrink-0 rounded-lg ring-1 ring-white/10" />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <span className="truncate text-[14px] font-semibold text-white/90">
              {account.username}
            </span>
            {isActive && (
              <span className="rounded-full bg-[#0078D4]/20 px-2 py-[1px] text-[9.5px] font-semibold uppercase tracking-wide text-[#6fb6ec]">
                {t("accounts.active")}
              </span>
            )}
          </div>
          <div className="mt-1 flex items-center gap-1.5 text-[11px] text-white/40">
            <AccountTypeIcon type={account.type} className="h-2.5 w-2.5" />
            <span>{t(`account.${account.type}`)}</span>
            <span className="text-white/20">·</span>
            <span className="truncate font-mono text-[10.5px]">{account.uuid}</span>
          </div>
          {account.lastUsedAt ? (
            <div className="mt-0.5 text-[10.5px] text-white/30">
              {t("accounts.lastUsed", { time: formatRelativeTime(account.lastUsedAt, t) })}
            </div>
          ) : null}
        </div>
      </div>

      {confirming ? (
        <div className="flex shrink-0 items-center gap-2">
          <button
            type="button"
            onClick={() => {
              setConfirming(false);
              onRemove();
            }}
            className="h-8 rounded-md bg-[#c42b1c] px-3 text-[12px] font-semibold text-white transition-colors hover:bg-[#d13424]"
          >
            {t("accounts.delete")}
          </button>
          <button
            type="button"
            onClick={() => setConfirming(false)}
            className="h-8 rounded-md border border-white/[0.12] bg-white/[0.06] px-3 text-[12px] font-medium text-white/80 transition-colors hover:bg-white/[0.1]"
          >
            {t("editInstance.cancel")}
          </button>
        </div>
      ) : (
        <div className="flex shrink-0 items-center gap-1.5">
          {!isActive && (
            <button
              type="button"
              onClick={onSelect}
              className="h-8 rounded-md border border-white/[0.08] bg-white/[0.05] px-3 text-[12px] font-medium text-white/75 transition-colors hover:border-[#0078D4]/50 hover:bg-[#0078D4] hover:text-white"
            >
              {t("accounts.use")}
            </button>
          )}
          {account.type !== "offline" && (
            <button
              type="button"
              disabled={refreshing}
              onClick={onRefresh}
              aria-label={t("accounts.refresh")}
              title={t("accounts.refresh")}
              className="flex h-8 w-8 items-center justify-center rounded-md text-white/40 transition-colors hover:bg-white/[0.08] hover:text-white/90"
            >
              {refreshing ? <Loader2 size={14} className="animate-spin" /> : <RefreshCw size={14} />}
            </button>
          )}
          <button
            type="button"
            onClick={() => setConfirming(true)}
            aria-label={t("accounts.delete")}
            title={t("accounts.delete")}
            className="flex h-8 w-8 items-center justify-center rounded-md text-white/40 transition-colors hover:bg-[#c42b1c]/20 hover:text-[#ff8a80]"
          >
            <Trash2 size={14} />
          </button>
        </div>
      )}
    </div>
  );
}

export function AccountsPage() {
  const { t } = useTranslation();
  const accounts = useAppStore((state) => state.accounts);
  const activeAccountId = useAppStore((state) => state.activeAccountId);
  const setActiveAccount = useAppStore((state) => state.setActiveAccount);
  const removeAccount = useAppStore((state) => state.removeAccount);
  const refreshAccount = useAppStore((state) => state.refreshAccount);
  const showToast = useAppStore((state) => state.showToast);

  const [tab, setTab] = useState<Tab>("microsoft");
  const [refreshingId, setRefreshingId] = useState<string | null>(null);

  const handleRefresh = async (id: string) => {
    setRefreshingId(id);
    const result = await refreshAccount(id);
    setRefreshingId(null);
    if (result.ok) showToast(t("toast.accountRefreshed"), "success");
  };

  const handleRemove = async (id: string) => {
    const removed = await removeAccount(id);
    if (removed) showToast(t("toast.accountRemoved"), "success");
  };

  return (
    <div className="mx-auto flex w-full max-w-[1100px] flex-col gap-5 px-7 py-6 xl:px-9">
      <header>
        <h1 className="font-display text-[25px] font-semibold leading-tight text-white">
          {t("accounts.title")}
        </h1>
        <p className="mt-1 text-[12.5px] text-white/40">{t("accounts.subtitle")}</p>
      </header>

      <div className="grid grid-cols-1 items-start gap-4 lg:grid-cols-[minmax(0,1fr)_340px]">
        <section className="flex flex-col gap-3">
          {accounts.length === 0 ? (
            <div className="flex flex-col items-center justify-center rounded-card border border-dashed border-white/[0.12] bg-white/[0.02] px-6 py-12 text-center">
              <p className="text-[13.5px] font-semibold text-white/70">{t("accounts.empty")}</p>
              <p className="mt-1 max-w-sm text-[11.5px] text-white/35">{t("accounts.emptyHint")}</p>
            </div>
          ) : (
            accounts.map((account) => (
              <AccountCard
                key={account.id}
                account={account}
                isActive={account.id === activeAccountId}
                onSelect={() => void setActiveAccount(account.id)}
                onRefresh={() => void handleRefresh(account.id)}
                onRemove={() => void handleRemove(account.id)}
                refreshing={refreshingId === account.id}
              />
            ))
          )}
        </section>

        <aside className="flex flex-col rounded-card border border-white/[0.08] bg-surface-card p-5">
          <h2 className="font-display text-[15px] font-semibold text-white/90">
            {t("accounts.add.title")}
          </h2>
          <div className="mt-3 flex gap-1.5 rounded-lg bg-white/[0.04] p-1">
            {(["microsoft", "elyby", "offline"] as const).map((option) => (
              <button
                key={option}
                type="button"
                onClick={() => setTab(option)}
                className={cn(
                  "h-8 flex-1 rounded-md text-[12px] font-medium transition-colors",
                  tab === option
                    ? "bg-[#0078D4]/25 text-white ring-1 ring-inset ring-[#0078D4]/40"
                    : "text-white/50 hover:text-white/85",
                )}
              >
                {t(`accounts.add.${option}`)}
              </button>
            ))}
          </div>
          <div className="mt-4">
            {tab === "microsoft" ? (
              <MicrosoftPanel onAdded={() => undefined} />
            ) : tab === "elyby" ? (
              <ElyByPanel onAdded={() => undefined} />
            ) : (
              <OfflinePanel onAdded={() => undefined} />
            )}
          </div>
        </aside>
      </div>
    </div>
  );
}