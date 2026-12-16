import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertTriangle, RefreshCw } from "lucide-react";
import i18n from "@/i18n";

interface ErrorBoundaryProps {
  children: ReactNode;
}

interface ErrorBoundaryState {
  error: Error | null;
}

/**
 * Catches render-time exceptions in the UI tree and shows a localized fallback
 * instead of a blank window. Used around the whole app and around the active
 * page, so shell controls (sidebar, titlebar) stay usable if only a page fails.
 */
export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    // Console only: never include account data or tokens here.
    console.error("Unhandled UI error", error, info.componentStack);
  }

  private handleReload = (): void => {
    window.location.reload();
  };

  render(): ReactNode {
    const { error } = this.state;
    if (!error) return this.props.children;

    return (
      <div
        role="alert"
        className="flex h-full min-h-[240px] w-full flex-col items-center justify-center bg-surface-base px-8 py-10 text-center text-white/90"
      >
        <div className="flex h-14 w-14 items-center justify-center rounded-2xl border border-[#c42b1c]/30 bg-[#c42b1c]/10 text-[#ff8a80]">
          <AlertTriangle size={24} strokeWidth={1.6} />
        </div>
        <h1 className="mt-4 font-display text-[20px] font-semibold text-white/90">
          {i18n.t("errors.boundary.title")}
        </h1>
        <p className="mt-2 max-w-md text-[12.5px] leading-relaxed text-white/40">
          {i18n.t("errors.boundary.description")}
        </p>
        <p className="mt-3 max-w-md select-text break-words rounded-md border border-white/[0.06] bg-white/[0.03] px-3 py-2 font-mono text-[11px] text-white/45">
          {error.message}
        </p>
        <button
          type="button"
          onClick={this.handleReload}
          className="mt-5 inline-flex h-9 items-center gap-2 rounded-lg bg-accent px-4 text-[12.5px] font-semibold text-white transition-colors hover:bg-accent-hover"
        >
          <RefreshCw size={14} />
          {i18n.t("errors.boundary.reload")}
        </button>
      </div>
    );
  }
}
