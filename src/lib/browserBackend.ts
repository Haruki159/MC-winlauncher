import type {
  Account,
  AccountsSnapshot,
  AppErrorPayload,
  CreateInstanceInput,
  DeviceCodeInfo,
  Instance,
  LaunchStarted,
  LatestVersions,
  LoaderId,
  LoaderVersionInfo,
  MinecraftVersionType,
  Settings,
  SettingsPatch,
  SystemInfo,
  UpdateInstanceInput,
  VersionManifest,
  VersionSummary,
  WorkspaceSnapshot,
} from "@/types";
import { clamp } from "@/lib/utils";

/**
 * Development-only backend used when the UI runs in a regular browser
 * (`npm run dev`) instead of the Tauri WebView. The desktop app always talks
 * to the Rust core; this module only keeps the browser preview functional and
 * mirrors the same validation rules, sorting and `{ code, message }` errors.
 *
 * State is persisted in localStorage under `winlauncher.dev-backend.v2`
 * (bump `STATE_VERSION` when the fixture shape changes).
 */

const STORAGE_KEY = "winlauncher.dev-backend.v2";
const STATE_VERSION = 4;
const MIN_MEMORY_MB = 512;
const MAX_MEMORY_MB = 65_536;
const MAX_NAME_CHARS = 64;
const MAX_JVM_ARGS = 64;

const SYSTEM_INFO: SystemInfo = {
  totalMemoryMb: 16 * 1024,
  availableMemoryMb: Math.round(9.4 * 1024),
};

/** Demo Microsoft account so the preview behaves like a signed-in launcher. */
const DEMO_MICROSOFT_ACCOUNT: Account = {
  id: "local-steve",
  type: "microsoft",
  username: "Steve",
  uuid: "5627dd98-e6be-3c21-b8a8-e92344183641",
  createdAt: 0,
  lastUsedAt: null,
};

interface PersistedState {
  version: number;
  instances: Instance[];
  settings: Settings;
  accounts: Account[];
  activeAccountId: string | null;
}

const HOUR_MS = 60 * 60 * 1000;
const DAY_MS = 24 * HOUR_MS;

function seedState(): PersistedState {
  const now = Date.now();
  const fabricId = "8f1c2a4e-6b1d-4f1a-9c3e-2f5b7d8a1c01";

  return {
    version: STATE_VERSION,
    instances: [
      {
        id: fabricId,
        name: "Fabric 1.21.4",
        mcVersion: "1.21.4",
        loader: "fabric",
        loaderVersion: "0.16.9",
        memoryMb: 4096,
        jvmArgs: [],
        modsCount: 6,
        installed: true,
        createdAt: now - 21 * DAY_MS,
        lastLaunchedAt: now - 2 * HOUR_MS,
      },
      {
        id: "c4d8f2a6-1e3b-4a7c-b9d5-8e2f0a6c4b03",
        name: "NeoForge 1.20.4",
        mcVersion: "1.20.4",
        loader: "neoforge",
        loaderVersion: "20.4.237",
        memoryMb: 6144,
        jvmArgs: [],
        modsCount: 42,
        installed: true,
        createdAt: now - 30 * DAY_MS,
        lastLaunchedAt: now - 9 * DAY_MS,
      },
      {
        id: "2b7e9d10-3c4a-4d8b-8f21-5a6c9e0b3d02",
        name: "Vanilla 1.21.5",
        mcVersion: "1.21.5",
        loader: "vanilla",
        loaderVersion: "",
        memoryMb: 3072,
        jvmArgs: [],
        modsCount: 0,
        installed: true,
        createdAt: now - 14 * DAY_MS,
        lastLaunchedAt: now - 3 * DAY_MS,
      },
    ],
    settings: {
      defaultMemoryMb: 4096,
      activeInstanceId: fabricId,
    },
    accounts: [{ ...DEMO_MICROSOFT_ACCOUNT, createdAt: now - 90 * DAY_MS }],
    activeAccountId: DEMO_MICROSOFT_ACCOUNT.id,
  };
}

let state: PersistedState | null = null;

function getState(): PersistedState {
  if (!state) state = loadState();
  return state;
}

function loadState(): PersistedState {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as Partial<PersistedState>;
      if (
        parsed.version === STATE_VERSION &&
        Array.isArray(parsed.instances) &&
        parsed.settings &&
        typeof parsed.settings.defaultMemoryMb === "number" &&
        Array.isArray(parsed.accounts)
      ) {
        return parsed as PersistedState;
      }
    }
  } catch {
    // Corrupted or unavailable storage: fall through and re-seed.
  }

  const seeded = seedState();
  saveState(seeded);
  return seeded;
}

function saveState(next: PersistedState): void {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(next));
  } catch {
    // Storage may be full or blocked; the preview keeps working in memory.
  }
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function fail(code: AppErrorPayload["code"], message: string): never {
  const error: AppErrorPayload = { code, message };
  throw error;
}

function newId(): string {
  if (typeof crypto !== "undefined" && "randomUUID" in crypto) {
    return crypto.randomUUID();
  }
  return "xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx".replace(/[xy]/g, (char) => {
    const random = (Math.random() * 16) | 0;
    const value = char === "x" ? random : (random & 0x3) | 0x8;
    return value.toString(16);
  });
}

function sortByName(instances: Instance[]): Instance[] {
  return [...instances].sort(
    (a, b) =>
      a.name.toLowerCase().localeCompare(b.name.toLowerCase()) || a.createdAt - b.createdAt,
  );
}

function validateName(raw: string): string {
  const name = raw.trim();
  if (name.length === 0) fail("invalidInput", "Invalid input: instance name must not be empty");
  if ([...name].length > MAX_NAME_CHARS) {
    fail("invalidInput", `Invalid input: instance name must be at most ${MAX_NAME_CHARS} characters`);
  }
  return name;
}

function validateToken(raw: string, what: string): string {
  const value = raw.trim();
  if (value.length === 0) fail("invalidInput", `Invalid input: ${what} must not be empty`);
  if (/\s/.test(value)) fail("invalidInput", `Invalid input: ${what} is invalid`);
  return value;
}

function normalizeLoaderVersion(loader: LoaderId, raw: string): string {
  return loader === "vanilla" ? "" : validateToken(raw, "loader version");
}

function validateMemory(memoryMb: number, maxMemoryMb: number): number {
  if (!Number.isFinite(memoryMb) || memoryMb < MIN_MEMORY_MB) {
    fail("invalidInput", `Invalid input: memory must be at least ${MIN_MEMORY_MB} MB`);
  }
  return Math.min(Math.round(memoryMb), Math.max(maxMemoryMb, MIN_MEMORY_MB));
}

function normalizeJvmArgs(args: string[]): string[] {
  return args
    .map((arg) => arg.trim())
    .filter((arg) => arg.length > 0)
    .slice(0, MAX_JVM_ARGS);
}

function requireInstance(id: string): Instance {
  const found = getState().instances.find((instance) => instance.id === id);
  if (!found) fail("notFound", `Not found: instance ${id} was not found`);
  return found;
}

function ensureUniqueName(name: string, exceptId: string | null): void {
  const wanted = name.toLowerCase();
  const duplicate = getState().instances.some(
    (instance) => instance.id !== exceptId && instance.name.toLowerCase() === wanted,
  );
  if (duplicate) {
    fail("invalidInput", `Invalid input: an instance named "${name}" already exists`);
  }
}

function snapshot(): WorkspaceSnapshot {
  const current = getState();
  return {
    instances: clone(current.instances),
    settings: { ...current.settings },
  };
}

/** Compact MD5 (RFC 1321) over UTF-8 bytes; used only for preview UUIDs. */
function md5(input: string): Uint8Array {
  const bytes = new TextEncoder().encode(input);
  const shifts = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9,
    14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15,
    21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
  ];
  const table = Array.from({ length: 64 }, (_, index) =>
    Math.floor(Math.abs(Math.sin(index + 1)) * 2 ** 32) >>> 0,
  );
  const bitLength = bytes.length * 8;
  const paddedLength = (((bytes.length + 8) >> 6) + 1) << 6;
  const buffer = new Uint8Array(paddedLength);
  buffer.set(bytes);
  buffer[bytes.length] = 0x80;
  const view = new DataView(buffer.buffer);
  view.setUint32(paddedLength - 8, bitLength >>> 0, true);
  view.setUint32(paddedLength - 4, Math.floor(bitLength / 2 ** 32), true);

  let a0 = 0x67452301;
  let b0 = 0xefcdab89;
  let c0 = 0x98badcfe;
  let d0 = 0x10325476;
  for (let offset = 0; offset < paddedLength; offset += 64) {
    const words = Array.from({ length: 16 }, (_, index) =>
      view.getUint32(offset + index * 4, true),
    );
    let a = a0;
    let b = b0;
    let c = c0;
    let d = d0;
    for (let i = 0; i < 64; i++) {
      let f: number;
      let g: number;
      if (i < 16) {
        f = (b & c) | (~b & d);
        g = i;
      } else if (i < 32) {
        f = (d & b) | (~d & c);
        g = (5 * i + 1) % 16;
      } else if (i < 48) {
        f = b ^ c ^ d;
        g = (3 * i + 5) % 16;
      } else {
        f = c ^ (b | ~d);
        g = (7 * i) % 16;
      }
      const previousD = d;
      d = c;
      c = b;
      const sum = (a + f + table[i] + words[g]) >>> 0;
      const rotated = (sum << shifts[i]) | (sum >>> (32 - shifts[i]));
      b = (b + rotated) >>> 0;
      a = previousD;
    }
    a0 = (a0 + a) >>> 0;
    b0 = (b0 + b) >>> 0;
    c0 = (c0 + c) >>> 0;
    d0 = (d0 + d) >>> 0;
  }

  const output = new Uint8Array(16);
  const outputView = new DataView(output.buffer);
  outputView.setUint32(0, a0, true);
  outputView.setUint32(4, b0, true);
  outputView.setUint32(8, c0, true);
  outputView.setUint32(12, d0, true);
  return output;
}

/** Standard Minecraft offline UUID: UUID v3 of `OfflinePlayer:<name>`. */
function devOfflineUuid(name: string): string {
  const digest = md5(`OfflinePlayer:${name}`);
  digest[6] = (digest[6] & 0x0f) | 0x30;
  digest[8] = (digest[8] & 0x3f) | 0x80;
  const hex = Array.from(digest, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return [
    hex.slice(0, 8),
    hex.slice(8, 12),
    hex.slice(12, 16),
    hex.slice(16, 20),
    hex.slice(20),
  ].join("-");
}

/** Inserts a new account or updates the existing one with the same type+uuid. */
function upsertDevAccount(account: Account): Account {
  const current = getState();
  const existing = current.accounts.find(
    (candidate) => candidate.type === account.type && candidate.uuid === account.uuid,
  );
  if (existing) {
    const merged: Account = { ...account, id: existing.id, createdAt: existing.createdAt };
    current.accounts = current.accounts.map((candidate) =>
      candidate.id === merged.id ? merged : candidate,
    );
    current.activeAccountId = merged.id;
    saveState(current);
    return clone(merged);
  }
  current.accounts = [...current.accounts, account];
  current.activeAccountId = account.id;
  saveState(current);
  return clone(account);
}

// ---------------------------------------------------------------------------
// Version & loader fixtures (browser preview only; the desktop app asks the
// real Mojang / Fabric / Quilt / Forge / NeoForge endpoints via Rust).
// ---------------------------------------------------------------------------

const MANIFEST_FIXTURE: Array<[string, MinecraftVersionType, string]> = [
  ["26.4", "release", "2026-09-22T12:00:00+00:00"],
  ["26.4.1-rc-2", "snapshot", "2026-10-01T12:00:00+00:00"],
  ["26.3", "release", "2026-06-17T12:00:00+00:00"],
  ["25w46a", "snapshot", "2025-11-12T12:00:00+00:00"],
  ["25w45a", "snapshot", "2025-11-05T12:00:00+00:00"],
  ["1.21.5", "release", "2025-03-25T12:00:00+00:00"],
  ["1.21.4", "release", "2024-12-03T10:12:57+00:00"],
  ["1.21.4-rc1", "snapshot", "2024-11-28T12:00:00+00:00"],
  ["1.20.1", "release", "2023-06-12T12:00:00+00:00"],
  ["1.12.2", "release", "2017-09-18T12:00:00+00:00"],
  ["b1.7.3", "old_beta", "2011-07-08T12:00:00+00:00"],
  ["b1.7.2", "old_beta", "2011-06-30T12:00:00+00:00"],
  ["a1.2.6", "old_alpha", "2010-12-02T12:00:00+00:00"],
  ["a1.2.5", "old_alpha", "2010-12-01T12:00:00+00:00"],
];

const LATEST_FIXTURE: LatestVersions = { release: "26.4", snapshot: "26.4.1-rc-2" };

/** [version, recommended] pairs per Minecraft version and loader. */
const LOADER_FIXTURES: Record<string, Partial<Record<LoaderId, Array<[string, boolean?]>>>> = {
  "26.4": {
    fabric: [["0.20.1", true], ["0.19.4", true]],
    neoforge: [["26.4.0.32-beta"], ["26.4.0.31-beta"]],
  },
  "1.21.5": {
    fabric: [["0.20.1", true], ["0.19.4", true]],
    quilt: [["0.20.0-beta.9"]],
    forge: [["1.21.5-58.0.0", true]],
    neoforge: [["21.5.90"], ["21.5.88"]],
  },
  "1.21.4": {
    fabric: [["0.20.1", true], ["0.20.0", false], ["0.16.9", true]],
    quilt: [["0.20.0-beta.9"], ["0.19.2"]],
    forge: [["1.21.4-54.1.22", true], ["1.21.4-54.1.21"], ["1.21.4-54.0.0"]],
    neoforge: [["21.4.161"], ["21.4.158"], ["21.4.123"]],
  },
  "1.20.1": {
    fabric: [["0.15.11", true], ["0.15.10", true]],
    quilt: [["0.19.2"]],
    forge: [["1.20.1-47.4.28", true], ["1.20.1-47.2.0"]],
    neoforge: [["1.20.1-47.1.106"], ["1.20.1-47.1.105"]],
  },
  "1.12.2": {
    forge: [["1.12.2-14.23.5.2860", true], ["1.12.2-14.23.5.2859"]],
  },
};

function manifestFixture(): VersionManifest {
  return {
    latest: { ...LATEST_FIXTURE },
    versions: MANIFEST_FIXTURE.map(([id, type, releaseTime]): VersionSummary => ({
      id,
      type,
      url: `https://example.invalid/${id}.json`,
      time: releaseTime,
      releaseTime,
      sha1: null,
      complianceLevel: 1,
    })),
  };
}

function loaderFixture(mcVersion: string, loader: LoaderId): LoaderVersionInfo[] {
  if (loader === "vanilla") return [];
  const entries = LOADER_FIXTURES[mcVersion]?.[loader] ?? [];
  return entries.map(([version, recommended]) => {
    let label: string | undefined;
    if (loader === "forge" && version.startsWith(`${mcVersion}-`)) {
      const rest = version.slice(mcVersion.length + 1);
      label = rest.endsWith(`-${mcVersion}`) ? rest.slice(0, -(mcVersion.length + 1)) : rest;
    } else if (loader === "neoforge" && version.startsWith(`${mcVersion}-`)) {
      label = version.slice(mcVersion.length + 1);
    }
    return {
      version,
      ...(label ? { label } : {}),
      ...(loader === "fabric" ? { stable: recommended === true } : {}),
      recommended: recommended === true,
    };
  });
}

function delay(ms: number): Promise<void> {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

export const browserBackend = {
  async getWorkspace(): Promise<WorkspaceSnapshot> {
    return snapshot();
  },

  // ----- Accounts (browser preview fixtures) --------------------------------

  async getAccounts(): Promise<AccountsSnapshot> {
    const current = getState();
    return { accounts: clone(current.accounts), activeAccountId: current.activeAccountId };
  },

  async setActiveAccount(id: string | null): Promise<AccountsSnapshot> {
    const current = getState();
    if (id !== null && !current.accounts.some((account) => account.id === id)) {
      fail("notFound", `Not found: account ${id} was not found`);
    }
    current.activeAccountId = id;
    saveState(current);
    return { accounts: clone(current.accounts), activeAccountId: current.activeAccountId };
  },

  async removeAccount(id: string): Promise<AccountsSnapshot> {
    const current = getState();
    if (!current.accounts.some((account) => account.id === id)) {
      fail("notFound", `Not found: account ${id} was not found`);
    }
    current.accounts = current.accounts.filter((account) => account.id !== id);
    if (current.activeAccountId === id) {
      current.activeAccountId = current.accounts[0]?.id ?? null;
    }
    saveState(current);
    return { accounts: clone(current.accounts), activeAccountId: current.activeAccountId };
  },

  async addOfflineAccount(rawName: string): Promise<Account> {
    const name = rawName.trim();
    if (name.length === 0) fail("invalidInput", "Invalid input: Enter an offline nickname.");
    if (!/^[A-Za-z0-9_]{3,16}$/.test(name)) {
      fail(
        "invalidInput",
        "Invalid input: Offline nickname must be 3–16 characters: Latin letters, digits or underscore.",
      );
    }
    await delay(300);
    const account: Account = {
      id: newId(),
      type: "offline",
      username: name,
      uuid: devOfflineUuid(name),
      createdAt: Date.now(),
      lastUsedAt: Date.now(),
    };
    return upsertDevAccount(account);
  },

  async refreshAccount(id: string): Promise<Account> {
    const current = getState();
    const index = current.accounts.findIndex((account) => account.id === id);
    if (index === -1) fail("notFound", `Not found: account ${id} was not found`);
    if (current.accounts[index].type === "offline") {
      fail("auth", "Offline accounts have no session to refresh.");
    }
    await delay(900);
    const refreshed: Account = { ...current.accounts[index], lastUsedAt: Date.now() };
    current.accounts[index] = refreshed;
    saveState(current);
    return clone(refreshed);
  },

  async elybyLogin(username: string, password: string): Promise<Account> {
    const name = username.trim();
    if (name.length === 0) fail("auth", "Enter your Ely.by username or email.");
    if (password.length === 0) fail("auth", "Enter your Ely.by password.");
    if (password.length < 4) fail("auth", "Invalid Ely.by username or password.");
    await delay(1200);

    // Deterministic offline-style UUID so the preview account is stable.
    const uuid = "a0b1c2d3-e4f5-4a6b-8c7d-9e0f1a2b3c4d";
    const account: Account = {
      id: newId(),
      type: "elyby",
      username: name,
      uuid,
      createdAt: Date.now(),
      lastUsedAt: Date.now(),
    };
    return upsertDevAccount(account);
  },

  async microsoftStartLogin(): Promise<DeviceCodeInfo> {
    await delay(350);
    return {
      userCode: "WNLA-TEST",
      verificationUri: "https://www.microsoft.com/link",
      expiresIn: 900,
      interval: 5,
      message: "Browser preview: use the code WNLA-TEST at www.microsoft.com/link.",
    };
  },

  async microsoftCompleteLogin(): Promise<Account> {
    await delay(1600);
    const account: Account = { ...DEMO_MICROSOFT_ACCOUNT, createdAt: Date.now(), lastUsedAt: Date.now() };
    return upsertDevAccount(account);
  },

  async microsoftCancelLogin(): Promise<void> {
    // Nothing to cancel in the preview.
  },

  async listInstances(): Promise<Instance[]> {
    return clone(getState().instances);
  },

  async getInstance(id: string): Promise<Instance> {
    return clone(requireInstance(id));
  },

  async createInstance(input: CreateInstanceInput): Promise<Instance> {
    const current = getState();
    const name = validateName(input.name);
    const mcVersion = validateToken(input.mcVersion ?? "", "Minecraft version");
    const loader = input.loader ?? "vanilla";
    const loaderVersion = normalizeLoaderVersion(loader, input.loaderVersion ?? "");
    const memoryMb = validateMemory(
      input.memoryMb ?? current.settings.defaultMemoryMb,
      SYSTEM_INFO.totalMemoryMb,
    );
    ensureUniqueName(name, null);

    const instance: Instance = {
      id: newId(),
      name,
      mcVersion,
      loader,
      loaderVersion,
      memoryMb,
      jvmArgs: normalizeJvmArgs(input.jvmArgs ?? []),
      modsCount: 0,
      installed: false,
      createdAt: Date.now(),
      lastLaunchedAt: null,
    };

    current.instances = sortByName([...current.instances, instance]);
    if (!current.settings.activeInstanceId) {
      current.settings = { ...current.settings, activeInstanceId: instance.id };
    }
    saveState(current);
    return clone(instance);
  },

  async updateInstance(id: string, patch: UpdateInstanceInput): Promise<Instance> {
    const current = getState();
    const next: Instance = { ...clone(requireInstance(id)) };

    if (patch.name !== undefined) {
      const name = validateName(patch.name);
      ensureUniqueName(name, id);
      next.name = name;
    }
    if (patch.memoryMb !== undefined) {
      next.memoryMb = validateMemory(patch.memoryMb, SYSTEM_INFO.totalMemoryMb);
    }
    if (patch.jvmArgs !== undefined) {
      next.jvmArgs = normalizeJvmArgs(patch.jvmArgs);
    }

    current.instances = sortByName(
      current.instances.map((instance) => (instance.id === id ? next : instance)),
    );
    saveState(current);
    return clone(next);
  },

  async deleteInstance(id: string): Promise<void> {
    const current = getState();
    requireInstance(id);

    current.instances = current.instances.filter((instance) => instance.id !== id);
    if (current.settings.activeInstanceId === id) {
      current.settings = {
        ...current.settings,
        activeInstanceId: current.instances[0]?.id ?? null,
      };
    }
    saveState(current);
  },

  async setActiveInstance(id: string | null): Promise<Settings> {
    const current = getState();
    if (id !== null) requireInstance(id);

    current.settings = { ...current.settings, activeInstanceId: id };
    saveState(current);
    return { ...current.settings };
  },

  async getSettings(): Promise<Settings> {
    return { ...getState().settings };
  },

  async updateSettings(patch: SettingsPatch): Promise<Settings> {
    const current = getState();
    if (patch.defaultMemoryMb !== undefined) {
      current.settings = {
        ...current.settings,
        defaultMemoryMb: clamp(Math.round(patch.defaultMemoryMb), MIN_MEMORY_MB, MAX_MEMORY_MB),
      };
      saveState(current);
    }
    return { ...current.settings };
  },

  async getSystemInfo(): Promise<SystemInfo> {
    return { ...SYSTEM_INFO };
  },

  async getVersionManifest(): Promise<VersionManifest> {
    await delay(250);
    return manifestFixture();
  },

  async listLoaderVersions(mcVersion: string, loader: LoaderId): Promise<LoaderVersionInfo[]> {
    await delay(220);
    return loaderFixture(mcVersion, loader);
  },

  /** Simulates the install pipeline in the browser preview (no files are written). */
  async installInstance(id: string): Promise<Instance> {
    const current = getState();
    const target = requireInstance(id);
    if (target.installed) return clone(target);

    await delay(1600);
    const installed: Instance = { ...clone(target), installed: true };
    current.instances = current.instances.map((instance) =>
      instance.id === id ? installed : instance,
    );
    saveState(current);
    return clone(installed);
  },

  /**
   * Browser-preview variant of `launch_instance`: validates the instance,
   * stamps `lastLaunchedAt` and returns a fake PID. The store then plays a
   * simulated log/exit sequence for this PID (see `simulateBrowserLaunch`).
   */
  async launchInstance(id: string): Promise<LaunchStarted> {
    const current = getState();
    const target = requireInstance(id);
    if (!target.installed) {
      fail("invalidInput", "Invalid input: this instance is not installed yet");
    }

    await delay(700);
    const launched: Instance = { ...clone(target), lastLaunchedAt: Date.now() };
    current.instances = current.instances.map((instance) =>
      instance.id === id ? launched : instance,
    );
    saveState(current);
    return { instanceId: id, pid: 4242 };
  },
};
