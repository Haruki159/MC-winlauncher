import { useEffect, type ComponentType } from "react";
import { Titlebar } from "@/components/layout/Titlebar";
import { Sidebar } from "@/components/layout/Sidebar";
import { ProgressStrip } from "@/components/layout/ProgressStrip";
import { Toast } from "@/components/ui/Toast";
import { HomePage } from "@/pages/HomePage";
import { ModpacksPage } from "@/pages/ModpacksPage";
import { VersionsPage } from "@/pages/VersionsPage";
import { ModsPage } from "@/pages/ModsPage";
import { AccountsPage } from "@/pages/AccountsPage";
import { ErrorBoundary } from "@/components/common/ErrorBoundary";
import { useAppStore } from "@/store/appStore";
import { cn } from "@/lib/utils";
import type { TabId } from "@/types";

const PAGES: Record<TabId, ComponentType> = {
  home: HomePage,
  modpacks: ModpacksPage,
  versions: VersionsPage,
  mods: ModsPage,
  accounts: AccountsPage,
};

export default function App() {
  const tab = useAppStore((state) => state.tab);
  const isMaximized = useAppStore((state) => state.isMaximized);
  const bootstrap = useAppStore((state) => state.bootstrap);
  const Page = PAGES[tab];

  // Loads settings + instances from the Rust core (or the dev backend in a browser).
  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  return (
    <div
      className={cn(
        "flex h-full w-full flex-col overflow-hidden bg-surface-base text-white/90",
        isMaximized
          ? "rounded-none"
          : "rounded-[10px] border border-white/[0.1] shadow-[0_24px_60px_-20px_rgba(0,0,0,0.85)]",
      )}
    >
      <Titlebar />
      <ProgressStrip />

      <div className="flex min-h-0 flex-1">
        <Sidebar />
        <main className="relative min-w-0 flex-1 overflow-y-auto">
          <ErrorBoundary key={tab}>
            <div className="page-enter h-full">
              <Page />
            </div>
          </ErrorBoundary>
        </main>
      </div>

      <Toast />
    </div>
  );
}
