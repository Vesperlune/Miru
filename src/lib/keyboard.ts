import type { ActiveMode } from "../components/SearchInput";
import type { AppSearchResult, EverythingAvailability, FileSearchItem } from "./ipc";

export interface LauncherKeyHandlerDeps {
  inputEl: () => HTMLInputElement | undefined;
  isComposing: () => boolean;
  showSettings: () => boolean;
  recordingHotkey: () => boolean;
  query: () => string;
  mode: () => ActiveMode;
  focusZone: () => "apps" | "files";
  visibleApps: () => AppSearchResult[];
  visibleFiles: () => FileSearchItem[];
  appIndex: () => number;
  fileIndex: () => number;
  activeFileStatus: () => EverythingAvailability;
  everythingExePath: () => string | null;
  appGridCols: number;
  onCloseSettings: () => void;
  onClearQuery: () => void;
  onToggleMode: () => void;
  onHideWindow: () => void;
  onSetFocusZone: (zone: "apps" | "files") => void;
  onSetAppIndex: (updater: number | ((prev: number) => number)) => void;
  onSetFileIndex: (updater: number | ((prev: number) => number)) => void;
  onLaunchApp: (app: AppSearchResult, asAdmin: boolean) => void;
  onRevealApp: (app: AppSearchResult) => void;
  onOpenFile: (file: FileSearchItem, asAdmin: boolean) => void;
  onRevealFile: (file: FileSearchItem) => void;
  onCopyText: (fullPath: string, toastMessage: string) => void;
  onCopyFile: (fullPath: string, toastMessage: string) => void;
  onInstallNtfsService: () => void;
  onStartEverything: () => void;
}

export function createLauncherKeyHandler(deps: LauncherKeyHandlerDeps) {
  return (e: KeyboardEvent) => {
    if (e.isComposing || deps.isComposing() || e.keyCode === 229) {
      return;
    }

    if (e.key === "Escape") {
      e.preventDefault();
      if (deps.showSettings()) {
        if (!deps.recordingHotkey()) {
          deps.onCloseSettings();
        }
        return;
      }
      if (deps.query().length > 0) {
        deps.onClearQuery();
        return;
      }
      if (deps.mode() === "files") {
        deps.onToggleMode();
        return;
      }
      deps.onHideWindow();
      return;
    }

    if (deps.showSettings()) return;

    if (e.key === "Tab") {
      e.preventDefault();
      deps.onToggleMode();
      return;
    }

    if (e.key === "Backspace" && deps.mode() === "files" && deps.query().length === 0) {
      e.preventDefault();
      deps.onToggleMode();
      return;
    }

    if (e.altKey && !e.ctrlKey && e.key >= "1" && e.key <= "9") {
      const idx = Number(e.key) - 1;
      const app = deps.visibleApps()[idx];
      if (app) {
        e.preventDefault();
        deps.onLaunchApp(app, false);
        return;
      }
    }

    const apps = deps.visibleApps();
    const files = deps.visibleFiles();
    const appsLen = apps.length;
    const filesLen = files.length;

    if (e.key === "ArrowRight" && deps.focusZone() === "apps" && appsLen > 0) {
      e.preventDefault();
      deps.onSetAppIndex((i) => (i + 1) % appsLen);
      return;
    }
    if (e.key === "ArrowLeft" && deps.focusZone() === "apps" && appsLen > 0) {
      e.preventDefault();
      deps.onSetAppIndex((i) => (i - 1 + appsLen) % appsLen);
      return;
    }

    if (e.key === "ArrowDown") {
      e.preventDefault();
      if (deps.focusZone() === "apps" && appsLen > 0) {
        const next = deps.appIndex() + deps.appGridCols;
        if (next < appsLen) {
          deps.onSetAppIndex(next);
        } else if (filesLen > 0) {
          deps.onSetFocusZone("files");
          deps.onSetFileIndex(0);
        } else {
          deps.onSetAppIndex(appsLen - 1);
        }
      } else if (filesLen > 0) {
        deps.onSetFocusZone("files");
        deps.onSetFileIndex((i) => (i + 1) % filesLen);
      }
      return;
    }

    if (e.key === "ArrowUp") {
      e.preventDefault();
      if (deps.focusZone() === "files" && filesLen > 0) {
        if (deps.fileIndex() > 0) {
          deps.onSetFileIndex((i) => i - 1);
        } else if (appsLen > 0) {
          deps.onSetFocusZone("apps");
          deps.onSetAppIndex(appsLen - 1);
        } else {
          deps.onSetFileIndex(filesLen - 1);
        }
      } else if (appsLen > 0) {
        const prev = deps.appIndex() - deps.appGridCols;
        deps.onSetAppIndex(prev >= 0 ? prev : 0);
      }
      return;
    }

    if (e.key === "Enter") {
      e.preventDefault();
      const activeFileSt = deps.activeFileStatus();
      if (deps.mode() === "files" || deps.focusZone() === "files") {
        if (activeFileSt === "service_not_installed") {
          deps.onInstallNtfsService();
          return;
        }
        if (activeFileSt === "not_running" && deps.everythingExePath()) {
          deps.onStartEverything();
          return;
        }
      }

      if (deps.focusZone() === "apps" && appsLen > 0) {
        const app = apps[deps.appIndex()];
        if (!app) return;
        if (e.ctrlKey && !e.shiftKey) {
          deps.onRevealApp(app);
        } else {
          deps.onLaunchApp(app, e.ctrlKey && e.shiftKey);
        }
        return;
      }

      if (filesLen > 0) {
        const file = files[deps.fileIndex()];
        if (!file) return;
        if (e.ctrlKey && !e.shiftKey) {
          deps.onRevealFile(file);
        } else {
          deps.onOpenFile(file, e.ctrlKey && e.shiftKey);
        }
        return;
      }
    }

    if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "c") {
      if (deps.focusZone() === "files" && filesLen > 0) {
        const file = files[deps.fileIndex()];
        if (file) {
          e.preventDefault();
          deps.onCopyFile(file.full_path, "已复制文件实体");
          return;
        }
      }
    }

    if (e.ctrlKey && !e.shiftKey && e.key.toLowerCase() === "c") {
      const el = deps.inputEl();
      const hasTextSelection = el && el.selectionStart !== el.selectionEnd;
      if (!hasTextSelection) {
        if (deps.focusZone() === "files" && filesLen > 0) {
          const file = files[deps.fileIndex()];
          if (file) {
            e.preventDefault();
            deps.onCopyText(file.full_path, "已复制路径");
            return;
          }
        } else if (deps.focusZone() === "apps" && appsLen > 0) {
          const app = apps[deps.appIndex()];
          if (app?.exe_path) {
            e.preventDefault();
            deps.onCopyText(app.exe_path, "已复制应用路径");
            return;
          }
        }
      }
    }
  };
}
