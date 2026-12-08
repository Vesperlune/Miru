import { For, Show, createEffect, createSignal } from "solid-js";
import {
  compactPath,
  formatBytes,
  formatRelativeTime,
  splitHighlightSegments,
  splitQueryMatchSegments,
} from "../lib/format";
import {
  iconUrl,
  type EverythingAvailability,
  type EverythingQueryOutcome,
  type FileSearchItem,
} from "../lib/ipc";

interface FileListProps {
  query: string;
  outcome: EverythingQueryOutcome | null;
  everythingStatus: EverythingAvailability;
  everythingExePath: string | null;
  loading: boolean;
  startingEverything: boolean;
  installingService?: boolean;
  selectedIndex: number;
  isFocusZone: boolean;
  showTopDivider?: boolean;
  onSelect: (index: number) => void;
  onOpenFile: (item: FileSearchItem, asAdmin: boolean) => void;
  onRevealFile: (item: FileSearchItem) => void;
  onStartEverything: () => void;
  onInstallNtfsService?: () => void;
  onUseExternalEverything?: () => void;
  onOpenSettings: () => void;
}

function FileIcon(props: { iconKey: string; isDir: boolean }) {
  const [failed, setFailed] = createSignal(false);
  const url = () => iconUrl(props.iconKey);

  return (
    <Show
      when={!failed() && url()}
      fallback={
        <div class="w-6 h-6 rounded-md flex items-center justify-center shrink-0 bg-[var(--surface-control)] text-[var(--accent-fg)]">
          <Show
            when={props.isDir}
            fallback={
              <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
                <path d="M14 2v6h6" />
              </svg>
            }
          >
            <svg class="w-3.5 h-3.5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
            </svg>
          </Show>
        </div>
      }
    >
      <img
        src={url()}
        alt=""
        decoding="async"
        class="w-6 h-6 object-contain shrink-0 pointer-events-none"
        onError={() => setFailed(true)}
      />
    </Show>
  );
}

export function FileList(props: FileListProps) {
  let rowRefs: (HTMLDivElement | undefined)[] = [];

  createEffect(() => {
    const idx = props.selectedIndex;
    if (props.isFocusZone && idx >= 0 && rowRefs[idx]) {
      rowRefs[idx]?.scrollIntoView({ block: "nearest" });
    }
  });

  const effectiveStatus = (): EverythingAvailability =>
    props.outcome?.status ?? props.everythingStatus;

  const items = () => props.outcome?.items ?? [];

  return (
    <div
      data-tauri-drag-region
      class={`px-3.5 py-2.5 ${
        props.showTopDivider ? "border-t border-[var(--border-subtle)]" : ""
      }`}
    >
      <Show when={props.loading}>
        <div class="px-1.5 mb-1 text-[11px] text-[var(--text-muted)]">正在检索…</div>
      </Show>

      {/* Built-in NTFS Service not installed prompt */}
      <Show when={effectiveStatus() === "service_not_installed"}>
        <div class="p-3 rounded-2xl border border-[var(--border-subtle)] bg-[var(--surface-control)] flex items-center justify-between gap-3">
          <div class="min-w-0">
            <div class="text-[13px] font-medium text-[var(--text-primary)]">
              启用内置全盘极速搜索（NTFS）
            </div>
            <p class="text-[11.5px] leading-snug text-[var(--text-secondary)] mt-0.5">
              一键安装极简后台服务（约 1.5 MB），仅首次授权，永久免弹窗且支持拼音搜文件。
            </p>
          </div>
          <div class="flex flex-col items-end gap-1 shrink-0">
            <button
              type="button"
              disabled={props.installingService}
              onClick={() => props.onInstallNtfsService?.()}
              class="btn-accent px-3.5 py-1.5 rounded-xl text-xs font-medium cursor-pointer hover:opacity-90 disabled:opacity-60"
            >
              {props.installingService ? "安装中…" : "一键启用 (Enter)"}
            </button>
            <button
              type="button"
              onClick={() => props.onUseExternalEverything?.()}
              class="text-[11px] text-[var(--text-muted)] hover:text-[var(--accent-fg)] cursor-pointer"
            >
              改用外接 Everything
            </button>
          </div>
        </div>
      </Show>

      {/* Built-in NTFS Indexing progress */}
      <Show when={effectiveStatus() === "indexing"}>
        <div class="p-3 rounded-2xl border border-[var(--border-subtle)] bg-[var(--surface-control)] flex items-center gap-2.5">
          <span class="w-2 h-2 rounded-full bg-[var(--accent-color)] animate-pulse shrink-0" />
          <span class="text-[12.5px] font-medium text-[var(--text-primary)]">
            正在建立全盘 NTFS 索引…（首次约 1–3 秒，完成后自动出结果）
          </span>
        </div>
      </Show>

      {/* Everything not running prompt */}
      <Show when={effectiveStatus() === "not_running"}>
        <div class="p-3 rounded-2xl border border-[var(--border-subtle)] bg-[var(--surface-control)] flex items-center justify-between gap-3">
          <div class="min-w-0">
            <div class="text-[13px] font-medium text-[var(--text-primary)]">
              Everything 未在后台运行
            </div>
            <Show when={props.everythingExePath}>
              <div class="text-[11px] text-[var(--text-muted)] mt-0.5 truncate">
                {props.everythingExePath}
              </div>
            </Show>
          </div>
          <Show
            when={props.everythingExePath}
            fallback={
              <button
                type="button"
                onClick={props.onOpenSettings}
                class="px-3 py-1.5 rounded-xl text-xs font-medium cursor-pointer bg-[var(--surface-hover)] text-[var(--text-primary)] shrink-0"
              >
                配置路径
              </button>
            }
          >
            <button
              type="button"
              disabled={props.startingEverything}
              onClick={props.onStartEverything}
              class="btn-accent px-3.5 py-1.5 rounded-xl text-xs font-medium cursor-pointer hover:opacity-90 disabled:opacity-60 shrink-0"
            >
              {props.startingEverything ? "启动中…" : "后台启动 (Enter)"}
            </button>
          </Show>
        </div>
      </Show>

      {/* UIPI Permission Denied prompt */}
      <Show when={effectiveStatus() === "permission_denied"}>
        <div class="p-3 rounded-2xl border border-amber-500/30 bg-[var(--surface-control)] space-y-1.5">
          <div class="flex items-center justify-between gap-2">
            <span class="text-[13px] font-medium text-amber-600 dark:text-amber-400">
              Everything 权限隔离拦截（UIPI）
            </span>
            <button
              type="button"
              onClick={props.onOpenSettings}
              class="text-xs text-[var(--accent-fg)] hover:underline cursor-pointer"
            >
              设置
            </button>
          </div>
          <p class="text-[11.5px] leading-relaxed text-[var(--text-secondary)]">
            请在 Everything → 工具 → 选项 → 常规 中勾选“Everything 服务”并取消“以管理员身份运行”。
          </p>
        </div>
      </Show>

      {/* File results list */}
      <Show when={effectiveStatus() === "ready"}>
        <Show
          when={items().length > 0}
          fallback={
            <Show when={props.query.trim().length > 0 && !props.loading}>
              <div class="py-5 text-center text-xs text-[var(--text-muted)]">
                未找到匹配的文件
              </div>
            </Show>
          }
        >
          <div class="space-y-0.5">
            <For each={items()}>
              {(item, idx) => {
                const isSelected = () => props.isFocusZone && idx() === props.selectedIndex;
                const nameSegments = () =>
                  item.match_ranges && item.match_ranges.length > 0
                    ? splitHighlightSegments(item.name, item.match_ranges)
                    : splitQueryMatchSegments(item.name, props.query);
                const metaSize = () => formatBytes(item.size);
                const metaTime = () => formatRelativeTime(item.modified_ms);

                return (
                  <div
                    ref={(el) => {
                      rowRefs[idx()] = el;
                    }}
                    onMouseDown={(e) => e.preventDefault()}
                    onClick={() => props.onSelect(idx())}
                    onDblClick={(e) => {
                      props.onSelect(idx());
                      if (e.ctrlKey && !e.shiftKey) {
                        props.onRevealFile(item);
                      } else {
                        props.onOpenFile(item, e.ctrlKey && e.shiftKey);
                      }
                    }}
                    class={`file-row flex items-center gap-2.5 px-2.5 py-1.5 rounded-xl border border-transparent cursor-pointer ${
                      isSelected()
                        ? "file-row-selected"
                        : "hover:bg-[var(--surface-hover)]"
                    }`}
                  >
                    <FileIcon iconKey={item.icon_key} isDir={item.is_dir} />

                    <div class="flex-1 min-w-0">
                      <div class="text-[13.5px] font-medium text-[var(--text-primary)] app-label-text truncate">
                        <For each={nameSegments()}>
                          {(seg) =>
                            seg.highlight ? (
                              <mark class="hit-mark">{seg.text}</mark>
                            ) : (
                              <span>{seg.text}</span>
                            )
                          }
                        </For>
                      </div>
                      <div class="text-[11px] text-[var(--text-muted)] truncate">
                        {compactPath(item.path)}
                      </div>
                    </div>

                    <div class="text-right shrink-0 pl-2">
                      <div class="text-[11px] font-medium text-[var(--text-secondary)]">
                        {metaSize()}
                      </div>
                      <Show when={metaTime()}>
                        <div class="text-[10.5px] text-[var(--text-muted)]">
                          {metaTime()}
                        </div>
                      </Show>
                    </div>
                  </div>
                );
              }}
            </For>
          </div>
        </Show>
      </Show>
    </div>
  );
}
