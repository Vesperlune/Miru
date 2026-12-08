import type { ActiveMode } from "../components/SearchInput";
import type { EverythingAvailability, EverythingQueryOutcome } from "./ipc";

export const CHROME_TOP_PADDING_BASE = 16;
export const CHROME_TOP_PADDING_MASCOT = 82;
const PILL_HEIGHT = 54;
const PANEL_GAP = 10;
const PANEL_BOTTOM_SHADOW = 24;
const SETTINGS_PANEL_HEIGHT = 320;
const BASE_MAX_WINDOW_HEIGHT = 560;

export function getChromeTopPadding(showMascot: boolean): number {
  return showMascot ? CHROME_TOP_PADDING_MASCOT : CHROME_TOP_PADDING_BASE;
}

export interface FilesPanelCheckInput {
  showingFilesPanel: boolean;
  fileOutcome: EverythingQueryOutcome | null;
  everythingStatus: EverythingAvailability;
  visibleFilesCount: number;
  fileLoading: boolean;
  query: string;
}

export function hasFilesPanelContent(input: FilesPanelCheckInput): boolean {
  if (!input.showingFilesPanel) return false;
  const evStatus = input.fileOutcome?.status ?? input.everythingStatus;
  if (evStatus !== "ready") return true;
  if (input.visibleFilesCount > 0) return true;
  if (input.fileLoading) return true;
  if (input.query.trim().length > 0) return true;
  return false;
}

export interface ResultsPanelCheckInput {
  showSettings: boolean;
  visibleAppsCount: number;
  hasFilesContent: boolean;
  mode: ActiveMode;
  query: string;
  isHybridShowingFiles: boolean;
}

export function hasResultsPanel(input: ResultsPanelCheckInput): boolean {
  if (input.showSettings) return true;
  if (input.visibleAppsCount > 0) return true;
  if (input.hasFilesContent) return true;
  if (input.mode === "apps" && input.query.trim().length > 0 && !input.isHybridShowingFiles) {
    return true;
  }
  return false;
}

export interface WindowHeightInput {
  showSettings: boolean;
  hasPanel: boolean;
  showMascot: boolean;
  appsCount: number;
  appGridCols: number;
  filesCount: number;
  showingFilesPanel: boolean;
  isHybridShowingFiles: boolean;
  mode: ActiveMode;
  query: string;
  fileOutcome: EverythingQueryOutcome | null;
  everythingStatus: EverythingAvailability;
  fileLoading: boolean;
}

export function computeTargetWindowHeight(input: WindowHeightInput): number {
  const topPad = getChromeTopPadding(input.showMascot);
  const outerChromeHeight = topPad + PILL_HEIGHT + 26;
  const maxWindowHeight = BASE_MAX_WINDOW_HEIGHT + (topPad - CHROME_TOP_PADDING_BASE);

  if (input.showSettings) {
    return topPad + PILL_HEIGHT + PANEL_GAP + SETTINGS_PANEL_HEIGHT + PANEL_BOTTOM_SHADOW;
  }
  if (!input.hasPanel) return outerChromeHeight;

  const trimmed = input.query.trim();
  const evOfflineBanner =
    input.showingFilesPanel &&
    (input.fileOutcome?.status ?? input.everythingStatus) !== "ready";

  let panelH = 0;
  if (input.appsCount > 0) {
    const hasTitle = !trimmed;
    const rows = Math.ceil(input.appsCount / input.appGridCols);
    panelH += (hasTitle ? 24 : 0) + rows * 94 + 22;
  } else if (input.mode === "apps" && trimmed.length > 0 && !input.isHybridShowingFiles) {
    panelH += 56;
  }

  if (input.showingFilesPanel) {
    if (evOfflineBanner) {
      panelH += 118;
    } else if (input.filesCount > 0) {
      panelH += input.filesCount * 54 + 18;
    } else if (trimmed && !input.fileLoading) {
      panelH += 64;
    } else if (input.fileLoading) {
      panelH += 44;
    }
  }

  if (panelH === 0) return outerChromeHeight;
  return Math.min(
    maxWindowHeight,
    Math.max(
      outerChromeHeight,
      topPad + PILL_HEIGHT + PANEL_GAP + panelH + PANEL_BOTTOM_SHADOW
    )
  );
}
