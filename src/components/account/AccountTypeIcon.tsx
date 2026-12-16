import { UserRound } from "lucide-react";
import type { AccountType } from "@/types";
import { cn } from "@/lib/utils";

/** Small brand mark for the account type (Microsoft four squares / Ely.by / offline). */
export function AccountTypeIcon({
  type,
  className,
}: {
  type: AccountType;
  className?: string;
}) {
  if (type === "microsoft") {
    return (
      <svg viewBox="0 0 12 12" className={className} aria-hidden="true">
        <rect x="0" y="0" width="5.4" height="5.4" fill="#F25022" />
        <rect x="6.6" y="0" width="5.4" height="5.4" fill="#7FBA00" />
        <rect x="0" y="6.6" width="5.4" height="5.4" fill="#00A4EF" />
        <rect x="6.6" y="6.6" width="5.4" height="5.4" fill="#FFB900" />
      </svg>
    );
  }

  if (type === "offline") {
    return <UserRound className={cn("shrink-0 text-white/55", className)} aria-hidden="true" />;
  }

  return (
    <span
      className={cn(
        "flex items-center justify-center rounded-[3px] bg-[#3a3a3a] font-bold leading-none text-white/75",
        className,
      )}
    >
      E
    </span>
  );
}
