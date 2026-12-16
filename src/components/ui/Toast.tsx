import { AlertTriangle, CheckCircle2, Info, X } from "lucide-react";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/store/appStore";
import { cn } from "@/lib/utils";
import type { ToastVariant } from "@/types";

const ICONS = {
  info: Info,
  success: CheckCircle2,
  error: AlertTriangle,
} as const;

const ICON_STYLES: Record<ToastVariant, string> = {
  info: "bg-[#0078D4]/20 text-[#6fb6ec]",
  success: "bg-emerald-500/20 text-emerald-300",
  error: "bg-[#c42b1c]/25 text-[#ff8a80]",
};

/** Auto-dismiss delays (ms): errors stay a little longer so they can be read. */
const DISMISS_DELAY: Record<ToastVariant, number> = {
  info: 3600,
  success: 3600,
  error: 5200,
};

export function Toast() {
  const { t } = useTranslation();
  const toast = useAppStore((state) => state.toast);
  const dismissToast = useAppStore((state) => state.dismissToast);

  useEffect(() => {
    if (!toast) return;
    const timer = window.setTimeout(dismissToast, DISMISS_DELAY[toast.variant]);
    return () => window.clearTimeout(timer);
  }, [toast, dismissToast]);

  if (!toast) return null;

  const Icon = ICONS[toast.variant];

  return (
    <div className="pointer-events-none fixed bottom-4 right-4 z-[60]">
      <div
        key={toast.id}
        role={toast.variant === "error" ? "alert" : "status"}
        aria-live={toast.variant === "error" ? "assertive" : "polite"}
        className={cn(
          "pointer-events-auto flex max-w-[360px] animate-fade-in items-center gap-3 rounded-xl border bg-[#2a2a2a]/95 py-2.5 pl-3 pr-2 shadow-flyout backdrop-blur",
          toast.variant === "error" ? "border-[#ff8a80]/25" : "border-white/[0.1]",
        )}
      >
        <span
          className={cn(
            "flex h-6 w-6 shrink-0 items-center justify-center rounded-full",
            ICON_STYLES[toast.variant],
          )}
        >
          <Icon size={13} />
        </span>
        <p className="max-w-[280px] break-words text-[12px] leading-snug text-white/85">
          {toast.message}
        </p>
        <button
          type="button"
          onClick={dismissToast}
          aria-label={t("common.dismiss")}
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md text-white/35 transition-colors hover:bg-white/[0.08] hover:text-white/80"
        >
          <X size={12} />
        </button>
      </div>
    </div>
  );
}
