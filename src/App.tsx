import { Show, createEffect, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { listen } from "@tauri-apps/api/event";
import { APP_GRID_COLS, AppGrid } from "./components/AppGrid";
import { FileList } from "./components/FileList";
import { MiruCompanion } from "./components/MiruCompanion";
import { SearchInput, type ActiveMode } from "./components/SearchInput";
import { SettingsView } from "./components/settings/SettingsView";
import { applyAppearanceToDocument, createBackdropController } from "./lib/appearance";
import { DEFAULT_CONFIG } from "./lib/config";
import {
  api,
  takeInitialBootstrap,
  type AppConfig,
  type AppSearchResult,
  type BackdropOffsetPayload,
  type BackdropPayload,
  type BootstrapInfo,
  type EverythingAvailability,
  type EverythingQueryOutcome,
  type FileSearchItem,
  type HotkeyStatus,
  type NtfsStatusInfo,
  type ShownPayload,
  type ThemeMode,
} from "./lib/ipc";
import { createLauncherKeyHandler } from "./lib/keyboard";
import {
  computeTargetWindowHeight,
  getChromeTopPadding,
  hasFilesPanelContent,
  hasResultsPanel,
} from "./lib/layout";

export function App() {
  const initialBootstrap = takeInitialBootstrap();

  const [config, setConfig] = createSignal<AppConfig>(
    initialBootstrap?.config ?? DEFAULT_CONFIG
  );
  const [hotkeyStatus, setHotkeyStatus] = createSignal<HotkeyStatus>(
    initialBootstrap?.hotkey_status ?? {
      hotkey: "Alt+Space",
      active: true,
      error: null,
    }
  );
  const [everythingStatus, setEverythingStatus] =
    createSignal<EverythingAvailability>(
      initialBootstrap?.everything_status ?? "not_running"
    );
  const [everythingExePath, setEverythingExePath] = createSignal<string | null>(
    initialBootstrap?.everything_exe_path ?? null
  );
  const [recentApps, setRecentApps] = createSignal<AppSearchResult[]>(
    initialBootstrap?.recent_apps ?? []
  );
  const [totalApps, setTotalApps] = createSignal<number>(
    initialBootstrap?.total_apps ?? 0
  );

  const [query, setQuery] = createSignal("");
  const [mode, setMode] = createSignal<ActiveMode>("apps");
  const [showSettings, setShowSettings] = createSignal(
    initialBootstrap?.open_settings ?? false
  );
  const [recordingHotkey, setRecordingHotkey] = createSignal(false);

  const [appResults, setAppResults] = createSignal<AppSearchResult[]>([]);
  const [fileOutcome, setFileOutcome] = createSignal<EverythingQueryOutcome | null>(null);
  const [fileLoading, setFileLoading] = createSignal(false);
  const [startingEverything, setStartingEverything] = createSignal(false);
  const [installingService, setInstallingService] = createSignal(false);
  const [ntfsStatus, setNtfsStatus] = createSignal<NtfsStatusInfo | null>(null);

  const [focusZone, setFocusZone] = createSignal<"apps" | "files">("apps");
  const [appIndex, setAppIndex] = createSignal(0);
  const [fileIndex, setFileIndex] = createSignal(0);

  const [isComposing, setIsComposing] = createSignal(false);
  const [toast, setToast] = createSignal<string | null>(null);
  const [appearancePreview, setAppearancePreview] = createSignal<Pick<
    AppConfig,
    "show_mascot" | "show_mascot_bubble"
  > | null>(null);

  const mql = window.matchMedia("(prefers-color-scheme: dark)");
  const [systemDark, setSystemDark] = createSignal(mql.matches);

  const backdrop = createBackdropController();

  let inputEl: HTMLInputElement | undefined;
  let fileDebounceTimer: number | undefined;
  let toastTimer: number | undefined;
  let appSearchSeq = 0;

  const showToast = (msg: string) => {
    setToast(msg);
    if (toastTimer) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => setToast(null), 1800);
  };

  const closeSettingsAndFocus = () => {
    setAppearancePreview(null);
    applyAppearanceToDocument(config());
    setShowSettings(false);
    requestAnimationFrame(() => inputEl?.focus());
  };

  const applyBootstrap = (info: BootstrapInfo) => {
    setConfig(info.config);
    setHotkeyStatus(info.hotkey_status);
    setEverythingStatus(info.everything_status);
    setEverythingExePath(info.everything_exe_path);
    setRecentApps(info.recent_apps);
    setTotalApps(info.total_apps);
    applyAppearanceToDocument(info.config);
    backdrop.applyBackdrop(info.backdrop);
  };

  const loadBootstrap = async () => {
    try {
      const info = await api.getBootstrapInfo();
      applyBootstrap(info);
    } catch {
      // Ignore transient errors during initial mount
    }
  };

  let lastSyncedHeight =
    typeof window.__MIRU_INITIAL_HEIGHT__ === "number"
      ? window.__MIRU_INITIAL_HEIGHT__
      : -1;

  if (initialBootstrap) {
    applyAppearanceToDocument(initialBootstrap.config);
    backdrop.applyBackdrop(initialBootstrap.backdrop);
  }

  onMount(() => {
    if (initialBootstrap) {
      delete window.__MIRU_INITIAL_HEIGHT__;
    } else {
      void loadBootstrap();
    }

    if (!showSettings()) {
      inputEl?.focus();
      inputEl?.select();
    }
    // Notify Rust directly without rAF because hidden WebView2 pauses requestAnimationFrame
    void api.notifyWindowReady().then(() => {
      if (!showSettings()) {
        inputEl?.focus();
        inputEl?.select();
      }
    });

    const onMqlChange = (ev: MediaQueryListEvent) => setSystemDark(ev.matches);
    mql.addEventListener("change", onMqlChange);

    const onStorage = (ev: StorageEvent) => {
      if (ev.key === "color-scheme") {
        const val = ev.newValue;
        const theme: ThemeMode = val === "light" || val === "dark" ? val : "system";
        setConfig((c) => {
          const next = { ...c, theme };
          applyAppearanceToDocument(next);
          return next;
        });
      }
    };
    window.addEventListener("storage", onStorage);

    // Capture-phase listener guarantees Esc always returns from Settings even without an active <input>
    const onWindowKeyDown = (e: KeyboardEvent) => {
      if (e.isComposing || isComposing() || e.keyCode === 229) {
        return;
      }
      if (e.key === "Escape" && showSettings() && !recordingHotkey()) {
        e.preventDefault();
        e.stopPropagation();
        closeSettingsAndFocus();
      }
    };
    window.addEventListener("keydown", onWindowKeyDown, true);

    let unlistenShown: (() => void) | undefined;
    let unlistenSettings: (() => void) | undefined;
    let unlistenConfigUpdated: (() => void) | undefined;
    let unlistenBackdropOffset: (() => void) | undefined;
    let unlistenBackdropUpdated: (() => void) | undefined;

    listen<ShownPayload>("miru:shown", (ev) => {
      setShowSettings(false);
      setRecordingHotkey(false);
      setAppIndex(0);
      setFileIndex(0);
      setFocusZone(mode() === "files" ? "files" : "apps");
      setRecentApps(ev.payload.recent_apps);
      setTotalApps(ev.payload.total_apps);
      backdrop.applyBackdrop(ev.payload.backdrop);
      requestAnimationFrame(() => {
        inputEl?.focus();
        inputEl?.select();
      });
    }).then((fn) => {
      unlistenShown = fn;
    });

    listen("miru:open-settings", async () => {
      await loadBootstrap();
      setShowSettings(true);
    }).then((fn) => {
      unlistenSettings = fn;
    });

    listen<AppConfig>("miru:config-updated", (ev) => {
      setConfig(ev.payload);
      applyAppearanceToDocument(ev.payload);
    }).then((fn) => {
      unlistenConfigUpdated = fn;
    });

    listen<BackdropOffsetPayload>("miru:backdrop-offset", (ev) => {
      backdrop.setOffset(ev.payload.x, ev.payload.y);
    }).then((fn) => {
      unlistenBackdropOffset = fn;
    });

    listen<BackdropPayload>("miru:backdrop-updated", (ev) => {
      backdrop.applyBackdrop(ev.payload);
    }).then((fn) => {
      unlistenBackdropUpdated = fn;
    });

    onCleanup(() => {
      mql.removeEventListener("change", onMqlChange);
      window.removeEventListener("storage", onStorage);
      window.removeEventListener("keydown", onWindowKeyDown, true);
      if (fileDebounceTimer) window.clearTimeout(fileDebounceTimer);
      if (toastTimer) window.clearTimeout(toastTimer);
      unlistenShown?.();
      unlistenSettings?.();
      unlistenConfigUpdated?.();
      unlistenBackdropOffset?.();
      unlistenBackdropUpdated?.();
    });
  });

  const visibleApps = createMemo<AppSearchResult[]>(() => {
    if (mode() === "files") return [];
    const q = query().trim();
    if (!q) {
      return config().show_recent_apps ? recentApps() : [];
    }
    return appResults();
  });

  const isHybridShowingFiles = createMemo(
    () =>
      mode() === "apps" &&
      config().search_mode_policy === "hybrid" &&
      query().trim().length >= 2
  );

  const showingFilesPanel = createMemo(
    () => mode() === "files" || isHybridShowingFiles()
  );

  const visibleFiles = createMemo<FileSearchItem[]>(() => {
    if (!showingFilesPanel()) return [];
    return fileOutcome()?.items ?? [];
  });

  const runAppSearch = async (q: string) => {
    if (mode() === "files") return;
    const seq = ++appSearchSeq;
    setAppIndex(0);
    setFocusZone("apps");
    if (!q.trim()) {
      setAppResults([]);
      return;
    }
    const resp = await api.searchApps(q, 21);
    if (seq !== appSearchSeq || mode() === "files") return;
    setAppResults(resp.items);
    setAppIndex(0);
    setFocusZone("apps");
  };

  const refreshFileEngineProbe = async () => {
    void api.hydrateNtfsIndex();
    const [st, exe] = await api.probeEverythingStatus();
    setEverythingStatus(st);
    setEverythingExePath(exe);
  };

  const scheduleFileSearch = (q: string, maxResults: number) => {
    if (fileDebounceTimer) window.clearTimeout(fileDebounceTimer);
    const trimmed = q.trim();
    if (!trimmed) {
      setFileLoading(false);
      setFileOutcome(null);
      setFileIndex(0);
      return;
    }

    setFileLoading(true);
    fileDebounceTimer = window.setTimeout(async () => {
      try {
        const res = await api.searchFiles(trimmed, maxResults);
        if (res !== null) {
          setFileOutcome(res);
          setEverythingStatus(res.status);
          setFileIndex(0);
          if (mode() === "files" || visibleApps().length === 0) {
            setFocusZone("files");
          }
          if (res.status === "indexing") {
            fileDebounceTimer = window.setTimeout(() => {
              if (query().trim() === trimmed) {
                scheduleFileSearch(trimmed, maxResults);
              }
            }, 450);
          }
        }
      } catch (e) {
        showToast(String(e));
      } finally {
        setFileLoading(false);
      }
    }, 60);
  };

  const handleInput = (val: string) => {
    const prefix = config().file_prefix || "f ";
    if (mode() === "apps" && prefix && val.startsWith(prefix)) {
      const stripped = val.slice(prefix.length);
      setMode("files");
      setQuery(stripped);
      setFocusZone("files");
      setAppResults([]);
      void refreshFileEngineProbe();
      scheduleFileSearch(stripped, 40);
      return;
    }

    setQuery(val);
    if (mode() === "files") {
      scheduleFileSearch(val, 40);
    } else {
      void runAppSearch(val);
      if (config().search_mode_policy === "hybrid" && val.trim().length >= 2) {
        scheduleFileSearch(val, 6);
      } else {
        if (fileDebounceTimer) window.clearTimeout(fileDebounceTimer);
        setFileOutcome(null);
        setFileLoading(false);
      }
    }
  };

  const toggleMode = () => {
    if (mode() === "apps") {
      setMode("files");
      setFocusZone("files");
      setAppResults([]);
      void refreshFileEngineProbe();
      if (query().trim()) {
        scheduleFileSearch(query(), 40);
      }
    } else {
      setMode("apps");
      setFocusZone("apps");
      setFileOutcome(null);
      setFileLoading(false);
      void runAppSearch(query());
    }
    requestAnimationFrame(() => inputEl?.focus());
  };

  const launchApp = async (app: AppSearchResult, asAdmin: boolean) => {
    try {
      await api.launchApp(app.id, query(), asAdmin);
      setQuery("");
      setAppResults([]);
      setMode("apps");
    } catch (e) {
      showToast(String(e));
    }
  };

  const openFile = async (item: FileSearchItem, asAdmin: boolean) => {
    try {
      await api.executeFileAction(asAdmin ? "open_admin" : "open", item.full_path);
      setQuery("");
      setFileOutcome(null);
    } catch (e) {
      showToast(String(e));
    }
  };

  const revealFile = async (item: FileSearchItem) => {
    try {
      await api.executeFileAction("reveal", item.full_path);
    } catch (e) {
      showToast(String(e));
    }
  };

  const installNtfsServiceFlow = async () => {
    setInstallingService(true);
    try {
      const st = await api.installNtfsService();
      setNtfsStatus(st);
      setEverythingStatus(st.index_state === "ready" ? "ready" : "indexing");
      setFileOutcome(null);
      if (st.index_state !== "ready") {
        for (let i = 0; i < 25; i++) {
          await new Promise((r) => setTimeout(r, 350));
          const latest = await api.getNtfsStatus();
          setNtfsStatus(latest);
          if (latest.index_state === "ready") {
            setEverythingStatus("ready");
            break;
          }
        }
      }
      if (query().trim()) {
        scheduleFileSearch(query(), mode() === "files" ? 40 : 6);
      }
    } catch (e) {
      showToast(String(e));
    } finally {
      setInstallingService(false);
    }
  };

  const switchToExternalEverything = async () => {
    try {
      const nextCfg: AppConfig = { ...config(), file_search_backend: "everything" };
      const info = await api.saveSettings(nextCfg);
      setConfig(info.config);
      setEverythingStatus(info.everything_status);
      setEverythingExePath(info.everything_exe_path);
      setFileOutcome(null);
      if (query().trim() && info.everything_status === "ready") {
        scheduleFileSearch(query(), mode() === "files" ? 40 : 6);
      }
    } catch (e) {
      showToast(String(e));
    }
  };

  const startEverything = async () => {
    setStartingEverything(true);
    try {
      const outcome = await api.startEverythingBg();
      setEverythingStatus(outcome.status);
      setFileOutcome(outcome);
      if (outcome.status === "ready" && query().trim()) {
        scheduleFileSearch(query(), mode() === "files" ? 40 : 6);
      } else if (outcome.status === "permission_denied") {
        showToast("Everything 受管理员 UIPI 限制");
      }
    } catch (e) {
      showToast(String(e));
    } finally {
      setStartingEverything(false);
    }
  };

  const handleKeyDown = createLauncherKeyHandler({
    inputEl: () => inputEl,
    isComposing,
    showSettings,
    recordingHotkey,
    query,
    mode,
    focusZone,
    visibleApps,
    visibleFiles,
    appIndex,
    fileIndex,
    activeFileStatus: () => fileOutcome()?.status ?? everythingStatus(),
    everythingExePath,
    appGridCols: APP_GRID_COLS,
    onCloseSettings: closeSettingsAndFocus,
    onClearQuery: () => handleInput(""),
    onToggleMode: toggleMode,
    onHideWindow: () => void api.hideMainWindow(),
    onSetFocusZone: setFocusZone,
    onSetAppIndex: setAppIndex,
    onSetFileIndex: setFileIndex,
    onLaunchApp: (app, asAdmin) => void launchApp(app, asAdmin),
    onRevealApp: (app) =>
      void api.revealAppLocation(app.id).catch((err) => showToast(String(err))),
    onOpenFile: (file, asAdmin) => void openFile(file, asAdmin),
    onRevealFile: (file) => void revealFile(file),
    onCopyText: (fullPath, message) =>
      void api
        .executeFileAction("copy_path", fullPath)
        .then(() => showToast(message))
        .catch((err) => showToast(String(err))),
    onCopyFile: (fullPath, message) =>
      void api
        .executeFileAction("copy_file", fullPath)
        .then(() => showToast(message))
        .catch((err) => showToast(String(err))),
    onInstallNtfsService: () => void installNtfsServiceFlow(),
    onStartEverything: () => void startEverything(),
  });

  const openSettings = () => {
    void loadBootstrap().finally(() => setShowSettings(true));
  };

  const hasFilesContent = createMemo(() =>
    hasFilesPanelContent({
      showingFilesPanel: showingFilesPanel(),
      fileOutcome: fileOutcome(),
      everythingStatus: everythingStatus(),
      visibleFilesCount: visibleFiles().length,
      fileLoading: fileLoading(),
      query: query(),
    })
  );

  const hasPanel = createMemo(() =>
    hasResultsPanel({
      showSettings: showSettings(),
      visibleAppsCount: visibleApps().length,
      hasFilesContent: hasFilesContent(),
      mode: mode(),
      query: query(),
      isHybridShowingFiles: isHybridShowingFiles(),
    })
  );

  const effectiveShowMascot = () => appearancePreview()?.show_mascot ?? config().show_mascot;
  const effectiveShowBubble = () =>
    appearancePreview()?.show_mascot_bubble ?? config().show_mascot_bubble;
  const stageTopPadding = () => getChromeTopPadding(effectiveShowMascot());

  const targetHeight = createMemo(() =>
    computeTargetWindowHeight({
      showSettings: showSettings(),
      hasPanel: hasPanel(),
      showMascot: effectiveShowMascot(),
      appsCount: visibleApps().length,
      appGridCols: APP_GRID_COLS,
      filesCount: visibleFiles().length,
      showingFilesPanel: showingFilesPanel(),
      isHybridShowingFiles: isHybridShowingFiles(),
      mode: mode(),
      query: query(),
      fileOutcome: fileOutcome(),
      everythingStatus: everythingStatus(),
      fileLoading: fileLoading(),
    })
  );

  createEffect(() => {
    const h = targetHeight();
    if (h === lastSyncedHeight) {
      return;
    }
    lastSyncedHeight = h;
    requestAnimationFrame(() => {
      void api.resizeMainWindow(h);
    });
  });

  return (
    <div
      class="launcher-stage"
      style={{ "--stage-top": `${stageTopPadding()}px` }}
      onClick={(e) => {
        if (e.target === e.currentTarget) {
          void api.hideMainWindow();
        }
      }}
    >
      <div class="pill-anchor">
        <MiruCompanion
          showMascot={effectiveShowMascot()}
          showBubble={effectiveShowBubble()}
          isTyping={query().trim().length > 0}
          mode={mode()}
          hotkey={config().hotkey}
        />

        <SearchInput
          query={query()}
          mode={mode()}
          policy={config().search_mode_policy}
          filePrefix={config().file_prefix}
          showSettings={showSettings()}
          inputRef={(el) => {
            inputEl = el;
          }}
          onInput={handleInput}
          onToggleMode={toggleMode}
          onToggleSettings={() => {
            if (showSettings()) {
              closeSettingsAndFocus();
            } else {
              openSettings();
            }
          }}
          onCompositionStart={() => setIsComposing(true)}
          onCompositionEnd={() => {
            setTimeout(() => setIsComposing(false), 0);
          }}
          onKeyDown={handleKeyDown}
        />
      </div>

      <Show when={hasPanel()}>
        <div class="glass-panel flex-1 min-h-0">
          <div class="glass-backdrop" />

          <div class="glass-content flex-1 min-h-0 flex flex-col">
            <Show
              when={!showSettings()}
              fallback={
                <SettingsView
                  config={config()}
                  hotkeyStatus={hotkeyStatus()}
                  everythingStatus={everythingStatus()}
                  everythingExePath={everythingExePath()}
                  ntfsStatus={ntfsStatus()}
                  totalApps={totalApps()}
                  systemDark={systemDark()}
                  onSave={async (newCfg) => {
                    const info = await api.saveSettings(newCfg);
                    setAppearancePreview(null);
                    setConfig(info.config);
                    setHotkeyStatus(info.hotkey_status);
                    setEverythingStatus(info.everything_status);
                    setEverythingExePath(info.everything_exe_path);
                    setTotalApps(info.total_apps);
                    applyAppearanceToDocument(info.config);
                    const ns = await api.getNtfsStatus();
                    setNtfsStatus(ns);
                  }}
                  onPreviewAppearance={(draftCfg) => {
                    applyAppearanceToDocument(draftCfg);
                    setAppearancePreview({
                      show_mascot: draftCfg.show_mascot,
                      show_mascot_bubble: draftCfg.show_mascot_bubble,
                    });
                  }}
                  onRetryHotkey={async (hk) => {
                    const st = await api.rebindHotkeyRetry(hk);
                    setHotkeyStatus(st);
                  }}
                  onRebuildIndex={async () => {
                    const cnt = await api.rebuildAppIndex();
                    setTotalApps(cnt);
                    return cnt;
                  }}
                  onTestEverything={async () => {
                    const [st, exe] = await api.probeEverythingStatus();
                    setEverythingStatus(st);
                    setEverythingExePath(exe);
                  }}
                  onStartEverything={startEverything}
                  onRefreshNtfsStatus={async () => {
                    setNtfsStatus(await api.getNtfsStatus());
                  }}
                  onInstallNtfsService={installNtfsServiceFlow}
                  onUninstallNtfsService={async () => {
                    const st = await api.uninstallNtfsService();
                    setNtfsStatus(st);
                    setEverythingStatus("service_not_installed");
                    setFileOutcome(null);
                  }}
                  onRebuildNtfsIndex={async () => {
                    const st = await api.rebuildNtfsIndex();
                    setNtfsStatus(st);
                    setEverythingStatus("ready");
                  }}
                  onRecordingChange={setRecordingHotkey}
                  onClose={closeSettingsAndFocus}
                />
              }
            >
              <div class="flex-1 min-h-0 results-scroller">
                <Show when={visibleApps().length > 0}>
                  <AppGrid
                    title={!query().trim() ? "最近常用" : undefined}
                    apps={visibleApps()}
                    selectedIndex={appIndex()}
                    isFocusZone={focusZone() === "apps"}
                    onSelect={(idx) => {
                      setFocusZone("apps");
                      setAppIndex(idx);
                      inputEl?.focus();
                    }}
                    onLaunch={(app, asAdmin) => void launchApp(app, asAdmin)}
                  />
                </Show>

                <Show
                  when={
                    mode() === "apps" &&
                    query().trim().length > 0 &&
                    visibleApps().length === 0 &&
                    !isHybridShowingFiles()
                  }
                >
                  <div class="px-4 py-4 text-center text-xs text-[var(--text-secondary)]">
                    未找到匹配应用，按 <span class="kbd-chip">Tab</span> 切换文件搜索
                  </div>
                </Show>

                <Show when={showingFilesPanel()}>
                  <FileList
                    query={query()}
                    outcome={fileOutcome()}
                    everythingStatus={everythingStatus()}
                    everythingExePath={everythingExePath()}
                    loading={fileLoading()}
                    startingEverything={startingEverything()}
                    installingService={installingService()}
                    selectedIndex={fileIndex()}
                    isFocusZone={focusZone() === "files"}
                    showTopDivider={visibleApps().length > 0}
                    onSelect={(idx) => {
                      setFocusZone("files");
                      setFileIndex(idx);
                      inputEl?.focus();
                    }}
                    onOpenFile={(item, asAdmin) => void openFile(item, asAdmin)}
                    onRevealFile={(item) => void revealFile(item)}
                    onStartEverything={() => void startEverything()}
                    onInstallNtfsService={() => void installNtfsServiceFlow()}
                    onUseExternalEverything={() => void switchToExternalEverything()}
                    onOpenSettings={openSettings}
                  />
                </Show>
              </div>
            </Show>
          </div>
        </div>
      </Show>

      {/* Transient toast only on clipboard copy or error */}
      <Show when={toast()}>
        <div class="fixed bottom-8 left-1/2 -translate-x-1/2 z-50 px-3 py-1 rounded-full text-[11.5px] font-medium bg-[var(--surface-selected)] border border-[var(--border-selected)] text-[var(--text-primary)] shadow-md backdrop-blur-md">
          {toast()}
        </div>
      </Show>
    </div>
  );
}
