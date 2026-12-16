import { invoke } from "@tauri-apps/api/core";
import type {
  Account,
  AccountsSnapshot,
  CreateInstanceInput,
  DeviceCodeInfo,
  Instance,
  LaunchStarted,
  LoaderId,
  LoaderVersionInfo,
  Settings,
  SettingsPatch,
  SystemInfo,
  UpdateInstanceInput,
  VersionManifest,
  WorkspaceSnapshot,
} from "@/types";
import { isTauri } from "./tauri";
import { browserBackend } from "./browserBackend";

/**
 * Typed wrapper around every Tauri command. Command names and argument keys
 * match `src-tauri/src/commands/*`. In a plain browser tab (no Tauri runtime)
 * the calls are served by the development backend.
 */
export const api = {
  getWorkspace: (): Promise<WorkspaceSnapshot> =>
    isTauri() ? invoke<WorkspaceSnapshot>("get_workspace") : browserBackend.getWorkspace(),

  listInstances: (): Promise<Instance[]> =>
    isTauri() ? invoke<Instance[]>("list_instances") : browserBackend.listInstances(),

  getInstance: (id: string): Promise<Instance> =>
    isTauri() ? invoke<Instance>("get_instance", { id }) : browserBackend.getInstance(id),

  createInstance: (input: CreateInstanceInput): Promise<Instance> =>
    isTauri() ? invoke<Instance>("create_instance", { input }) : browserBackend.createInstance(input),

  updateInstance: (id: string, patch: UpdateInstanceInput): Promise<Instance> =>
    isTauri()
      ? invoke<Instance>("update_instance", { id, patch })
      : browserBackend.updateInstance(id, patch),

  deleteInstance: (id: string): Promise<void> =>
    isTauri() ? invoke<void>("delete_instance", { id }) : browserBackend.deleteInstance(id),

  setActiveInstance: (id: string | null): Promise<Settings> =>
    isTauri()
      ? invoke<Settings>("set_active_instance", { id })
      : browserBackend.setActiveInstance(id),

  getSettings: (): Promise<Settings> =>
    isTauri() ? invoke<Settings>("get_settings") : browserBackend.getSettings(),

  updateSettings: (patch: SettingsPatch): Promise<Settings> =>
    isTauri()
      ? invoke<Settings>("update_settings", { patch })
      : browserBackend.updateSettings(patch),

  getSystemInfo: (): Promise<SystemInfo> =>
    isTauri() ? invoke<SystemInfo>("get_system_info") : browserBackend.getSystemInfo(),

  getVersionManifest: (): Promise<VersionManifest> =>
    isTauri()
      ? invoke<VersionManifest>("get_version_manifest")
      : browserBackend.getVersionManifest(),

  listLoaderVersions: (mcVersion: string, loader: LoaderId): Promise<LoaderVersionInfo[]> =>
    isTauri()
      ? invoke<LoaderVersionInfo[]>("list_loader_versions", { mcVersion, loader })
      : browserBackend.listLoaderVersions(mcVersion, loader),

  installInstance: (id: string): Promise<Instance> =>
    isTauri() ? invoke<Instance>("install_instance", { id }) : browserBackend.installInstance(id),

  launchInstance: (id: string): Promise<LaunchStarted> =>
    isTauri() ? invoke<LaunchStarted>("launch_instance", { id }) : browserBackend.launchInstance(id),

  // Accounts
  listAccounts: (): Promise<AccountsSnapshot> =>
    isTauri() ? invoke<AccountsSnapshot>("list_accounts") : browserBackend.getAccounts(),

  setActiveAccount: (id: string | null): Promise<AccountsSnapshot> =>
    isTauri()
      ? invoke<AccountsSnapshot>("set_active_account", { id })
      : browserBackend.setActiveAccount(id),

  removeAccount: (id: string): Promise<AccountsSnapshot> =>
    isTauri() ? invoke<AccountsSnapshot>("remove_account", { id }) : browserBackend.removeAccount(id),

  refreshAccount: (id: string): Promise<Account> =>
    isTauri() ? invoke<Account>("refresh_account", { id }) : browserBackend.refreshAccount(id),

  addOfflineAccount: (username: string): Promise<Account> =>
    isTauri()
      ? invoke<Account>("add_offline_account", { username })
      : browserBackend.addOfflineAccount(username),

  elybyLogin: (username: string, password: string): Promise<Account> =>
    isTauri()
      ? invoke<Account>("elyby_login", { username, password })
      : browserBackend.elybyLogin(username, password),

  microsoftStartLogin: (): Promise<DeviceCodeInfo> =>
    isTauri() ? invoke<DeviceCodeInfo>("microsoft_start_login") : browserBackend.microsoftStartLogin(),

  microsoftCompleteLogin: (): Promise<Account> =>
    isTauri() ? invoke<Account>("microsoft_complete_login") : browserBackend.microsoftCompleteLogin(),

  microsoftCancelLogin: (): Promise<void> =>
    isTauri() ? invoke<void>("microsoft_cancel_login") : browserBackend.microsoftCancelLogin(),
};
