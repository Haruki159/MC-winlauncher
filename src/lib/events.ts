import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { isTauri } from "./tauri";
import type {
  AccountsSnapshot,
  GameLogEvent,
  GameStatusEvent,
  Instance,
  ProgressUpdate,
  Settings,
} from "@/types";

/**
 * Event names emitted by `core::events`; keep in sync with the Rust constants
 * `EVENT_*`.
 */
export const LAUNCHER_EVENTS = {
  instancesChanged: "launcher://instances-changed",
  settingsChanged: "launcher://settings-changed",
  progress: "launcher://progress",
  gameStatus: "launcher://game-status",
  gameLog: "launcher://game-log",
  accountsChanged: "launcher://accounts-changed",
} as const;

export interface LauncherEventHandlers {
  onInstancesChanged: (instances: Instance[]) => void;
  onSettingsChanged: (settings: Settings) => void;
  onProgress: (update: ProgressUpdate) => void;
  onGameStatus: (status: GameStatusEvent) => void;
  onGameLog: (log: GameLogEvent) => void;
  onAccountsChanged: (snapshot: AccountsSnapshot) => void;
}

/**
 * Subscribes to backend events and resolves to an unsubscribe function.
 * Outside Tauri (browser preview) there is nothing to subscribe to.
 */
export async function subscribeToLauncherEvents(
  handlers: LauncherEventHandlers,
): Promise<() => void> {
  if (!isTauri()) return () => undefined;

  const unlisten: UnlistenFn[] = [];
  unlisten.push(
    await listen<Instance[]>(LAUNCHER_EVENTS.instancesChanged, (event) =>
      handlers.onInstancesChanged(event.payload),
    ),
  );
  unlisten.push(
    await listen<Settings>(LAUNCHER_EVENTS.settingsChanged, (event) =>
      handlers.onSettingsChanged(event.payload),
    ),
  );
  unlisten.push(
    await listen<ProgressUpdate>(LAUNCHER_EVENTS.progress, (event) =>
      handlers.onProgress(event.payload),
    ),
  );
  unlisten.push(
    await listen<GameStatusEvent>(LAUNCHER_EVENTS.gameStatus, (event) =>
      handlers.onGameStatus(event.payload),
    ),
  );
  unlisten.push(
    await listen<GameLogEvent>(LAUNCHER_EVENTS.gameLog, (event) =>
      handlers.onGameLog(event.payload),
    ),
  );
  unlisten.push(
    await listen<AccountsSnapshot>(LAUNCHER_EVENTS.accountsChanged, (event) =>
      handlers.onAccountsChanged(event.payload),
    ),
  );

  return () => {
    for (const stopListening of unlisten) stopListening();
  };
}
