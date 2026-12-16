import { useRef, useState, type FormEvent } from "react";
import { createPortal } from "react-dom";
import type { CSSProperties } from "react";
import { X } from "lucide-react";
import { useTranslation } from "react-i18next";
import { MEMORY_STEP_MB, MIN_MEMORY_MB, useAppStore } from "@/store/appStore";
import { formatGb } from "@/lib/utils";
import { useDialogFocus } from "@/lib/useDialogFocus";
import type { Instance } from "@/types";

const FALLBACK_TOTAL_MEMORY_MB = 16 * 1024;

interface EditInstanceDialogProps {
  instance: Instance;
  onClose: () => void;
}

export function EditInstanceDialog({ instance, onClose }: EditInstanceDialogProps) {
  const { t } = useTranslation();
  const updateInstance = useAppStore((state) => state.updateInstance);
  const showToast = useAppStore((state) => state.showToast);
  const systemInfo = useAppStore((state) => state.systemInfo);
  const instances = useAppStore((state) => state.instances);

  const maxMemoryMb = Math.max(MIN_MEMORY_MB, systemInfo?.totalMemoryMb ?? FALLBACK_TOTAL_MEMORY_MB);

  const [name, setName] = useState(instance.name);
  const [memoryMb, setMemoryMb] = useState(() => Math.min(instance.memoryMb, maxMemoryMb));
  const [saving, setSaving] = useState(false);

  const dialogRef = useRef<HTMLDivElement>(null);
  useDialogFocus(dialogRef, onClose);

  const trimmed = name.trim();
  // Client-side validation mirrors the backend rule (unique names, case-insensitive)
  // so the user gets an inline, localized message without a failed round trip.
  const nameTaken = instances.some(
    (other) => other.id !== instance.id && other.name.toLowerCase() === trimmed.toLowerCase(),
  );
  const nameError = trimmed.length === 0 ? t("editInstance.nameRequired") : nameTaken ? t("editInstance.nameTaken") : null;
  const canSave = nameError === null && !saving;

  const percent = Math.min(100, Math.max(0, (memoryMb / maxMemoryMb) * 100));
  const sliderStyle = {
    "--slider-track": `linear-gradient(to right, #34d399 0%, #22d3ee ${percent}%, rgba(255,255,255,0.12) ${percent}%)`,
  } as CSSProperties;

  const handleSubmit = async (event: FormEvent) => {
    event.preventDefault();
    if (!canSave) return;

    setSaving(true);
    const saved = await updateInstance(instance.id, { name: trimmed, memoryMb });
    setSaving(false);

    if (saved) {
      showToast(t("toast.instanceSaved"), "success");
      onClose();
    }
  };

  return createPortal(
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/55 p-6 backdrop-blur-[2px]"
      onMouseDown={onClose}
    >
      <div
        ref={dialogRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby="edit-instance-title"
        onMouseDown={(event) => event.stopPropagation()}
        className="w-full max-w-[420px] animate-fade-in rounded-card border border-white/[0.1] bg-[#202020] p-5 shadow-flyout outline-none"
      >
        <div className="flex items-center justify-between">
          <h2
            id="edit-instance-title"
            className="font-display text-[16px] font-semibold text-white/90"
          >
            {t("editInstance.title")}
          </h2>
          <button
            type="button"
            onClick={onClose}
            aria-label={t("common.close")}
            className="flex h-7 w-7 items-center justify-center rounded-md text-white/45 transition-colors hover:bg-white/[0.08] hover:text-white/90"
          >
            <X size={15} />
          </button>
        </div>

        <form onSubmit={(event) => void handleSubmit(event)} className="mt-4 flex flex-col gap-4">
          <label className="flex flex-col gap-1.5">
            <span className="text-[11.5px] font-medium text-white/50">
              {t("editInstance.name")}
            </span>
            <input
              value={name}
              onChange={(event) => setName(event.target.value)}
              placeholder={t("editInstance.namePlaceholder")}
              autoFocus
              aria-invalid={nameError !== null}
              className={
                nameError
                  ? "h-9 rounded-md border border-[#e05a4f]/70 bg-[#181818] px-3 text-[13px] text-white/90 outline-none transition-colors placeholder:text-white/25 focus:ring-1 focus:ring-[#e05a4f]/40"
                  : "h-9 rounded-md border border-white/[0.1] bg-[#181818] px-3 text-[13px] text-white/90 outline-none transition-colors placeholder:text-white/25 focus:border-[#0078D4] focus:ring-1 focus:ring-[#0078D4]/40"
              }
            />
            {nameError && (
              <span role="alert" className="text-[11px] text-[#ff8a80]">
                {nameError}
              </span>
            )}
          </label>

          <div className="flex flex-col gap-1.5">
            <div className="flex items-center justify-between">
              <span className="text-[11.5px] font-medium text-white/50">
                {t("editInstance.memory")}
              </span>
              <span className="text-[11.5px] font-semibold text-[#5eead4]">
                {t("editInstance.memoryValue", { value: formatGb(memoryMb) })}
              </span>
            </div>
            <input
              type="range"
              className="win-slider"
              min={MIN_MEMORY_MB}
              max={maxMemoryMb}
              step={MEMORY_STEP_MB}
              value={memoryMb}
              onChange={(event) => setMemoryMb(Number(event.target.value))}
              aria-label={t("editInstance.memory")}
              style={sliderStyle}
            />
          </div>

          <div className="mt-1 flex justify-end gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={saving}
              className="h-9 rounded-md border border-white/[0.12] bg-white/[0.05] px-4 text-[12.5px] font-medium text-white/75 transition-colors hover:bg-white/[0.09] hover:text-white disabled:opacity-50"
            >
              {t("editInstance.cancel")}
            </button>
            <button
              type="submit"
              disabled={!canSave}
              className="h-9 rounded-md bg-accent px-4 text-[12.5px] font-semibold text-white transition-colors hover:bg-accent-hover disabled:cursor-not-allowed disabled:opacity-40"
            >
              {saving ? t("common.saving") : t("editInstance.save")}
            </button>
          </div>
        </form>
      </div>
    </div>,
    document.body,
  );
}
