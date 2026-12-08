import { invoke } from "@tauri-apps/api/core";

export type SearchModePolicy = "isolated" | "hybrid";
export type ThemeMode = "system" | "light" | "dark";
export type FileSearchBackend = "builtin" | "everything";
export type ServiceState = "running" | "stopped" | "not_installed";
export type EverythingAvailability =
  | "ready"
  | "not_running"
  | "permission_denied"
  | "service_not_installed"
  | "indexing";

export interface AppConfig {
  hotkey: string;
  file_prefix: string;
  search_mode_policy: SearchModePolicy;
  autostart: boolean;
  theme: ThemeMode;
  text_color: string;
  accent_color: string;
  highlight_match: boolean;
  idle_recycle_minutes: number;
  custom_scan_dirs: string[];
  everything_path: string | null;
  auto_start_everything: boolean;
  show_recent_apps: boolean;
  file_search_backend: FileSearchBackend;
  ntfs_recycle_with_idle: boolean;
  demote_system_noise: boolean;
  file_pinyin_search: boolean;
  show_mascot: boolean;
  show_mascot_bubble: boolean;
}

export interface HotkeyStatus {
  hotkey: string;
  active: boolean;
  error: string | null;
}

export interface AppSearchResult {
  id: string;
  name: string;
  subtitle: string;
  icon_key: string;
  exe_path: string | null;
  is_uwp: boolean;
  match_ranges: [number, number][];
  score: number;
}

export interface AppSearchResponse {
  items: AppSearchResult[];
  elapsed_us: number;
}

export interface FileSearchItem {
  name: string;
  path: string;
  full_path: string;
  ext: string;
  size: number | null;
  modified_ms: number | null;
  is_dir: boolean;
  icon_key: string;
  match_ranges?: [number, number][];
}

export interface NtfsStatusInfo {
  service_state: ServiceState;
  index_state: string;
  total_files: number;
  volumes: string[];
  scanned_so_far: number;
  has_snapshot: boolean;
  estimated_mb: number;
  last_error: string | null;
}

export interface EverythingQueryOutcome {
  status: EverythingAvailability;
  total_items: number;
  items: FileSearchItem[];
  elapsed_ms: number;
  instance_kind: string;
  error_detail: string | null;
}

export interface BackdropPayload {
  ver: number;
  offset_x: number;
  offset_y: number;
  mon_w: number;
  mon_h: number;
}

export interface BackdropOffsetPayload {
  x: number;
  y: number;
}

export interface BootstrapInfo {
  config: AppConfig;
  hotkey_status: HotkeyStatus;
  everything_status: EverythingAvailability;
  everything_exe_path: string | null;
  recent_apps: AppSearchResult[];
  total_apps: number;
  backdrop: BackdropPayload;
  open_settings: boolean;
}

export interface ShownPayload {
  backdrop: BackdropPayload;
  recent_apps: AppSearchResult[];
  total_apps: number;
}

declare global {
  interface Window {
    __MIRU_BOOTSTRAP__?: BootstrapInfo | null;
    __MIRU_INITIAL_HEIGHT__?: number;
    __MIRU_PRELOAD_BACKDROP__?: HTMLImageElement;
  }
}

export function takeInitialBootstrap(): BootstrapInfo | null {
  const info = window.__MIRU_BOOTSTRAP__;
  if (!info) return null;
  window.__MIRU_BOOTSTRAP__ = null;
  return info;
}

export const api = {
  getBootstrapInfo: () => invoke<BootstrapInfo>("get_bootstrap_info"),
  searchApps: (query: string, limit?: number) =>
    invoke<AppSearchResponse>("search_apps", { query, limit }),
  searchFiles: (query: string, maxResults?: number) =>
    invoke<EverythingQueryOutcome | null>("search_files", { query, maxResults }),
  launchApp: (appId: string, query: string, asAdmin = false) =>
    invoke<void>("launch_app_action", { appId, query, asAdmin }),
  revealAppLocation: (appId: string) =>
    invoke<void>("reveal_app_location", { appId }),
  executeFileAction: (
    action: "open" | "open_admin" | "reveal" | "copy_path" | "copy_file",
    fullPath: string
  ) => invoke<void>("execute_file_action", { action, fullPath }),
  startEverythingBg: () => invoke<EverythingQueryOutcome>("start_everything_bg"),
  probeEverythingStatus: () =>
    invoke<[EverythingAvailability, string | null]>("probe_everything_status"),
  getNtfsStatus: () => invoke<NtfsStatusInfo>("get_ntfs_status"),
  hydrateNtfsIndex: () => invoke<void>("hydrate_ntfs_index"),
  installNtfsService: () => invoke<NtfsStatusInfo>("install_ntfs_service"),
  uninstallNtfsService: () => invoke<NtfsStatusInfo>("uninstall_ntfs_service"),
  rebuildNtfsIndex: () => invoke<NtfsStatusInfo>("rebuild_ntfs_index"),
  saveSettings: (newConfig: AppConfig) =>
    invoke<BootstrapInfo>("save_settings", { newConfig }),
  rebindHotkeyRetry: (hotkey: string) =>
    invoke<HotkeyStatus>("rebind_hotkey_retry", { hotkey }),
  rebuildAppIndex: () => invoke<number>("rebuild_app_index"),
  resizeMainWindow: (height: number) =>
    invoke<void>("resize_main_window", { height }),
  hideMainWindow: () => invoke<void>("hide_main_window"),
  notifyWindowReady: () => invoke<void>("notify_window_ready"),
};

export function iconUrl(iconKey: string): string {
  return iconKey ? `http://miruicon.localhost/${iconKey}.png` : "";
}

export function backdropUrl(ver: number): string {
  return ver > 0 ? `url("http://miruicon.localhost/__backdrop.png?v=${ver}")` : "none";
}
