import { getCurrentWindow } from "@tauri-apps/api/window";
import { Show, onCleanup } from "solid-js";
import type { SearchModePolicy } from "../lib/ipc";

export type ActiveMode = "apps" | "files";

interface SearchInputProps {
  query: string;
  mode: ActiveMode;
  policy: SearchModePolicy;
  filePrefix: string;
  showSettings: boolean;
  inputRef: (el: HTMLInputElement) => void;
  onInput: (val: string) => void;
  onToggleMode: () => void;
  onToggleSettings: () => void;
  onCompositionStart: () => void;
  onCompositionEnd: () => void;
  onKeyDown: (e: KeyboardEvent) => void;
}

export function SearchInput(props: SearchInputProps) {
  let activeDragCleanup: (() => void) | undefined;

  onCleanup(() => {
    activeDragCleanup?.();
  });

  const handleInputPointerDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    if (props.query.length > 0 && !e.altKey) return;

    const startX = e.clientX;
    const startY = e.clientY;
    activeDragCleanup?.();

    const cleanup = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", cleanup);
      window.removeEventListener("pointercancel", cleanup);
      activeDragCleanup = undefined;
    };

    const onMove = (ev: PointerEvent) => {
      if (Math.hypot(ev.clientX - startX, ev.clientY - startY) > 5) {
        cleanup();
        void getCurrentWindow().startDragging();
      }
    };

    activeDragCleanup = cleanup;
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", cleanup);
    window.addEventListener("pointercancel", cleanup);
  };

  const placeholder = () => {
    if (props.mode === "files") {
      return "搜索文件（支持 *.pdf、ext:md;txt、dm:today）";
    }
    if (props.policy === "hybrid") {
      return "搜索应用与文件…";
    }
    return "搜索应用或按 Tab 切换全盘文件…";
  };

  return (
    <div class="glass-pill">
      <div class="glass-backdrop" />
      <div
        class="glass-content h-full flex items-center gap-3 px-5"
        data-tauri-drag-region
      >
        {/* Clean minimal search icon */}
        <div
          class="flex items-center justify-center shrink-0 text-[var(--text-secondary)]"
          data-tauri-drag-region
        >
          <svg
            class="w-[18px] h-[18px] pointer-events-none"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
          >
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.5-3.5" stroke-linecap="round" />
          </svg>
        </div>

        {/* Subtle compact file prefix badge only when actively in files mode */}
        <Show when={!props.showSettings && props.mode === "files"}>
          <button
            type="button"
            onClick={props.onToggleMode}
            title="返回应用搜索 (Tab / Backspace)"
            class="inline-flex items-center gap-1 px-2 py-0.5 rounded-full text-[11.5px] font-medium cursor-pointer bg-[var(--surface-selected)] text-[var(--accent-fg)] border border-[var(--border-selected)] shrink-0"
          >
            <svg
              class="w-3 h-3"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
            >
              <path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z" />
              <path d="M14 2v6h6" />
            </svg>
            <span>文件</span>
          </button>
        </Show>

        {/* Main query input or clean Settings title */}
        <Show
          when={!props.showSettings}
          fallback={
            <div
              class="flex-1 h-full flex items-center text-[16px] font-medium tracking-tight text-[var(--text-primary)]"
              data-tauri-drag-region
            >
              设置
            </div>
          }
        >
          <input
            ref={props.inputRef}
            type="text"
            value={props.query}
            onPointerDown={handleInputPointerDown}
            onInput={(e) => props.onInput(e.currentTarget.value)}
            onCompositionStart={props.onCompositionStart}
            onCompositionEnd={props.onCompositionEnd}
            onKeyDown={props.onKeyDown}
            placeholder={placeholder()}
            spellcheck={false}
            autocomplete="off"
            autofocus
            class="flex-1 min-w-0 bg-transparent border-0 outline-none text-[16.5px] leading-snug text-[var(--text-primary)] placeholder:text-[14px] placeholder:text-[var(--text-muted)]"
          />
        </Show>

        {/* Three-dot minimal menu/settings button */}
        <button
          type="button"
          onClick={props.onToggleSettings}
          title={props.showSettings ? "返回搜索" : "设置"}
          class={`w-8 h-8 rounded-full flex items-center justify-center cursor-pointer transition-colors shrink-0 ${
            props.showSettings
              ? "bg-[var(--surface-selected)] text-[var(--accent-fg)]"
              : "text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]"
          }`}
        >
          <svg class="w-[18px] h-[18px]" viewBox="0 0 24 24" fill="currentColor">
            <circle cx="5.5" cy="12" r="1.75" />
            <circle cx="12" cy="12" r="1.75" />
            <circle cx="18.5" cy="12" r="1.75" />
          </svg>
        </button>
      </div>
    </div>
  );
}
