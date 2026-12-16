import { useEffect, useMemo } from "react";
import { Copy, Minus, Square, X } from "lucide-react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import { BrandMark } from "@/components/brand/BrandMark";
import { useAppStore } from "@/store/appStore";
import { isTauri } from "@/lib/tauri";
import { cn } from "@/lib/utils";

interface WindowButtonProps {
  label: string;
  onClick: () => void;
  danger?: boolean;
  children: React.ReactNode;
}

function WindowButton({ label, onClick, danger = false, children }: WindowButtonProps) {
  return (
    <button
      type="button"
      aria-label={label}
      title={label}
      onClick={onClick}
      className={cn(
        "flex h-full w-[46px] items-center justify-center text-white/70 transition-colors duration-150",
        danger
          ? "hover:bg-[#c42b1c] hover:text-white active:bg-[#b1261a]"
          : "hover:bg-white/[0.08] hover:text-white active:bg-white/[0.04]",
      )}
    >
      {children}
    </button>
  );
}

export function Titlebar() {
  const { t } = useTranslation();
  const isMaximized = useAppStore((state) => state.isMaximized);
  const setMaximized = useAppStore((state) => state.setMaximized);

  const appWindow = useMemo(() => (isTauri() ? getCurrentWindow() : null), []);

  useEffect(() => {
    if (!appWindow) return;

    let disposed = false;
    let unlisten: (() => void) | undefined;

    void (async () => {
      const maximized = await appWindow.isMaximized();
      if (!disposed) setMaximized(maximized);

      unlisten = await appWindow.onResized(async () => {
        const next = await appWindow.isMaximized();
        setMaximized(next);
      });
    })();

    return () => {
      disposed = true;
      unlisten?.();
    };
  }, [appWindow, setMaximized]);

  const handleToggleMaximize = () => {
    if (!appWindow) return;
    void (async () => {
      await appWindow.toggleMaximize();
      setMaximized(await appWindow.isMaximized());
    })();
  };

  return (
    <header
      data-tauri-drag-region="deep"
      className="relative z-20 flex h-9 shrink-0 items-center justify-between border-b border-white/[0.06] bg-[#1b1b1b] pl-3"
    >
      <div className="flex select-none items-center gap-2">
        <BrandMark className="h-[18px] w-[18px] shadow-sm" />
        <span className="text-[12.5px] font-semibold tracking-tight text-white/85">
          {t("app.name")}
        </span>
        <span className="rounded-[4px] border border-white/[0.06] bg-white/[0.05] px-1.5 py-[1px] text-[9.5px] font-medium leading-4 text-white/40">
          {t("app.version", { version: __APP_VERSION__ })}
        </span>
      </div>

      <div className="flex h-full items-stretch">
        <WindowButton
          label={t("titlebar.minimize")}
          onClick={() => void appWindow?.minimize()}
        >
          <Minus size={14} strokeWidth={1.6} />
        </WindowButton>
        <WindowButton
          label={isMaximized ? t("titlebar.restore") : t("titlebar.maximize")}
          onClick={handleToggleMaximize}
        >
          {isMaximized ? (
            <Copy size={12} strokeWidth={1.6} />
          ) : (
            <Square size={11} strokeWidth={1.6} />
          )}
        </WindowButton>
        <WindowButton
          label={t("titlebar.close")}
          danger
          onClick={() => void appWindow?.close()}
        >
          <X size={15} strokeWidth={1.6} />
        </WindowButton>
      </div>
    </header>
  );
}
