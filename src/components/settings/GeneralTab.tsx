import { For, Show, createSignal } from "solid-js";
import type { AppConfig } from "../../lib/ipc";
import { SettingRow, ToggleSwitch } from "./controls";

interface GeneralTabProps {
  config: AppConfig;
  totalApps: number;
  onUpdate: <K extends keyof AppConfig>(key: K, val: AppConfig[K]) => void;
  onRebuildIndex: () => Promise<number>;
  onMessage: (msg: string | null) => void;
}

export function GeneralTab(props: GeneralTabProps) {
  const [newDir, setNewDir] = createSignal("");
  const [rebuilding, setRebuilding] = createSignal(false);

  const addCustomDir = () => {
    const trimmed = newDir().trim();
    if (!trimmed) return;
    if (!props.config.custom_scan_dirs.includes(trimmed)) {
      props.onUpdate("custom_scan_dirs", [...props.config.custom_scan_dirs, trimmed]);
    }
    setNewDir("");
  };

  const removeCustomDir = (dir: string) => {
    props.onUpdate(
      "custom_scan_dirs",
      props.config.custom_scan_dirs.filter((d) => d !== dir)
    );
  };

  const handleRebuild = async () => {
    setRebuilding(true);
    props.onMessage(null);
    try {
      const count = await props.onRebuildIndex();
      props.onMessage(`已收录 ${count} 个应用`);
    } catch (e) {
      props.onMessage(String(e));
    } finally {
      setRebuilding(false);
    }
  };

  return (
    <>
      <SettingRow label="开机静默自启">
        <ToggleSwitch
          checked={props.config.autostart}
          onChange={(v) => props.onUpdate("autostart", v)}
        />
      </SettingRow>

      <SettingRow label="闲置释放内存">
        <select
          value={props.config.idle_recycle_minutes}
          onChange={(e) =>
            props.onUpdate("idle_recycle_minutes", Number(e.currentTarget.value))
          }
          class="px-2.5 py-1 rounded-lg text-xs bg-[var(--surface-hover)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none cursor-pointer"
        >
          <option value={0}>仅休眠</option>
          <option value={5}>5 分钟</option>
          <option value={10}>10 分钟</option>
          <option value={30}>30 分钟</option>
        </select>
      </SettingRow>

      <SettingRow label="空输入展示常用应用">
        <ToggleSwitch
          checked={props.config.show_recent_apps}
          onChange={(v) => props.onUpdate("show_recent_apps", v)}
        />
      </SettingRow>

      <div class="p-3 rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)] space-y-1.5">
        <div class="flex items-center justify-between">
          <span class="font-medium text-[var(--text-primary)]">
            自定义扫描目录（已索引 {props.totalApps} 项）
          </span>
          <button
            type="button"
            disabled={rebuilding()}
            onClick={handleRebuild}
            class="px-2.5 py-1 rounded-lg text-xs cursor-pointer bg-[var(--surface-hover)] hover:opacity-85 disabled:opacity-60 text-[var(--text-primary)]"
          >
            {rebuilding() ? "扫描中…" : "重建索引"}
          </button>
        </div>
        <div class="flex items-center gap-1.5">
          <input
            type="text"
            value={newDir()}
            placeholder="C:\PortableTools"
            onInput={(e) => setNewDir(e.currentTarget.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") {
                e.preventDefault();
                addCustomDir();
              }
            }}
            class="flex-1 px-2.5 py-1 rounded-lg text-xs bg-[var(--surface-hover)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
          />
          <button
            type="button"
            onClick={addCustomDir}
            class="px-3 py-1 rounded-lg text-xs cursor-pointer bg-[var(--surface-hover)] text-[var(--text-primary)]"
          >
            添加
          </button>
        </div>
        <Show when={props.config.custom_scan_dirs.length > 0}>
          <div class="flex flex-wrap gap-1.5 pt-0.5">
            <For each={props.config.custom_scan_dirs}>
              {(dir) => (
                <span class="inline-flex items-center gap-1 px-2 py-0.5 rounded-md text-[11px] bg-[var(--surface-hover)] border border-[var(--border-subtle)]">
                  <span>{dir}</span>
                  <button
                    type="button"
                    onClick={() => removeCustomDir(dir)}
                    class="text-[var(--text-muted)] hover:text-red-500 cursor-pointer"
                  >
                    ×
                  </button>
                </span>
              )}
            </For>
          </div>
        </Show>
      </div>
    </>
  );
}
