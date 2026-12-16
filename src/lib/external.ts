import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { appDataDir } from "@tauri-apps/api/path";
import { isTauri } from "./tauri";

/** Opens a URL in the system browser (in Tauri via the opener plugin). */
export function openExternal(url: string): void {
  if (isTauri()) {
    void openUrl(url);
  } else {
    window.open(url, "_blank", "noopener,noreferrer");
  }
}

/**
 * Reveals the launcher data directory in the system file manager.
 * Returns `false` outside Tauri or when the OS call fails.
 */
export async function revealDataFolder(): Promise<boolean> {
  if (!isTauri()) return false;
  try {
    await revealItemInDir(await appDataDir());
    return true;
  } catch (error) {
    console.warn("Failed to reveal the launcher data folder", error);
    return false;
  }
}
