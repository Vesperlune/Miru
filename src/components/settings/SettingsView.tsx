import { For, Show, createSignal } from "solid-js";
import type {
  AppConfig,
  EverythingAvailability,
  HotkeyStatus,
  NtfsStatusInfo,
} from "../../lib/ipc";
import { AppearanceTab } from "./AppearanceTab";
import { GeneralTab } from "./GeneralTab";
import { SearchTab } from "./SearchTab";
import { ShortcutsTab } from "./ShortcutsTab";

type SettingsTab = "general" | "shortcuts" | "search" | "appearance";

const NAV_ITEMS: { id: SettingsTab; label: string }[] = [
  { id: "general", label: "常规" },
  { id: "shortcuts", label: "快捷键" },
  { id: "search", label: "搜索与文件" },
  { id: "appearance", label: "外观" },
];

export interface SettingsViewProps {
  config: AppConfig;
  hotkeyStatus: HotkeyStatus;
  everythingStatus: EverythingAvailability;
  everythingExePath: string | null;
  ntfsStatus: NtfsStatusInfo | null;
  totalApps: number;
  systemDark: boolean;
  onSave: (cfg: AppConfig) => Promise<void>;
  onRetryHotkey: (hotkey: string) => Promise<void>;
  onRebuildIndex: () => Promise<number>;
  onTestEverything: () => Promise<void>;
  onStartEverything: () => Promise<void>;
  onRefreshNtfsStatus: () => Promise<void>;
  onInstallNtfsService: () => Promise<void>;
  onUninstallNtfsService: () => Promise<void>;
  onRebuildNtfsIndex: () => Promise<void>;
  onPreviewAppearance?: (cfg: AppConfig) => void;
  onRecordingChange?: (recording: boolean) => void;
  onClose: () => void;
}

export function SettingsView(props: SettingsViewProps) {
  const [activeTab, setActiveTab] = createSignal<SettingsTab>("general");
  const [draft, setDraft] = createSignal<AppConfig>({
    ...props.config,
    custom_scan_dirs: [...props.config.custom_scan_dirs],
  });
  const [recordingHotkey, setRecordingHotkey] = createSignal(false);
  const [saving, setSaving] = createSignal(false);
  const [msg, setMsg] = createSignal<string | null>(null);

  const setRecording = (v: boolean) => {
    setRecordingHotkey(v);
    props.onRecordingChange?.(v);
  };

  const updateDraft = <K extends keyof AppConfig>(key: K, val: AppConfig[K]) => {
    setDraft((prev) => {
      const next = { ...prev, [key]: val };
      if (
        key === "theme" ||
        key === "text_color" ||
        key === "accent_color" ||
        key === "highlight_match" ||
        key === "show_mascot" ||
        key === "show_mascot_bubble"
      ) {
        props.onPreviewAppearance?.(next);
      }
      return next;
    });
  };

  const handleSave = async () => {
    setSaving(true);
    setMsg(null);
    try {
      await props.onSave(draft());
      setMsg("已保存");
    } catch (e) {
      setMsg(String(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <div class="flex flex-1 min-h-0 w-full text-[13px]">
      <aside
        data-tauri-drag-region
        class="w-[126px] shrink-0 border-r border-[var(--border-subtle)] bg-[var(--surface-sidebar)] p-2 flex flex-col gap-1"
      >
        <For each={NAV_ITEMS}>
          {(item) => (
            <button
              type="button"
              onClick={() => {
                setActiveTab(item.id);
                if (item.id === "search") {
                  void props.onRefreshNtfsStatus();
                }
              }}
              class={`w-full px-3 py-2 rounded-xl text-left text-[12.5px] font-medium cursor-pointer transition-colors ${
                activeTab() === item.id
                  ? "bg-[var(--surface-selected)] text-[var(--accent-fg)] border border-[var(--border-selected)]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] border border-transparent"
              }`}
            >
              {item.label}
            </button>
          )}
        </For>
      </aside>

      <div class="flex-1 min-w-0 flex flex-col">
        <div class="flex-1 results-scroller p-3.5 space-y-2">
          <Show when={activeTab() === "general"}>
            <GeneralTab
              config={draft()}
              totalApps={props.totalApps}
              onUpdate={updateDraft}
              onRebuildIndex={props.onRebuildIndex}
              onMessage={setMsg}
            />
          </Show>

          <Show when={activeTab() === "shortcuts"}>
            <ShortcutsTab
              hotkey={draft().hotkey}
              hotkeyStatus={props.hotkeyStatus}
              recordingHotkey={recordingHotkey()}
              onSetRecording={setRecording}
              onHotkeyChange={(hk) => updateDraft("hotkey", hk)}
              onRetryHotkey={props.onRetryHotkey}
            />
          </Show>

          <Show when={activeTab() === "search"}>
            <SearchTab
              config={draft()}
              everythingStatus={props.everythingStatus}
              everythingExePath={props.everythingExePath}
              ntfsStatus={props.ntfsStatus}
              onUpdate={updateDraft}
              onTestEverything={props.onTestEverything}
              onStartEverything={props.onStartEverything}
              onInstallNtfsService={props.onInstallNtfsService}
              onRebuildNtfsIndex={props.onRebuildNtfsIndex}
              onUninstallNtfsService={props.onUninstallNtfsService}
              onMessage={setMsg}
            />
          </Show>

          <Show when={activeTab() === "appearance"}>
            <AppearanceTab
              config={draft()}
              systemDark={props.systemDark}
              onUpdate={updateDraft}
            />
          </Show>
        </div>

        <div
          data-tauri-drag-region
          class="h-[44px] px-3.5 shrink-0 border-t border-[var(--border-subtle)] flex items-center justify-between"
        >
          <span class="text-xs text-[var(--accent-fg)]">{msg() || ""}</span>
          <div class="flex items-center gap-2">
            <button
              type="button"
              onClick={props.onClose}
              class="px-3.5 py-1.5 rounded-xl text-xs cursor-pointer bg-[var(--surface-hover)] text-[var(--text-primary)]"
            >
              返回
            </button>
            <button
              type="button"
              disabled={saving()}
              onClick={handleSave}
              class="btn-accent px-4 py-1.5 rounded-xl text-xs font-medium cursor-pointer hover:opacity-90 disabled:opacity-60"
            >
              {saving() ? "保存中…" : "保存"}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
