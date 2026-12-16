import { useEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { Check, Copy, FolderOpen, ScrollText, Terminal, X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { cn } from "@/lib/utils";
import { revealDataFolder } from "@/lib/external";
import { useDialogFocus } from "@/lib/useDialogFocus";
import type { GameLogEvent } from "@/types";

interface LogViewerDialogProps {
  title: string;
  running: boolean;
  logs: GameLogEvent[];
  onClose: () => void;
}

interface DisplayLine {
  stream: GameLogEvent["stream"];
  text: string;
}

const LOG4J_MESSAGE = /<log4j:Message><!\[CDATA\[([\s\S]*?)\]\]><\/log4j:Message>/;
const LOG4J_BOILERPLATE = /^\s*(<\?xml|<\/?log4j:EventSet\b|<\/?log4j:Properties\b|<\/?log4j:Event\b|<\/?log4j:Message\b|<\/?log4j:Throwable\b)/;

/**
 * Old Minecraft versions (<= 1.12.2) configure log4j's console appender with
 * XMLLayout, so stdout arrives as multi-line XML events. Collapse them into
 * readable `[thread/LEVEL] message` lines; everything else passes through.
 */
function normalizeLogs(logs: GameLogEvent[]): DisplayLine[] {
  const output: DisplayLine[] = [];
  let prefix = "";

  for (const log of logs) {
    const raw = log.line;

    if (raw.includes("<log4j:Event")) {
      const level = raw.match(/\blevel="([^"]*)"/)?.[1] ?? "INFO";
      const thread = raw.match(/\bthread="([^"]*)"/)?.[1] ?? "";
      prefix = thread ? `[${thread}/${level}] ` : `[${level}] `;
      continue;
    }

    const message = raw.match(LOG4J_MESSAGE);
    if (message) {
      output.push({ stream: log.stream, text: `${prefix}${message[1]}` });
      prefix = "";
      continue;
    }

    if (LOG4J_BOILERPLATE.test(raw)) continue;

    if (raw.includes("<log4j:Message>")) {
      // Message split across several lines: keep whatever text is present.
      output.push({ stream: log.stream, text: `${prefix}${raw}` });
      continue;
    }

    output.push({ stream: log.stream, text: raw.length > 0 ? raw : " " });
  }

  return output;
}

/** Modal console that shows streamed stdout/stderr of the latest game session. */
export function LogViewerDialog({ title, running, logs, onClose }: LogViewerDialogProps) {
  const { t } = useTranslation();
  const scrollRef = useRef<HTMLDivElement>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const lines = useMemo(() => normalizeLogs(logs), [logs]);
  const [copied, setCopied] = useState(false);
  useDialogFocus(dialogRef, onClose);

  const copyLog = async () => {
    try {
      await navigator.clipboard.writeText(lines.map((line) => line.text).join("\n"));
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      // Clipboard may be unavailable; the log stays visible and selectable.
    }
  };

  // Keep the newest line in view as output streams in.
  useEffect(() => {
    const element = scrollRef.current;
    if (element) element.scrollTop = element.scrollHeight;
  }, [lines.length]);

  const errorCount = logs.filter((log) => log.stream === "stderr").length;

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-6 backdrop-blur-[2px]"
      onMouseDown={onClose}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="log-viewer-title"
        onMouseDown={(event) => event.stopPropagation()}
        className="flex h-[min(620px,78vh)] w-full max-w-[860px] animate-fade-in flex-col overflow-hidden rounded-card border border-white/[0.1] bg-[#1b1b1b] shadow-flyout"
      >
        <div className="flex items-center gap-3 border-b border-white/[0.07] px-4 py-3">
          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-white/[0.06] bg-white/[0.04] text-white/60">
            <Terminal size={15} strokeWidth={1.8} />
          </div>
          <div className="min-w-0 flex-1">
            <h2
              id="log-viewer-title"
              className="flex items-center gap-2 truncate text-[13.5px] font-semibold text-white/90"
            >
              <span className="truncate">{title}</span>
              {running && (
                <span className="inline-flex shrink-0 items-center gap-1.5 rounded-full bg-emerald-400/15 px-2 py-[1px] text-[9.5px] font-semibold uppercase tracking-wide text-emerald-300">
                  <span className="h-1.5 w-1.5 animate-pulse rounded-full bg-emerald-400" />
                  {t("logs.live")}
                </span>
              )}
            </h2>
            <p className="mt-0.5 text-[10.5px] text-white/35">
              {t("logs.lineCount", { count: lines.length })}
              {errorCount > 0 ? ` · ${t("logs.stderrCount", { count: errorCount })}` : ""}
            </p>
          </div>
          <div className="flex shrink-0 items-center gap-1">
            <button
              type="button"
              onClick={() => void copyLog()}
              disabled={lines.length === 0}
              aria-label={t("logs.copy")}
              title={copied ? t("logs.copied") : t("logs.copy")}
              className="flex h-7 items-center gap-1.5 rounded-md px-2 text-[11px] font-medium text-white/50 transition-colors hover:bg-white/[0.08] hover:text-white/90 disabled:cursor-default disabled:opacity-30 disabled:hover:bg-transparent"
            >
              {copied ? (
                <Check size={13} className="text-emerald-400" />
              ) : (
                <Copy size={13} />
              )}
              <span className="hidden sm:inline">
                {copied ? t("logs.copied") : t("logs.copy")}
              </span>
            </button>
            <button
              type="button"
              onClick={() => void revealDataFolder()}
              aria-label={t("logs.openFolder")}
              title={t("logs.openFolder")}
              className="flex h-7 w-7 items-center justify-center rounded-md text-white/45 transition-colors hover:bg-white/[0.08] hover:text-white/90"
            >
              <FolderOpen size={14} />
            </button>
            <button
              type="button"
              onClick={onClose}
              aria-label={t("common.close")}
              className="flex h-7 w-7 items-center justify-center rounded-md text-white/45 transition-colors hover:bg-white/[0.08] hover:text-white/90"
            >
              <X size={15} />
            </button>
          </div>
        </div>

        <div
          ref={scrollRef}
          className="min-h-0 flex-1 overflow-y-auto bg-[#0f0f0f] px-4 py-3 font-mono text-[11.5px] leading-[1.55]"
        >
          {lines.length === 0 ? (
            <div className="flex h-full flex-col items-center justify-center gap-2 text-center font-sans text-[12px] text-white/30">
              <ScrollText size={20} strokeWidth={1.5} />
              {t("logs.empty")}
            </div>
          ) : (
            lines.map((line, index) => (
              <div
                key={`${index}-${line.text.slice(0, 24)}`}
                className={cn(
                  "whitespace-pre-wrap break-words",
                  line.stream === "stderr" ? "text-[#ff9d94]" : "text-white/70",
                )}
              >
                {line.text}
              </div>
            ))
          )}
        </div>
      </div>
    </div>,
    document.body,
  );
}
