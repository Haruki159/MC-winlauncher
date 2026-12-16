import type { TFunction } from "i18next";
import type { AppErrorPayload } from "@/types";

/**
 * Normalizes anything thrown by `invoke` (or the dev backend) into the
 * `{ code, message }` shape produced by `AppError` on the Rust side.
 */
export function toAppError(error: unknown): AppErrorPayload {
  if (typeof error === "string") {
    return { code: "other", message: error };
  }
  if (error && typeof error === "object") {
    const candidate = error as { code?: unknown; message?: unknown };
    if (typeof candidate.code === "string" && typeof candidate.message === "string") {
      return { code: candidate.code, message: candidate.message };
    }
    if (error instanceof Error) {
      return { code: "other", message: error.message };
    }
  }
  return { code: "other", message: String(error) };
}

/** Maps backend error codes to localized, user-facing messages. */
export function localizeAppError(error: unknown, t: TFunction): string {
  const { code, message } = toAppError(error);

  switch (code) {
    case "io":
      return t("errors.io");
    case "serialization":
      return t("errors.serialization");
    case "notFound":
      return t("errors.notFound");
    case "invalidInput":
      return t("errors.invalidInput", { message: stripInputPrefix(message) });
    case "network":
      return t("errors.network");
    case "auth":
      return t("errors.auth", { message });
    case "config":
      return t("errors.config");
    default:
      return t("errors.other", { message });
  }
}

function stripInputPrefix(message: string): string {
  return message.replace(/^Invalid input:\s*/i, "");
}
