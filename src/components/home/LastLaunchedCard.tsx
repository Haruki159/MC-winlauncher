import { History } from "lucide-react";
import { useTranslation } from "react-i18next";
import { formatRelativeTime } from "@/lib/time";

interface LastLaunchedCardProps {
  lastLaunchedAt: number | null;
  instanceName: string | null;
}

export function LastLaunchedCard({ lastLaunchedAt, instanceName }: LastLaunchedCardProps) {
  const { t } = useTranslation();

  return (
    <div className="flex items-center gap-4 rounded-card border border-white/[0.08] bg-surface-card p-5">
      <div className="flex h-11 w-11 shrink-0 items-center justify-center rounded-xl border border-white/[0.06] bg-white/[0.04] text-white/55">
        <History size={19} strokeWidth={1.7} />
      </div>
      <div className="min-w-0">
        <div className="text-[10.5px] font-medium uppercase tracking-[0.14em] text-white/35">
          {t("home.lastLaunched.title")}
        </div>
        <div className="mt-1 truncate text-[19px] font-semibold leading-tight text-white/90">
          {formatRelativeTime(lastLaunchedAt, t)}
        </div>
        <div className="mt-0.5 truncate text-[11.5px] text-white/35">
          {instanceName ?? t("home.lastLaunched.instance")}
        </div>
      </div>
    </div>
  );
}
