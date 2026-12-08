import { For, Show, createEffect, createSignal } from "solid-js";
import { splitHighlightSegments } from "../lib/format";
import { iconUrl, type AppSearchResult } from "../lib/ipc";

export const APP_GRID_COLS = 7;

interface AppGridProps {
  title?: string;
  apps: AppSearchResult[];
  selectedIndex: number;
  isFocusZone: boolean;
  onSelect: (index: number) => void;
  onLaunch: (app: AppSearchResult, asAdmin: boolean) => void;
}

function AppIcon(props: { iconKey: string; name: string }) {
  const [failed, setFailed] = createSignal(false);
  const url = () => iconUrl(props.iconKey);
  const initial = () => Array.from(props.name.trim())[0]?.toUpperCase() || "A";

  return (
    <Show
      when={!failed() && url()}
      fallback={
        <div class="w-8 h-8 rounded-[10px] flex items-center justify-center text-xs font-semibold bg-[var(--surface-selected)] text-[var(--accent-fg)]">
          {initial()}
        </div>
      }
    >
      <img
        src={url()}
        alt=""
        decoding="async"
        class="w-8 h-8 object-contain drop-shadow-[0_2px_4px_rgba(15,23,42,0.16)] pointer-events-none"
        onError={() => setFailed(true)}
      />
    </Show>
  );
}

export function AppGrid(props: AppGridProps) {
  let cardRefs: (HTMLButtonElement | undefined)[] = [];

  createEffect(() => {
    const idx = props.selectedIndex;
    if (props.isFocusZone && idx >= 0 && cardRefs[idx]) {
      cardRefs[idx]?.scrollIntoView({ block: "nearest" });
    }
  });

  return (
    <div class="px-3.5 pt-2.5 pb-2.5" data-tauri-drag-region>
      <Show when={props.title}>
        <div
          class="px-1.5 mb-1.5 text-[11px] font-medium tracking-wide text-[var(--text-muted)]"
          data-tauri-drag-region
        >
          {props.title}
        </div>
      </Show>

      <div class="grid grid-cols-7 gap-1.5" data-tauri-drag-region>
        <For each={props.apps}>
          {(app, idx) => {
            const isSelected = () => props.isFocusZone && idx() === props.selectedIndex;
            const segments = () => splitHighlightSegments(app.name, app.match_ranges);

            return (
              <button
                ref={(el) => {
                  cardRefs[idx()] = el;
                }}
                type="button"
                tabIndex={-1}
                title={`${app.name}\n${app.subtitle}`}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => props.onSelect(idx())}
                onDblClick={(e) => {
                  props.onSelect(idx());
                  props.onLaunch(app, e.ctrlKey && e.shiftKey);
                }}
                class={`app-card flex flex-col items-center justify-start px-1.5 py-2.5 rounded-2xl border border-transparent cursor-pointer text-center outline-none ${
                  isSelected()
                    ? "app-card-selected"
                    : "hover:bg-[var(--surface-hover)]"
                }`}
              >
                <div class="mb-2 flex items-center justify-center">
                  <AppIcon iconKey={app.icon_key} name={app.name} />
                </div>

                <div class="w-full text-[12.5px] leading-[1.32] font-[450] tracking-[-0.01em] text-[var(--text-primary)] app-label-text line-clamp-2 break-words">
                  <For each={segments()}>
                    {(seg) =>
                      seg.highlight ? (
                        <mark class="hit-mark">{seg.text}</mark>
                      ) : (
                        <span>{seg.text}</span>
                      )
                    }
                  </For>
                </div>
              </button>
            );
          }}
        </For>
      </div>
    </div>
  );
}
