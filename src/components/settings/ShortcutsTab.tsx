import { For, Show } from "solid-js";
import { APP_SHORTCUT_HINTS, FILE_SHORTCUT_HINTS } from "../../lib/config";
import type { HotkeyStatus } from "../../lib/ipc";

interface ShortcutsTabProps {
  hotkey: string;
  hotkeyStatus: HotkeyStatus;
  recordingHotkey: boolean;
  onSetRecording: (recording: boolean) => void;
  onHotkeyChange: (hotkey: string) => void;
  onRetryHotkey: (hotkey: string) => Promise<void>;
}

export function ShortcutsTab(props: ShortcutsTabProps) {
  const handleHotkeyKeyDown = (e: KeyboardEvent) => {
    if (!props.recordingHotkey) return;
    e.preventDefault();
    e.stopPropagation();

    if (e.key === "Escape") {
      props.onSetRecording(false);
      return;
    }

    const parts: string[] = [];
    if (e.ctrlKey) parts.push("Ctrl");
    if (e.altKey) parts.push("Alt");
    if (e.shiftKey) parts.push("Shift");
    if (e.metaKey) parts.push("Win");

    const rawKey = e.key;
    if (["Control", "Alt", "Shift", "Meta"].includes(rawKey)) {
      return;
    }
    const keyName =
      rawKey === " "
        ? "Space"
        : rawKey.length === 1
          ? rawKey.toUpperCase()
          : rawKey;
    parts.push(keyName);
    props.onHotkeyChange(parts.join("+"));
    props.onSetRecording(false);
  };

  return (
    <>
      <div class="flex items-center justify-between gap-3 px-3.5 py-1.5 rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)]">
        <div class="min-w-0">
          <div class="font-medium text-[var(--text-primary)]">全局唤醒快捷键</div>
          <Show when={!props.hotkeyStatus.active && props.hotkeyStatus.error}>
            <div class="text-[11px] text-amber-600 dark:text-amber-400 mt-0.5 truncate">
              {props.hotkeyStatus.error}
            </div>
          </Show>
        </div>
        <div class="flex items-center gap-1.5 shrink-0">
          <button
            type="button"
            onClick={() => props.onSetRecording(!props.recordingHotkey)}
            onKeyDown={handleHotkeyKeyDown}
            class={`px-3 py-1 rounded-lg font-mono text-xs border cursor-pointer ${
              props.recordingHotkey
                ? "border-[var(--border-selected)] bg-[var(--surface-selected)] text-[var(--accent-fg)]"
                : "border-[var(--border-subtle)] bg-[var(--surface-hover)] text-[var(--text-primary)]"
            }`}
          >
            {props.recordingHotkey ? "请按键…" : props.hotkey}
          </button>
          <Show when={!props.hotkeyStatus.active}>
            <button
              type="button"
              onClick={() => props.onRetryHotkey(props.hotkey)}
              class="px-2.5 py-1 rounded-lg text-xs cursor-pointer bg-[var(--surface-hover)] text-[var(--text-primary)]"
            >
              重试
            </button>
          </Show>
        </div>
      </div>

      <div class="grid grid-cols-2 gap-2">
        <div class="p-2.5 rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)] space-y-1.5">
          <div class="text-[11.5px] font-semibold text-[var(--text-secondary)]">
            应用搜索快捷键
          </div>
          <div class="space-y-0.5">
            <For each={APP_SHORTCUT_HINTS}>
              {([keyLabel, actionLabel]) => (
                <div class="flex items-center justify-between text-[11.5px]">
                  <span class="text-[var(--text-secondary)]">{actionLabel}</span>
                  <span class="kbd-chip">{keyLabel}</span>
                </div>
              )}
            </For>
          </div>
        </div>

        <div class="p-2.5 rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)] space-y-1.5">
          <div class="text-[11.5px] font-semibold text-[var(--text-secondary)]">
            文件搜索快捷键
          </div>
          <div class="space-y-0.5">
            <For each={FILE_SHORTCUT_HINTS}>
              {([keyLabel, actionLabel]) => (
                <div class="flex items-center justify-between text-[11.5px]">
                  <span class="text-[var(--text-secondary)]">{actionLabel}</span>
                  <span class="kbd-chip">{keyLabel}</span>
                </div>
              )}
            </For>
          </div>
        </div>
      </div>
    </>
  );
}
