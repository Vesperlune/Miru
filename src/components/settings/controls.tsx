import { For, type JSX } from "solid-js";

export function ToggleSwitch(props: { checked: boolean; onChange: (v: boolean) => void }) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={props.checked}
      data-checked={props.checked ? "true" : "false"}
      onClick={() => props.onChange(!props.checked)}
      class="toggle-switch"
    >
      <span class="toggle-switch-thumb" />
    </button>
  );
}

export function SettingRow(props: {
  label: string;
  compact?: boolean;
  children: JSX.Element;
}) {
  return (
    <div
      class={`flex items-center justify-between px-3.5 ${
        props.compact ? "py-1.5" : "py-2"
      } rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)]`}
    >
      <span class="font-medium text-[var(--text-primary)]">{props.label}</span>
      {props.children}
    </div>
  );
}

export function SegmentedControl<T extends string>(props: {
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}) {
  return (
    <div class="flex items-center gap-1 p-0.5 rounded-lg bg-[var(--surface-hover)] border border-[var(--border-subtle)]">
      <For each={props.options}>
        {(opt) => (
          <button
            type="button"
            onClick={() => props.onChange(opt.value)}
            class={`px-2.5 py-1 rounded-md text-xs cursor-pointer transition-colors ${
              props.value === opt.value
                ? "bg-[var(--surface-selected)] text-[var(--accent-fg)] font-medium"
                : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            }`}
          >
            {opt.label}
          </button>
        )}
      </For>
    </div>
  );
}
