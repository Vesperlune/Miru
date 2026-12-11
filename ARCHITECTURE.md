# Miru Architecture

This document describes the module layout, memory lifecycle, NTFS indexing engine, and security boundaries of **Miru**.

## 1. Repository & Module Structure

```text
miru/
├── .github/workflows/          # Windows CI, tag Release NSIS pipeline & daily traffic stats
├── docs/assets/                # README showcase GIF & light/dark/settings previews
├── scripts/                    # Zero-dep Python traffic collector archiving to `traffic-data` branch
├── vite.config.ts              # Vite build with single-file HTML/JS/CSS/WebP inlining
├── src/                        # SolidJS + TypeScript + Tailwind CSS v4 frontend
│   ├── App.tsx                 # Zero-IPC cold bootstrap, search orchestration & Tauri listeners
│   ├── assets/                 # Compressed WebP mascot layers (`miru-peek-*.webp`, inlined)
│   ├── components/
│   │   ├── SearchInput.tsx     # Floating pill input & mode/settings triggers
│   │   ├── MiruCompanion.tsx   # Chibi Miru overlay & click-to-cycle dialogue bubble
│   │   ├── AppGrid.tsx         # 7-column app grid (first-hit auto-select & click/Enter launch)
│   │   ├── FileList.tsx        # Virtualized-feel file result rows & engine banners
│   │   └── settings/           # Modular settings shell, reusable controls & 4 tab panels
│   ├── lib/
│   │   ├── ipc.ts              # Typed Tauri invoke wrappers, `takeInitialBootstrap` & URLs
│   │   ├── config.ts           # Default config & color/shortcut presets
│   │   ├── appearance.ts       # Theme/color/glass CSS variables & preloaded backdrop helper
│   │   ├── layout.ts           # Pure dynamic window height calculations
│   │   ├── keyboard.ts         # Centralized launcher keyboard navigation & shortcuts
│   │   └── format.ts           # Highlight span slicing & size/date formatters
│   └── styles/main.css         # Liquid glass & modern color-mix styling
└── src-tauri/                  # Rust backend + Tauri v2 host + Windows native subsystems
    ├── windows/hooks.nsi       # NSIS pre-uninstall cleanup hooks (stops/removes service & autostart)
    └── src/
        ├── main.rs             # CLI flag dispatch (--service, --bench-startup, --bench-ntfs, GUI)
        ├── lib.rs              # Composition root: Tauri builder, tray, hotkey & low-I/O warmup
        ├── state.rs            # Shared AppState, cached Everything path & 64-icon RAM cache
        ├── commands.rs         # Typed Tauri IPC command handlers (`notify_window_ready`, etc.)
        ├── protocol.rs         # Strict RAM-cached `miruicon://` asset & backdrop server
        ├── diagnostics.rs      # `--self-test`, `--bench-startup`, and `--bench-ntfs` harnesses
        ├── config.rs           # Atomic JSON config persistence & color sanitization
        ├── autostart.rs        # Zero-delay Task Scheduler logon task (`MiruAutostart_<SID>`) + HKCU fallback
        ├── hotkey.rs           # Dedicated Win32 `RegisterHotKey` message-loop thread
        ├── tray.rs             # System tray icon, context menu & early-boot tray guard
        ├── actions/mod.rs      # ShellExecuteEx launch, Explorer selection & CF_HDROP clipboard
        ├── apps/               # 6-layer Windows app discovery, deduplication, icons & watcher
        ├── search/             # Multi-pronunciation Pinyin DP, nucleo fuzzy & Frecency store
        ├── everything/         # External Everything 1.4/1.5a WM_COPYDATA IPC fallback
        ├── ntfs_service/       # Optional thin Windows Service (`MiruIndexSvc`)
        ├── filesearch/         # Compact Arena, binary snapshot & SIMD/Rayon query engine
        └── lifecycle/          # Pre-sized/positioned cold start, backdrop capture & 3-stage RAM trim
```

---

## 2. Three-Stage Memory Lifecycle & Cold-Start Path

Miru separates **always-on hotkey residency** from the **WebView2 UI lifecycle** (`src-tauri/src/lifecycle/`):

```text
  [--autostart boot]
         │
         ▼
   Recycled Daemon  ◄──── (idle > idle_recycle_minutes) ──────┐
   (Pure Rust, ~1–3 MB)                                       │
         │                                                    │
    Hotkey / Tray                                  evict_to_disk() +
    (pre-sized + zero-IPC                        clear_icon_cache() +
     init_script + lean args)                    win.destroy() + trim
         │                                                    │
         ▼                                                    │
    Active GUI      ──── (Esc / Blur / Launch) ──► Tier-1 Suspend (5s): TrySuspend (RAM hot)
   (~50–80 MB total)   ◄── Hotkey / Tray ─────     Tier-2 Suspend (45s): Trim WebView2 children only
                        (ShownPayload, 0 IPC)      (miru.exe & icon RAM cache stay hot)
```

- **Instant Boot & Cold Wake**: Autostart launches via a zero-delay Windows Task Scheduler `LogonTrigger` (`MiruAutostart_<SID>`, with HKCU `Run` fallback and automatic NSIS post-install migration), loading `apps_index.bin` before touching WebView2 and warming top recent app icons + Everything executable lookup on a low-I/O background thread.
- **Zero-IPC Cold Render**: When creating a cold WebView2 window (`None`), Rust builds `dist/index.html` (all JS, CSS, and mascot WebPs single-file inlined), injects `window.__MIRU_BOOTSTRAP__`, `window.__MIRU_INITIAL_HEIGHT__`, and parallel backdrop `<img>` preloading via `initialization_script`, disables unnecessary WebView2 features/settings, and reveals the pre-sized, pre-positioned window on `notify_window_ready` (with a 400 ms failsafe).
- **Two-Tier Stage-1 & Stage-2 Recycle**: Hiding the window enters Tier-1 `TrySuspend` at 5s while preserving hot dirty pages, trims only child `msedgewebview2.exe` working sets at 45s (`compact_webview_child_working_sets()`), and after `idle_recycle_minutes` optionally evicts dirty NTFS deltas to `%LOCALAPPDATA%\Miru\ntfs_index.bin`, clears the 64-icon RAM cache, destroys the WebView2 instance, and trims the process tree back to pure Rust residency.

---

## 3. Built-in NTFS Search Engine & Service Architecture

Because reading NTFS `$MFT` (`FSCTL_ENUM_USN_DATA`) requires administrator privileges, Miru decouples elevation from the GUI process:

1. **Thin Windows Service (`MiruIndexSvc`)** (`src-tauri/src/ntfs_service/`):
   - Uses the exact same binary invoked with `--service` (no duplicate service `.exe` shipped).
   - Serves only raw NTFS volume operations over local Named Pipe `\\.\pipe\MiruNtfsV1`: volume discovery (`DRIVE_FIXED` + `"NTFS"`), journal query/creation (`FSCTL_CREATE_USN_JOURNAL`), full `$MFT` enumeration (`FSCTL_ENUM_USN_DATA`), and incremental `$UsnJrnl` delta reads (`FSCTL_READ_USN_JOURNAL`).
   - Holds no large global index in the privileged `LocalSystem` process — typical working set is ~1–2 MB.

2. **Unprivileged In-Process Compact Arena** (`src-tauri/src/filesearch/`):
   - Stores file/folder records per volume in flat, cache-friendly contiguous buffers (`name_arena`, `nodes: Vec<FileNode>` at 20 bytes/node, dense `mft_to_node` lookup capped at `MFT_DENSE_CAP` + `HashMap` overflow, and char-aligned Pinyin initial index for Hanzi filenames).
   - Propagates `FLAG_IS_NOISE` (e.g., `Windows`, `WinSxS`, `node_modules`, `.git`) and `FLAG_IN_USER_AREA` in Pass-2 iterative graph walks.
   - Evaluates queries in parallel with `rayon` chunks and `memchr::memmem` SIMD substring prefiltering, resolving full paths and `fs::metadata` lazily only for top-ranked candidates (with generation cancellation).

---

## 4. Security Boundaries

- **Named Pipe Isolation**: `MiruIndexSvc` creates its pipe with `PIPE_REJECT_REMOTE_CLIENTS` and an explicit SDDL DACL (`D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)`) granting read/write access only to local authenticated users (no remote SMB access, read-only volume queries, no arbitrary command execution).
- **Strict `miruicon://` URI Protocol (`src-tauri/src/protocol.rs`)**: Only serves the live `__backdrop.png` memory buffer or `<1..28 lowercase/uppercase hex chars>.png` files strictly within `%LOCALAPPDATA%\Miru\icons\`, preventing directory traversal.
- **No Network Telemetry**: Miru makes zero outbound network calls at runtime.
