import { create } from "zustand";
import i18n from "@/i18n";
import { api } from "@/lib/api";
import { subscribeToLauncherEvents } from "@/lib/events";
import { localizeAppError } from "@/lib/errors";
import { isTauri } from "@/lib/tauri";
import { clamp } from "@/lib/utils";
import type {
  Account,
  AccountsSnapshot,
  AppToast,
  CreateInstanceInput,
  DeviceCodeInfo,
  GameLogEvent,
  GameState,
  GameStatusEvent,
  Instance,
  ProgressUpdate,
  Settings,
  SystemInfo,
  TabId,
  ToastVariant,
  UpdateInstanceInput,
} from "@/types";

/** Lower bound for the Memory slider (the Rust core accepts down to 512 MB). */
export const MIN_MEMORY_MB = 1024;
export const MEMORY_STEP_MB = 512;
const MEMORY_PERSIST_DELAY_MS = 300;
const FALLBACK_TOTAL_MEMORY_MB = 16 * 1024;
/** Upper bound for retained game output lines (ring buffer). */
const MAX_LOG_LINES = 500;

export type BackendStatus = "idle" | "loading" | "ready" | "error";

const DEFAULT_SETTINGS: Settings = { defaultMemoryMb: 4096, activeInstanceId: null };

export interface ActionResult {
  ok: boolean;
  /** Localized error message when `ok` is false. */
  message?: string;
}

interface AppState {
  // UI shell
  tab: TabId;
  setTab: (tab: TabId) => void;
  isMaximized: boolean;
  setMaximized: (value: boolean) => void;

  // Backend data
  status: BackendStatus;
  instances: Instance[];
  settings: Settings;
  activeInstanceId: string | null;
  systemInfo: SystemInfo | null;
  progress: ProgressUpdate | null;

  // Accounts
  accounts: Account[];
  activeAccountId: string | null;

  // Game lifecycle
  gameStates: Record<string, GameState>;
  logs: GameLogEvent[];
  logInstanceId: string | null;

  toast: AppToast | null;
  showToast: (message: string, variant?: ToastVariant) => void;
  dismissToast: () => void;

  /** Loads the workspace and accounts once on app start. */
  bootstrap: () => Promise<void>;
  /** Re-fetches the workspace (used by the error state's Retry button). */
  refresh: () => Promise<void>;
  selectInstance: (id: string) => Promise<void>;
  updateInstance: (id: string, patch: UpdateInstanceInput) => Promise<boolean>;
  deleteInstance: (id: string) => Promise<boolean>;
  setAllocatedMemory: (memoryMb: number) => void;
  createAndInstallInstance: (input: CreateInstanceInput) => Promise<ActionResult>;
  launchInstance: (id: string) => Promise<boolean>;

  setActiveAccount: (id: string | null) => Promise<boolean>;
  removeAccount: (id: string) => Promise<boolean>;
  refreshAccount: (id: string) => Promise<ActionResult>;
  addOfflineAccount: (username: string) => Promise<ActionResult>;
  loginElyBy: (username: string, password: string) => Promise<ActionResult>;
  microsoftStartLogin: () => Promise<{ ok: boolean; code?: DeviceCodeInfo; message?: string }>;
  microsoftCompleteLogin: () => Promise<ActionResult>;
  microsoftCancelLogin: () => Promise<void>;
}

function localizeError(error: unknown): string {
  return localizeAppError(error, i18n.t);
}

function sortInstances(instances: Instance[]): Instance[] {
  return [...instances].sort(
    (a, b) =>
      a.name.toLowerCase().localeCompare(b.name.toLowerCase()) || a.createdAt - b.createdAt,
  );
}

/** Applies a fresh backend workspace to the store. */
function applyWorkspace(workspace: {
  instances: Instance[];
  settings: Settings;
}): void {
  useAppStore.setState({
    instances: sortInstances(workspace.instances),
    settings: workspace.settings,
    activeInstanceId: workspace.settings.activeInstanceId,
  });
}

function applyAccounts(snapshot: AccountsSnapshot): void {
  useAppStore.setState({
    accounts: snapshot.accounts,
    activeAccountId: snapshot.activeAccountId,
  });
}

async function syncWorkspace(): Promise<void> {
  const workspace = await api.getWorkspace();
  applyWorkspace(workspace);
}

async function syncAccounts(): Promise<void> {
  const snapshot = await api.listAccounts();
  applyAccounts(snapshot);
}

let eventsBound = false;

/** Appends a game output line to the bounded log buffer. */
function appendGameLog(entry: GameLogEvent): void {
  useAppStore.setState((state) => {
    // Only one buffer is kept: output of the instance that was launched last.
    if (state.logInstanceId !== null && entry.instanceId !== state.logInstanceId) {
      return {};
    }
    const logs = [...state.logs, entry];
    if (logs.length > MAX_LOG_LINES) logs.splice(0, logs.length - MAX_LOG_LINES);
    return { logs, logInstanceId: entry.instanceId };
  });
}

/** Updates per-instance game state and reports normal exit / crash via toast. */
function applyGameStatus(status: GameStatusEvent): void {
  useAppStore.setState((state) => ({
    gameStates: { ...state.gameStates, [status.instanceId]: status.state },
  }));

  if (status.state === "exited") {
    useAppStore.getState().showToast(i18n.t("toast.gameExited"), "success");
  } else if (status.state === "crashed") {
    const message =
      typeof status.exitCode === "number"
        ? i18n.t("toast.gameCrashed", { code: status.exitCode })
        : i18n.t("toast.gameCrashedUnknown");
    useAppStore.getState().showToast(message, "error");
  }
}

/**
 * Dev-only simulation of a game session in the browser preview (outside
 * Tauri there is no backend process or events). The desktop app never uses it.
 */
function simulateBrowserLaunch(instanceId: string, pid: number): void {
  const player = useAppStore.getState().accounts.find(
    (account) => account.id === useAppStore.getState().activeAccountId,
  )?.username;

  useAppStore.setState((state) => ({
    gameStates: { ...state.gameStates, [instanceId]: "running" },
    instances: state.instances.map((item) =>
      item.id === instanceId ? { ...item, lastLaunchedAt: Date.now() } : item,
    ),
  }));

  const script: Array<[number, GameLogEvent["stream"], string]> = [
    [
      120,
      "stdout",
      "[main/INFO]: [browser preview] Simulated launch — the desktop app starts a real game process.",
    ],
    [380, "stdout", `[main/INFO]: LWJGL Version: 3.3.3 (simulated, pid ${pid})`],
    [820, "stdout", `[Render thread/INFO]: Setting user: ${player ?? "Guest"}`],
    [1400, "stdout", "[Render thread/INFO]: Backend library: LWJGL version 3.3.3"],
    [2100, "stderr", "[Render thread/WARN]: [preview] Simulated warning on stderr"],
    [2900, "stdout", "[Render thread/INFO]: Sound engine started"],
  ];
  for (const [delay, stream, line] of script) {
    window.setTimeout(
      () => appendGameLog({ instanceId, stream, line, timestamp: Date.now() }),
      delay,
    );
  }
  window.setTimeout(() => {
    applyGameStatus({ instanceId, state: "exited", exitCode: 0, durationMs: 3400 });
  }, 3400);
}

function bindBackendEvents(): void {
  if (eventsBound) return;
  eventsBound = true;

  void subscribeToLauncherEvents({
    onInstancesChanged: (instances) => {
      useAppStore.setState((state) => ({
        instances: sortInstances(instances),
        activeInstanceId: instances.some((instance) => instance.id === state.activeInstanceId)
          ? state.activeInstanceId
          : (instances[0]?.id ?? null),
      }));
    },
    onSettingsChanged: (settings) => {
      useAppStore.setState({ settings, activeInstanceId: settings.activeInstanceId });
    },
    onProgress: (update) => {
      // A finished task hides the progress strip; the next task replaces it.
      useAppStore.setState({ progress: update.finished ? null : update });
    },
    onGameStatus: applyGameStatus,
    onGameLog: appendGameLog,
    onAccountsChanged: applyAccounts,
  }).catch((error: unknown) => {
    eventsBound = false;
    console.warn("Failed to subscribe to launcher events", error);
  });
}

type PendingMemory =
  | { kind: "instance"; instanceId: string; memoryMb: number }
  | { kind: "default"; memoryMb: number };

let memoryTimer: number | undefined;
let pendingMemory: PendingMemory | null = null;

function scheduleMemoryPersist(next: PendingMemory): void {
  pendingMemory = next;
  if (memoryTimer !== undefined) window.clearTimeout(memoryTimer);
  memoryTimer = window.setTimeout(() => {
    memoryTimer = undefined;
    void flushMemoryPersist();
  }, MEMORY_PERSIST_DELAY_MS);
}

async function flushMemoryPersist(): Promise<void> {
  const pending = pendingMemory;
  pendingMemory = null;
  if (!pending) return;

  const store = useAppStore.getState();
  try {
    if (pending.kind === "instance") {
      if (!store.instances.some((instance) => instance.id === pending.instanceId)) return;
      const updated = await api.updateInstance(pending.instanceId, {
        memoryMb: pending.memoryMb,
      });
      useAppStore.setState((state) => ({
        instances: state.instances.map((instance) =>
          instance.id === updated.id ? updated : instance,
        ),
      }));
    } else {
      const settings = await api.updateSettings({ defaultMemoryMb: pending.memoryMb });
      useAppStore.setState({ settings });
    }
  } catch (error) {
    store.showToast(localizeError(error), "error");
    try {
      await syncWorkspace();
    } catch (syncError) {
      console.warn("Failed to resync workspace after a memory update", syncError);
    }
  }
}

export const useAppStore = create<AppState>((set, get) => ({
  tab: "home",
  setTab: (tab) => set({ tab }),

  isMaximized: false,
  setMaximized: (value) => set({ isMaximized: value }),

  status: "idle",
  instances: [],
  settings: DEFAULT_SETTINGS,
  activeInstanceId: null,
  systemInfo: null,
  progress: null,
  accounts: [],
  activeAccountId: null,

  gameStates: {},
  logs: [],
  logInstanceId: null,

  toast: null,
  showToast: (message, variant = "info") =>
    set({ toast: { id: Date.now(), message, variant } }),
  dismissToast: () => set({ toast: null }),

  bootstrap: async () => {
    const { status } = get();
    if (status === "loading" || status === "ready") return;
    bindBackendEvents();
    await get().refresh();
  },

  refresh: async () => {
    set({ status: "loading" });
    try {
      const [workspace, systemInfo, accounts] = await Promise.all([
        api.getWorkspace(),
        api.getSystemInfo(),
        api.listAccounts(),
      ]);
      applyWorkspace(workspace);
      set({ systemInfo });
      applyAccounts(accounts);
      set({ status: "ready" });
    } catch (error) {
      console.warn("Failed to load the workspace", error);
      set({ status: "error" });
    }
  },

  selectInstance: async (id) => {
    const state = get();
    if (id === state.activeInstanceId) return;

    const previous = state.activeInstanceId;
    // Optimistic switch so the hero card reacts immediately.
    set({
      activeInstanceId: id,
      settings: { ...state.settings, activeInstanceId: id },
    });

    try {
      const settings = await api.setActiveInstance(id);
      set({ settings, activeInstanceId: settings.activeInstanceId });
    } catch (error) {
      set((current) => ({
        activeInstanceId: previous,
        settings: { ...current.settings, activeInstanceId: previous },
      }));
      get().showToast(localizeError(error), "error");
    }
  },

  updateInstance: async (id, patch) => {
    try {
      const updated = await api.updateInstance(id, patch);
      set((state) => ({
        instances: sortInstances(
          state.instances.map((instance) => (instance.id === id ? updated : instance)),
        ),
      }));
      return true;
    } catch (error) {
      get().showToast(localizeError(error), "error");
      return false;
    }
  },

  deleteInstance: async (id) => {
    try {
      await api.deleteInstance(id);
      await syncWorkspace();
      return true;
    } catch (error) {
      get().showToast(localizeError(error), "error");
      return false;
    }
  },

  setAllocatedMemory: (memoryMb) => {
    const state = get();
    const total = state.systemInfo?.totalMemoryMb ?? FALLBACK_TOTAL_MEMORY_MB;
    const max = Math.max(MIN_MEMORY_MB, total);
    const next = clamp(Math.round(memoryMb / MEMORY_STEP_MB) * MEMORY_STEP_MB, MIN_MEMORY_MB, max);
    const activeId = state.activeInstanceId;

    if (activeId) {
      set({
        instances: state.instances.map((instance) =>
          instance.id === activeId ? { ...instance, memoryMb: next } : instance,
        ),
      });
      scheduleMemoryPersist({ kind: "instance", instanceId: activeId, memoryMb: next });
      return;
    }

    set({ settings: { ...state.settings, defaultMemoryMb: next } });
    scheduleMemoryPersist({ kind: "default", memoryMb: next });
  },

  createAndInstallInstance: async (input) => {
    let created: Instance;
    try {
      created = await api.createInstance(input);
    } catch (error) {
      const message = localizeError(error);
      get().showToast(message, "error");
      return { ok: false, message };
    }

    // Mirror the backend behaviour: the first instance becomes active.
    set((state) => ({
      instances: sortInstances([...state.instances.filter((item) => item.id !== created.id), created]),
      ...(state.activeInstanceId
        ? {}
        : {
            activeInstanceId: created.id,
            settings: { ...state.settings, activeInstanceId: created.id },
          }),
    }));

    try {
      const installed = await api.installInstance(created.id);
      set((state) => ({
        instances: sortInstances(
          state.instances.map((item) => (item.id === installed.id ? installed : item)),
        ),
      }));
      return { ok: true };
    } catch (error) {
      const message = localizeError(error);
      try {
        await api.deleteInstance(created.id);
      } catch (rollbackError) {
        console.warn("Failed to roll back the instance after a failed install", rollbackError);
      }
      try {
        await syncWorkspace();
      } catch (syncError) {
        console.warn("Failed to resync the workspace after a failed install", syncError);
      }
      get().showToast(message, "error");
      return { ok: false, message };
    }
  },

  launchInstance: async (id) => {
    const state = get();
    const current = state.gameStates[id];
    if (current === "launching" || current === "running") return false;
    if (!state.activeAccountId) {
      get().showToast(i18n.t("accounts.errors.noAccount"), "error");
      return false;
    }

    // Optimistically enter the launching state and start a fresh log buffer.
    set((store) => ({
      gameStates: { ...store.gameStates, [id]: "launching" },
      logs: [],
      logInstanceId: id,
    }));

    try {
      const started = await api.launchInstance(id);
      if (!isTauri()) simulateBrowserLaunch(id, started.pid);
      return true;
    } catch (error) {
      const message = localizeError(error);
      set((store) => {
        const gameStates = { ...store.gameStates };
        delete gameStates[id];
        return { gameStates };
      });
      get().showToast(message, "error");
      return false;
    }
  },

  setActiveAccount: async (id) => {
    try {
      const snapshot = await api.setActiveAccount(id);
      applyAccounts(snapshot);
      return true;
    } catch (error) {
      get().showToast(localizeError(error), "error");
      return false;
    }
  },

  removeAccount: async (id) => {
    try {
      const snapshot = await api.removeAccount(id);
      applyAccounts(snapshot);
      return true;
    } catch (error) {
      get().showToast(localizeError(error), "error");
      return false;
    }
  },

  refreshAccount: async (id) => {
    try {
      const account = await api.refreshAccount(id);
      set((state) => ({
        accounts: state.accounts.map((item) => (item.id === id ? account : item)),
      }));
      return { ok: true };
    } catch (error) {
      const message = localizeError(error);
      get().showToast(message, "error");
      return { ok: false, message };
    }
  },

  addOfflineAccount: async (username) => {
    try {
      const account = await api.addOfflineAccount(username);
      if (!isTauri()) {
        await syncAccounts();
      } else {
        set((state) => ({
          accounts: state.accounts.some((item) => item.id === account.id)
            ? state.accounts.map((item) => (item.id === account.id ? account : item))
            : [...state.accounts, account],
          activeAccountId: account.id,
        }));
      }
      return { ok: true };
    } catch (error) {
      const message = localizeError(error);
      get().showToast(message, "error");
      return { ok: false, message };
    }
  },

  loginElyBy: async (username, password) => {
    try {
      const account = await api.elybyLogin(username, password);
      if (!isTauri()) {
        await syncAccounts();
      } else {
        set((state) => ({
          accounts: state.accounts.some((item) => item.id === account.id)
            ? state.accounts.map((item) => (item.id === account.id ? account : item))
            : [...state.accounts, account],
          activeAccountId: account.id,
        }));
      }
      return { ok: true };
    } catch (error) {
      const message = localizeError(error);
      get().showToast(message, "error");
      return { ok: false, message };
    }
  },

  microsoftStartLogin: async () => {
    try {
      const code = await api.microsoftStartLogin();
      return { ok: true, code };
    } catch (error) {
      const message = localizeError(error);
      get().showToast(message, "error");
      return { ok: false, message };
    }
  },

  microsoftCompleteLogin: async () => {
    try {
      const account = await api.microsoftCompleteLogin();
      if (!isTauri()) {
        await syncAccounts();
      } else {
        set((state) => ({
          accounts: state.accounts.some((item) => item.id === account.id)
            ? state.accounts.map((item) => (item.id === account.id ? account : item))
            : [...state.accounts, account],
          activeAccountId: account.id,
        }));
      }
      return { ok: true };
    } catch (error) {
      const message = localizeError(error);
      get().showToast(message, "error");
      return { ok: false, message };
    }
  },

  microsoftCancelLogin: async () => {
    await api.microsoftCancelLogin();
  },
}));

/**
 * The instance highlighted on Home. Returns a stable object reference from
 * the `instances` array, so components using it only re-render on real changes.
 */
export function useActiveInstance(): Instance | null {
  return useAppStore(
    (state) => state.instances.find((instance) => instance.id === state.activeInstanceId) ?? null,
  );
}

/** The active account (stable reference; `null` when none is selected). */
export function useActiveAccount(): Account | null {
  return useAppStore(
    (state) =>
      state.accounts.find((account) => account.id === state.activeAccountId) ?? null,
  );
}