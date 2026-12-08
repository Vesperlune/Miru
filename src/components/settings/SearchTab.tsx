import { Show, createSignal } from "solid-js";
import type {
  AppConfig,
  EverythingAvailability,
  FileSearchBackend,
  NtfsStatusInfo,
  SearchModePolicy,
} from "../../lib/ipc";
import { SegmentedControl, SettingRow, ToggleSwitch } from "./controls";

interface SearchTabProps {
  config: AppConfig;
  everythingStatus: EverythingAvailability;
  everythingExePath: string | null;
  ntfsStatus: NtfsStatusInfo | null;
  onUpdate: <K extends keyof AppConfig>(key: K, val: AppConfig[K]) => void;
  onTestEverything: () => Promise<void>;
  onStartEverything: () => Promise<void>;
  onInstallNtfsService: () => Promise<void>;
  onRebuildNtfsIndex: () => Promise<void>;
  onUninstallNtfsService: () => Promise<void>;
  onMessage: (msg: string | null) => void;
}

const BACKEND_OPTIONS: { value: FileSearchBackend; label: string }[] = [
  { value: "builtin", label: "内置 NTFS" },
  { value: "everything", label: "外接 Everything" },
];

const POLICY_OPTIONS: { value: SearchModePolicy; label: string }[] = [
  { value: "isolated", label: "隔离模式" },
  { value: "hybrid", label: "混合模式" },
];

export function SearchTab(props: SearchTabProps) {
  const [ntfsBusy, setNtfsBusy] = createSignal(false);

  const runNtfsAction = async (fn: () => Promise<void>, successMsg: string) => {
    setNtfsBusy(true);
    props.onMessage(null);
    try {
      await fn();
      props.onMessage(successMsg);
    } catch (e) {
      props.onMessage(String(e));
    } finally {
      setNtfsBusy(false);
    }
  };

  const ntfsStatusSummary = () => {
    const st = props.ntfsStatus;
    if (st?.service_state === "running") {
      if (st.index_state === "ready") {
        return `运行中 · ${st.volumes.join("/")} 盘 ${st.total_files.toLocaleString()} 项 (${st.estimated_mb.toFixed(1)} MB)`;
      }
      if (st.index_state === "indexing") {
        return `正在扫描… ${st.scanned_so_far.toLocaleString()} 项`;
      }
      return st.has_snapshot ? "运行中 · 已休眠省内存" : "运行中 · 按需就绪";
    }
    return st?.service_state === "stopped"
      ? "已安装未启动"
      : "未安装（约 1.5 MB，仅首次授权）";
  };

  return (
    <>
      <SettingRow label="文件搜索引擎">
        <SegmentedControl
          value={props.config.file_search_backend}
          options={BACKEND_OPTIONS}
          onChange={(v) => props.onUpdate("file_search_backend", v)}
        />
      </SettingRow>

      <Show
        when={props.config.file_search_backend === "builtin"}
        fallback={
          <div class="p-3 rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)] space-y-1.5">
            <div class="flex items-center justify-between">
              <span class="font-medium text-[var(--text-primary)]">Everything 路径</span>
              <span class="text-[11px] text-[var(--text-secondary)]">
                {props.everythingStatus === "ready"
                  ? "已连接"
                  : props.everythingStatus === "permission_denied"
                    ? "权限受限"
                    : "未运行"}
              </span>
            </div>
            <div class="flex items-center gap-1.5">
              <input
                type="text"
                value={props.config.everything_path ?? ""}
                placeholder={props.everythingExePath || "自动探测"}
                onInput={(e) =>
                  props.onUpdate("everything_path", e.currentTarget.value || null)
                }
                class="flex-1 px-2.5 py-1 rounded-lg text-xs bg-[var(--surface-hover)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
              />
              <button
                type="button"
                onClick={props.onTestEverything}
                class="px-2.5 py-1 rounded-lg text-xs cursor-pointer bg-[var(--surface-hover)] text-[var(--text-primary)]"
              >
                检测
              </button>
              <Show when={props.everythingStatus === "not_running" && props.everythingExePath}>
                <button
                  type="button"
                  onClick={props.onStartEverything}
                  class="btn-accent px-2.5 py-1 rounded-lg text-xs cursor-pointer"
                >
                  启动
                </button>
              </Show>
            </div>
          </div>
        }
      >
        <div class="p-2.5 rounded-xl bg-[var(--surface-control)] border border-[var(--border-subtle)] flex items-center justify-between gap-2">
          <div class="min-w-0">
            <div class="font-medium text-[var(--text-primary)]">内置 NTFS 索引服务</div>
            <div class="text-[11px] text-[var(--text-muted)] truncate">
              {ntfsStatusSummary()}
            </div>
          </div>
          <div class="flex items-center gap-1.5 shrink-0">
            <Show
              when={props.ntfsStatus?.service_state === "running"}
              fallback={
                <button
                  type="button"
                  disabled={ntfsBusy()}
                  onClick={() => runNtfsAction(props.onInstallNtfsService, "内置搜索已启用")}
                  class="btn-accent px-2.5 py-1 rounded-lg text-xs cursor-pointer disabled:opacity-60"
                >
                  {ntfsBusy() ? "启用中…" : "一键启用"}
                </button>
              }
            >
              <button
                type="button"
                disabled={ntfsBusy()}
                onClick={() => runNtfsAction(props.onRebuildNtfsIndex, "全盘索引已更新")}
                class="px-2.5 py-1 rounded-lg text-xs cursor-pointer bg-[var(--surface-hover)] text-[var(--text-primary)] disabled:opacity-60"
              >
                {ntfsBusy() ? "处理中…" : "重建"}
              </button>
              <button
                type="button"
                disabled={ntfsBusy()}
                onClick={() => runNtfsAction(props.onUninstallNtfsService, "已卸载索引服务")}
                class="px-2 py-1 rounded-lg text-xs cursor-pointer bg-[var(--surface-hover)] text-[var(--text-muted)] hover:text-red-500 disabled:opacity-60"
              >
                卸载
              </button>
            </Show>
          </div>
        </div>

        <SettingRow label="闲置自动释放文件索引" compact>
          <ToggleSwitch
            checked={props.config.ntfs_recycle_with_idle}
            onChange={(v) => props.onUpdate("ntfs_recycle_with_idle", v)}
          />
        </SettingRow>

        <SettingRow label="文件名拼音首字母搜索" compact>
          <ToggleSwitch
            checked={props.config.file_pinyin_search}
            onChange={(v) => props.onUpdate("file_pinyin_search", v)}
          />
        </SettingRow>

        <SettingRow label="系统与依赖目录降权" compact>
          <ToggleSwitch
            checked={props.config.demote_system_noise}
            onChange={(v) => props.onUpdate("demote_system_noise", v)}
          />
        </SettingRow>
      </Show>

      <SettingRow label="检索联动模式">
        <SegmentedControl
          value={props.config.search_mode_policy}
          options={POLICY_OPTIONS}
          onChange={(v) => props.onUpdate("search_mode_policy", v)}
        />
      </SettingRow>

      <SettingRow label="文件模式前缀">
        <input
          type="text"
          value={props.config.file_prefix}
          onInput={(e) => props.onUpdate("file_prefix", e.currentTarget.value)}
          class="w-20 px-2.5 py-1 rounded-lg text-xs font-mono bg-[var(--surface-hover)] border border-[var(--border-subtle)] text-[var(--text-primary)] outline-none"
        />
      </SettingRow>
    </>
  );
}
