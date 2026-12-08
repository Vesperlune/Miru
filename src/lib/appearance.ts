import {
  backdropUrl,
  type AppConfig,
  type BackdropPayload,
  type ThemeMode,
} from "./ipc";

const HEX_COLOR_RE = /^#[0-9a-fA-F]{6}$/;

export function relativeLuminance(hex: string): number {
  const r8 = parseInt(hex.slice(1, 3), 16) / 255;
  const g8 = parseInt(hex.slice(3, 5), 16) / 255;
  const b8 = parseInt(hex.slice(5, 7), 16) / 255;
  const linearize = (c: number) =>
    c <= 0.03928 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  return 0.2126 * linearize(r8) + 0.7152 * linearize(g8) + 0.0722 * linearize(b8);
}

export function applyColorSchemeToDocument(theme: ThemeMode): void {
  const meta = document.querySelector<HTMLMetaElement>('meta[name="color-scheme"]');
  try {
    if (theme === "system") {
      localStorage.removeItem("color-scheme");
      if (meta) meta.content = "light dark";
    } else {
      localStorage.setItem("color-scheme", theme);
      if (meta) meta.content = theme;
    }
  } catch {
    if (meta) {
      meta.content = theme === "system" ? "light dark" : theme;
    }
  }
}

export function applyAppearanceToDocument(
  cfg: Pick<AppConfig, "theme" | "text_color" | "accent_color" | "highlight_match" | "show_mascot">
): void {
  applyColorSchemeToDocument(cfg.theme);

  const root = document.documentElement;
  root.dataset.highlightMatch = cfg.highlight_match ? "true" : "false";
  root.dataset.mascotAccent = cfg.show_mascot ? "true" : "false";

  const accentHex = cfg.accent_color.trim().toLowerCase();
  if (HEX_COLOR_RE.test(accentHex) && accentHex !== "#4f7df3") {
    root.style.setProperty("--accent-color", accentHex);
    root.style.setProperty(
      "--accent-fg",
      `light-dark(color-mix(in oklab, ${accentHex} 88%, #0f172a), color-mix(in oklab, ${accentHex} 78%, #ffffff))`
    );
    root.style.setProperty(
      "--highlight-color",
      `light-dark(color-mix(in oklab, ${accentHex} 88%, #0f172a), color-mix(in oklab, ${accentHex} 84%, #ffffff))`
    );
  } else {
    root.style.removeProperty("--accent-color");
    root.style.removeProperty("--accent-fg");
    root.style.removeProperty("--highlight-color");
  }

  const textRaw = cfg.text_color.trim().toLowerCase();
  if (textRaw === "auto" || !HEX_COLOR_RE.test(textRaw)) {
    delete root.dataset.textTone;
    root.style.removeProperty("--text-primary");
    root.style.removeProperty("--text-secondary");
    root.style.removeProperty("--text-muted");
    root.style.removeProperty("--text-shadow-glass");
  } else {
    root.style.setProperty("--text-primary", textRaw);
    root.style.setProperty(
      "--text-secondary",
      `color-mix(in oklab, ${textRaw} 78%, transparent)`
    );
    root.style.setProperty(
      "--text-muted",
      `color-mix(in oklab, ${textRaw} 58%, transparent)`
    );
    if (relativeLuminance(textRaw) > 0.45) {
      root.dataset.textTone = "light";
      root.style.setProperty("--text-shadow-glass", "0 1px 4px rgba(15, 23, 42, 0.44)");
    } else {
      delete root.dataset.textTone;
      root.style.setProperty("--text-shadow-glass", "0 1px 1px rgba(255, 255, 255, 0.36)");
    }
  }
}

export interface BackdropController {
  applyBackdrop: (payload: BackdropPayload) => void;
  setOffset: (x: number, y: number) => void;
  clearBackdrop: () => void;
}

export function createBackdropController(): BackdropController {
  let loadedVer = 0;
  let loadingVer = 0;
  let latestPayload: BackdropPayload = { ver: 0, offset_x: 0, offset_y: 0, mon_w: 0, mon_h: 0 };

  const applyCssVars = (p: BackdropPayload) => {
    const root = document.documentElement;
    root.style.setProperty("--backdrop-url", backdropUrl(p.ver));
    root.style.setProperty("--backdrop-mon-w", `${p.mon_w}px`);
    root.style.setProperty("--backdrop-mon-h", `${p.mon_h}px`);
    root.style.setProperty("--backdrop-offset-x", `${p.offset_x}px`);
    root.style.setProperty("--backdrop-offset-y", `${p.offset_y}px`);
    root.style.setProperty("--backdrop-opacity", "0.90");
    root.dataset.hasBackdrop = "true";
  };

  const setOffset = (x: number, y: number) => {
    latestPayload = { ...latestPayload, offset_x: x, offset_y: y };
    const root = document.documentElement;
    root.style.setProperty("--backdrop-offset-x", `${x}px`);
    root.style.setProperty("--backdrop-offset-y", `${y}px`);
  };

  const clearBackdrop = () => {
    loadedVer = 0;
    loadingVer = 0;
    const root = document.documentElement;
    delete root.dataset.hasBackdrop;
    root.style.setProperty("--backdrop-opacity", "0");
  };

  const applyBackdrop = (payload: BackdropPayload) => {
    latestPayload = payload;
    if (!payload || payload.ver <= 0 || payload.mon_w <= 0 || payload.mon_h <= 0) {
      clearBackdrop();
      return;
    }

    if (payload.ver === loadedVer) {
      applyCssVars(payload);
      return;
    }

    if (payload.ver === loadingVer) {
      return;
    }

    // Keep current backdrop active until the new monitor snapshot has fully decoded
    const reqVer = payload.ver;
    loadingVer = reqVer;
    const url = `http://miruicon.localhost/__backdrop.png?v=${reqVer}`;
    const preloaded = window.__MIRU_PRELOAD_BACKDROP__;
    if (preloaded && preloaded.src === url) {
      delete window.__MIRU_PRELOAD_BACKDROP__;
      if (preloaded.complete && preloaded.naturalWidth > 0) {
        loadedVer = reqVer;
        loadingVer = 0;
        applyCssVars(latestPayload);
        return;
      }
      if (!preloaded.complete) {
        preloaded.onload = () => {
          if (latestPayload.ver !== reqVer) return;
          loadedVer = reqVer;
          loadingVer = 0;
          applyCssVars(latestPayload);
        };
        preloaded.onerror = () => {
          if (latestPayload.ver !== reqVer) return;
          loadingVer = 0;
          clearBackdrop();
        };
        return;
      }
    }

    const img = new Image();
    img.onload = () => {
      if (latestPayload.ver !== reqVer) return;
      loadedVer = reqVer;
      loadingVer = 0;
      applyCssVars(latestPayload);
    };
    img.onerror = () => {
      if (latestPayload.ver !== reqVer) return;
      loadingVer = 0;
      clearBackdrop();
    };
    img.src = url;
  };

  return {
    applyBackdrop,
    setOffset,
    clearBackdrop,
  };
}
