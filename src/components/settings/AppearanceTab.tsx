import { For, Show } from "solid-js";
import { ACCENT_COLOR_PRESETS, TEXT_COLOR_PRESETS } from "../../lib/config";
import type { AppConfig, ThemeMode } from "../../lib/ipc";
import { SegmentedControl, SettingRow, ToggleSwitch } from "./controls";

interface AppearanceTabProps {
  config: AppConfig;
  systemDark: boolean;
  onUpdate: <K extends keyof AppConfig>(key: K, val: AppConfig[K]) => void;
}

export function AppearanceTab(props: AppearanceTabProps) {
  const themeOptions = (): { value: ThemeMode; label: string }[] => [
    {
      value: "system",
      label: `跟随系统 (${props.systemDark ? "深色" : "浅色"})`,
    },
    { value: "light", label: "浅色" },
    { value: "dark", label: "深色" },
  ];

  const normalizedTextColor = () => props.config.text_color.trim().toLowerCase();
  const normalizedAccentColor = () => props.config.accent_color.trim().toLowerCase();
  const isCustomTextColor = () =>
    normalizedTextColor() !== "auto" &&
    !TEXT_COLOR_PRESETS.some((p) => p.value === normalizedTextColor());
  const isCustomAccentColor = () =>
    !ACCENT_COLOR_PRESETS.some((p) => p.value === normalizedAccentColor());

  return (
    <>
      <SettingRow label="界面主题">
        <SegmentedControl
          value={props.config.theme}
          options={themeOptions()}
          onChange={(v) => props.onUpdate("theme", v)}
        />
      </SettingRow>

      <SettingRow label="文字颜色">
        <div class="flex items-center gap-2">
          <button
            type="button"
            onClick={() => props.onUpdate("text_color", "auto")}
            class={`px-2.5 py-1 rounded-lg text-xs cursor-pointer transition-colors border ${
              normalizedTextColor() === "auto"
                ? "bg-[var(--surface-selected)] border-[var(--border-selected)] text-[var(--accent-fg)] font-medium"
                : "bg-[var(--surface-hover)] border-[var(--border-subtle)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            自动
          </button>
          <For each={TEXT_COLOR_PRESETS}>
            {(preset) => (
              <button
                type="button"
                title={preset.label}
                aria-label={preset.label}
                data-active={normalizedTextColor() === preset.value ? "true" : "false"}
                onClick={() => props.onUpdate("text_color", preset.value)}
                class="color-swatch"
                style={{ "background-color": preset.value }}
              />
            )}
          </For>
          <label
            title="自定义文字颜色"
            data-active={isCustomTextColor() ? "true" : "false"}
            class="color-picker-chip"
          >
            <Show when={isCustomTextColor()}>
              <span
                class="w-3 h-3 rounded-full border border-white/80 pointer-events-none"
                style={{ "background-color": props.config.text_color }}
              />
            </Show>
            <input
              type="color"
              value={isCustomTextColor() ? props.config.text_color : "#2c3e5e"}
              onInput={(e) => props.onUpdate("text_color", e.currentTarget.value)}
              aria-label="自定义文字颜色"
              class="opacity-0 inset-0 w-full h-full cursor-pointer absolute"
            />
          </label>
        </div>
      </SettingRow>

      <SettingRow label="强调色">
        <div class="flex items-center gap-2">
          <For each={ACCENT_COLOR_PRESETS}>
            {(preset) => (
              <button
                type="button"
                title={preset.label}
                aria-label={preset.label}
                data-active={normalizedAccentColor() === preset.value ? "true" : "false"}
                onClick={() => props.onUpdate("accent_color", preset.value)}
                class="color-swatch"
                style={{ "background-color": preset.value }}
              />
            )}
          </For>
          <label
            title="自定义强调色"
            data-active={isCustomAccentColor() ? "true" : "false"}
            class="color-picker-chip"
          >
            <Show when={isCustomAccentColor()}>
              <span
                class="w-3 h-3 rounded-full border border-white/80 pointer-events-none"
                style={{ "background-color": props.config.accent_color }}
              />
            </Show>
            <input
              type="color"
              value={props.config.accent_color || "#4f7df3"}
              onInput={(e) => props.onUpdate("accent_color", e.currentTarget.value)}
              aria-label="自定义强调色"
              class="opacity-0 inset-0 w-full h-full cursor-pointer absolute"
            />
          </label>
        </div>
      </SettingRow>

      <SettingRow label="搜索命中着色">
        <ToggleSwitch
          checked={props.config.highlight_match}
          onChange={(v) => props.onUpdate("highlight_match", v)}
        />
      </SettingRow>

      <SettingRow label="趴框伴侣立绘">
        <ToggleSwitch
          checked={props.config.show_mascot}
          onChange={(v) => props.onUpdate("show_mascot", v)}
        />
      </SettingRow>

      <Show when={props.config.show_mascot}>
        <SettingRow label="伴侣对话气泡">
          <ToggleSwitch
            checked={props.config.show_mascot_bubble}
            onChange={(v) => props.onUpdate("show_mascot_bubble", v)}
          />
        </SettingRow>
      </Show>
    </>
  );
}
