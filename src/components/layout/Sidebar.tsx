import { useTranslation } from "react-i18next";
import { Boxes, ChevronRight, Home, Layers, Puzzle, UserRound, Users } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { BrandMark } from "@/components/brand/BrandMark";
import { SteveAvatar } from "@/components/brand/SteveAvatar";
import { AccountTypeIcon } from "@/components/account/AccountTypeIcon";
import { useActiveAccount, useAppStore } from "@/store/appStore";
import { SUPPORTED_LANGUAGES, setLanguage, type Language } from "@/i18n";
import { cn } from "@/lib/utils";
import type { TabId } from "@/types";

interface NavItem {
  id: TabId;
  icon: LucideIcon;
  labelKey: string;
}

const NAV_ITEMS: NavItem[] = [
  { id: "home", icon: Home, labelKey: "nav.home" },
  { id: "modpacks", icon: Boxes, labelKey: "nav.modpacks" },
  { id: "versions", icon: Layers, labelKey: "nav.versions" },
  { id: "mods", icon: Puzzle, labelKey: "nav.mods" },
  { id: "accounts", icon: Users, labelKey: "nav.accounts" },
];

export function Sidebar() {
  const { t, i18n } = useTranslation();
  const tab = useAppStore((state) => state.tab);
  const setTab = useAppStore((state) => state.setTab);
  const account = useActiveAccount();

  return (
    <aside className="flex w-[228px] shrink-0 flex-col border-r border-white/[0.06] bg-[#1c1c1c] px-3 pb-3 pt-4">
      <div className="flex items-center gap-2 px-2 pb-5">
        <BrandMark className="h-7 w-7" />
        <div className="leading-tight">
          <div className="text-[13px] font-semibold text-white/90">{t("app.name")}</div>
          <div className="text-[10px] text-white/35">{t("app.tagline")}</div>
        </div>
      </div>

      <nav className="flex flex-col gap-1" aria-label={t("app.name")}>
        {NAV_ITEMS.map(({ id, icon: Icon, labelKey }) => {
          const isActive = tab === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => setTab(id)}
              aria-current={isActive ? "page" : undefined}
              className={cn(
                "group flex w-full items-center gap-3 rounded-lg px-3 py-2.5 text-[13px] font-medium transition-all duration-150",
                isActive
                  ? "bg-gradient-to-r from-[#0a7ad1] to-[#0067b8] text-white shadow-[0_6px_18px_-8px_rgba(0,120,212,0.9)] ring-1 ring-inset ring-white/10"
                  : "text-white/60 hover:bg-white/[0.06] hover:text-white/90",
              )}
            >
              <Icon
                size={17}
                strokeWidth={1.8}
                className={cn(
                  "shrink-0 transition-colors",
                  isActive ? "text-white" : "text-white/45 group-hover:text-white/80",
                )}
              />
              <span className="truncate">{t(labelKey)}</span>
              {isActive && <span className="ml-auto h-1.5 w-1.5 rounded-full bg-white/80" />}
            </button>
          );
        })}
      </nav>

      <div className="mt-auto flex flex-col gap-2 pt-4">
        <div className="flex items-center justify-between px-2 py-1">
          <span className="text-[11px] font-medium text-white/35">{t("language.label")}</span>
          <div className="flex rounded-md border border-white/[0.06] bg-white/[0.05] p-[2px]">
            {SUPPORTED_LANGUAGES.map((language: Language) => {
              const isActive = i18n.language.startsWith(language);
              return (
                <button
                  key={language}
                  type="button"
                  onClick={() => void setLanguage(language)}
                  aria-pressed={isActive}
                  className={cn(
                    "rounded px-2 py-[2px] text-[10.5px] font-semibold uppercase tracking-wide transition-colors",
                    isActive
                      ? "bg-white/[0.14] text-white shadow-sm"
                      : "text-white/40 hover:text-white/80",
                  )}
                >
                  {language}
                </button>
              );
            })}
          </div>
        </div>

        <button
          type="button"
          onClick={() => setTab("accounts")}
          title={t("account.manage")}
          className="flex w-full items-center gap-2.5 rounded-xl border border-white/[0.08] bg-white/[0.04] p-2.5 text-left transition-colors hover:border-white/[0.14] hover:bg-white/[0.07]"
        >
          {account ? (
            <>
              <SteveAvatar className="h-9 w-9 shrink-0 rounded-md ring-1 ring-white/10" />
              <div className="min-w-0 flex-1">
                <div className="truncate text-[12.5px] font-semibold text-white/90">
                  {account.username}
                </div>
                <div className="mt-0.5 flex items-center gap-1.5 text-[10.5px] text-white/40">
                  <AccountTypeIcon type={account.type} className="h-2.5 w-2.5" />
                  <span>{t(`account.${account.type}`)}</span>
                </div>
              </div>
            </>
          ) : (
            <>
              <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-md bg-white/[0.05] text-white/45 ring-1 ring-white/10">
                <UserRound size={16} />
              </div>
              <div className="min-w-0 flex-1">
                <div className="truncate text-[12.5px] font-semibold text-white/90">
                  {t("account.none")}
                </div>
                <div className="mt-0.5 text-[10.5px] text-white/40">{t("account.signIn")}</div>
              </div>
            </>
          )}
          <ChevronRight size={14} className="shrink-0 text-white/25" />
        </button>
      </div>
    </aside>
  );
}
