import type { AppConfig } from "./ipc";

export const DEFAULT_CONFIG: AppConfig = {
  hotkey: "Alt+Space",
  file_prefix: "f ",
  search_mode_policy: "isolated",
  autostart: false,
  theme: "system",
  text_color: "auto",
  accent_color: "#4f7df3",
  highlight_match: true,
  idle_recycle_minutes: 10,
  custom_scan_dirs: [],
  everything_path: null,
  auto_start_everything: false,
  show_recent_apps: true,
  file_search_backend: "builtin",
  ntfs_recycle_with_idle: true,
  demote_system_noise: true,
  file_pinyin_search: true,
  show_mascot: true,
  show_mascot_bubble: true,
};

export interface ColorPreset {
  value: string;
  label: string;
}

export const TEXT_COLOR_PRESETS: ColorPreset[] = [
  { value: "#ffffff", label: "凝霜白" },
  { value: "#2c3e5e", label: "雾蓝墨" },
  { value: "#374151", label: "深灰曜" },
  { value: "#1e3a8a", label: "深海蓝" },
];

export const ACCENT_COLOR_PRESETS: ColorPreset[] = [
  { value: "#4f7df3", label: "琉璃蓝" },
  { value: "#7c6cf2", label: "薰衣紫" },
  { value: "#0ea5a4", label: "冰湖青" },
  { value: "#ec6b9b", label: "樱花粉" },
  { value: "#d97706", label: "琥珀金" },
];

export const APP_SHORTCUT_HINTS: [string, string][] = [
  ["↵", "启动应用"],
  ["Ctrl + ↵", "打开所在目录"],
  ["Ctrl + Shift + ↵", "管理员运行"],
  ["Alt + 1..9", "快速启动第 1–9 项"],
  ["← ↑ → ↓", "网格方向选择"],
];

export const FILE_SHORTCUT_HINTS: [string, string][] = [
  ["Tab 或 f ", "切换文件搜索"],
  ["↵", "打开文件"],
  ["Ctrl + ↵", "资源管理器定位"],
  ["Ctrl + C", "复制完整路径"],
  ["Ctrl + Shift + C", "复制文件实体"],
  ["Esc", "清空 / 返回搜索"],
];
