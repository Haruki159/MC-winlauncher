export type TabId = "home" | "modpacks" | "versions" | "mods" | "accounts";

export type LoaderId = "vanilla" | "fabric" | "quilt" | "forge" | "neoforge";

export type AccountType = "microsoft" | "elyby" | "offline";

/**
 * Mirrors `core::instances::Instance` (serialized as camelCase over IPC and in
 * `instances/<uuid>/instance.json`).
 */
export interface Instance {
  id: string;
  name: string;
  mcVersion: string;
  loader: LoaderId;
  loaderVersion: string;
  memoryMb: number;
  jvmArgs: string[];
  /** Enabled mod files in `.minecraft/mods`; computed by the backend, not stored. */
  modsCount: number;
  /** Whether a launch profile (`version.json`) is installed; computed by the backend. */
  installed: boolean;
  /** Creation time, milliseconds since the Unix epoch. */
  createdAt: number;
  /** Last launch time, milliseconds since the Unix epoch. */
  lastLaunchedAt: number | null;
}

/** Mirrors `core::settings::Settings`. */
export interface Settings {
  defaultMemoryMb: number;
  activeInstanceId: string | null;
}

/** Mirrors `core::system::SystemInfo`. */
export interface SystemInfo {
  totalMemoryMb: number;
  availableMemoryMb: number;
}

export interface WorkspaceSnapshot {
  instances: Instance[];
  settings: Settings;
}

export interface CreateInstanceInput {
  name: string;
  mcVersion: string;
  loader?: LoaderId;
  loaderVersion?: string;
  memoryMb?: number;
  jvmArgs?: string[];
}

export interface UpdateInstanceInput {
  name?: string;
  memoryMb?: number;
  jvmArgs?: string[];
}

export interface SettingsPatch {
  defaultMemoryMb?: number;
}

/** Mirrors `core::events::ProgressUpdate`. */
export type ProgressStage =
  | "checkingFiles"
  | "downloadingVersion"
  | "downloadingLibraries"
  | "downloadingAssets"
  | "downloadingLoader"
  | "downloadingJava"
  | "launching"
  | "running"
  | "exited"
  | "error";

export interface ProgressUpdate {
  taskId: string;
  stage: ProgressStage;
  instanceId: string | null;
  message: string | null;
  current: number;
  total: number | null;
  finished: boolean;
}

/** Serialized `AppError` rejected by Tauri commands. */
export interface AppErrorPayload {
  code: "io" | "serialization" | "notFound" | "invalidInput" | "network" | "auth" | "config" | "other" | string;
  message: string;
}

/** Mojang version manifest (`version_manifest_v2.json`). */
export type MinecraftVersionType = "release" | "snapshot" | "old_beta" | "old_alpha" | string;

export interface VersionSummary {
  id: string;
  type: MinecraftVersionType;
  url: string;
  time: string;
  releaseTime: string;
  sha1?: string | null;
  complianceLevel?: number | null;
}

export interface LatestVersions {
  release: string;
  snapshot: string;
}

export interface VersionManifest {
  latest: LatestVersions;
  versions: VersionSummary[];
}

/** Mirrors `core::loaders::LoaderVersionInfo`. */
export interface LoaderVersionInfo {
  /** Identifier passed back when installing (e.g. `0.16.9`, `1.21.4-54.1.22`). */
  version: string;
  /** Display label when it differs from `version` (legacy Forge/NeoForge naming). */
  label?: string;
  /** Loader-reported stability flag (Fabric). */
  stable?: boolean;
  /** Recommended / promoted build for this Minecraft version. */
  recommended: boolean;
}

/** Mirrors `core::events::GameStatusEvent`. */
export type GameState = "launching" | "running" | "exited" | "crashed";

export interface GameStatusEvent {
  instanceId: string;
  state: GameState;
  pid?: number;
  exitCode?: number;
  durationMs?: number;
  message?: string;
}

/** Mirrors `core::events::GameLogEvent`. */
export interface GameLogEvent {
  instanceId: string;
  stream: "stdout" | "stderr";
  line: string;
  /** Epoch milliseconds when the line was read. */
  timestamp: number;
}

/** Returned by `launch_instance` once the game process is spawned. */
export interface LaunchStarted {
  instanceId: string;
  pid: number;
}

export interface Account {
  id: string;
  type: AccountType;
  /** Minecraft profile name. */
  username: string;
  /** Minecraft UUID (dashed). */
  uuid: string;
  skinUrl?: string | null;
  /** Epoch milliseconds of creation. */
  createdAt: number;
  /** Epoch milliseconds of the last use / refresh. */
  lastUsedAt?: number | null;
}

/** Mirrors `core::accounts::AccountsSnapshot`. */
export interface AccountsSnapshot {
  accounts: Account[];
  activeAccountId: string | null;
}

/** Device code information shown in the Microsoft sign-in flow. */
export interface DeviceCodeInfo {
  userCode: string;
  verificationUri: string;
  expiresIn: number;
  /** Polling interval requested by Microsoft, seconds. */
  interval: number;
  message?: string | null;
}

export type ToastVariant = "info" | "success" | "error";

export interface AppToast {
  id: number;
  message: string;
  variant: ToastVariant;
}
