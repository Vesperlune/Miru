<div align="center">

  <img src="src-tauri/icons/128x128.png" width="104" height="104" alt="Miru Logo" />

  <h1>Miru</h1>

  <p><b>Ultra-lightweight Windows app launcher &amp; Everything-grade built-in NTFS file search.</b></p>

  <p>Powered by <b>Rust + Tauri v2 + SolidJS + Tailwind CSS v4</b> with real desktop refraction glassmorphism.</p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?style=flat-square&logo=windows11&logoColor=white" alt="Windows 10/11 x64" />
    <img src="https://img.shields.io/badge/Core-Rust%20%2B%20Tauri%20v2-F74C00?style=flat-square&logo=rust&logoColor=white" alt="Rust + Tauri v2" />
    <img src="https://img.shields.io/badge/UI-SolidJS%20%2B%20Tailwind%20v4-2C4F7C?style=flat-square&logo=solid&logoColor=white" alt="SolidJS + Tailwind CSS v4" />
    <img src="https://img.shields.io/badge/Installer-2.77%20MB%20%7C%20Exe%2011.51%20MB-2563EB?style=flat-square" alt="Compact Size" />
    <img src="https://img.shields.io/badge/Idle%20RAM-~1.5%20MB-16A34A?style=flat-square" alt="Minimal Idle RAM" />
    <a href="https://github.com/Vesperlune/Miru/releases"><img src="https://img.shields.io/github/downloads/Vesperlune/Miru/total?style=flat-square&color=16A34A&label=Downloads" alt="Downloads" /></a>
    <a href="https://github.com/Vesperlune/Miru/tree/traffic-data"><img src="https://img.shields.io/endpoint?style=flat-square&url=https://raw.githubusercontent.com/Vesperlune/Miru/traffic-data/badges/clones.json" alt="Git Clones" /></a>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/License-MIT-0F172A?style=flat-square" alt="MIT License" /></a>
  </p>

  <p>
    <a href="./README.md">简体中文</a> ·
    <b>English</b> ·
    <a href="#-highlights">Highlights</a> ·
    <a href="#-screenshots">Screenshots</a> ·
    <a href="#-shortcuts--syntax">Shortcuts</a> ·
    <a href="#-build--diagnostics">Build</a> ·
    <a href="./ARCHITECTURE.md">Architecture</a>
  </p>

</div>

<br />

<div align="center">
  <img src="docs/assets/demo.gif" width="860" alt="Miru Interactive Demo" />
</div>

---

## ✨ Highlights

| Area | Details |
| :--- | :--- |
| ⚡ **Tiny Footprint & Fast Wake** | No Electron or Node runtime — NSIS installer is **2.77 MB** (`miru.exe` is **11.51 MB**). Boots cleanly via zero-delay Task Scheduler `LogonTrigger` into a pure-Rust tray daemon (~1–3 MB), and wakes cold from idle with a single-file inlined UI bundle, zero-IPC `initialization_script` hydration, 64-icon RAM cache, and pre-sized/pre-positioned WebView2 creation. |
| 🧭 **6-Layer App Discovery** | Indexes `SHELL:AppsFolder` (UWP / Store apps), User & Common Start Menu shortcuts, Desktop items, Registry `App Paths` & `Uninstall` keys (`HKLM`/`HKCU`/`WOW6432Node`), built-in `ms-settings:` pages, and custom directories with smart deduplication and icon extraction. |
| 🔤 **Chinese Pinyin + Fuzzy + Frecency** | Multi-pronunciation Pinyin DP (`wx` → `微信`, `jsq` → `计算器`, `vsc` → `Visual Studio Code`) paired with `nucleo-matcher` and exponential-decay frecency + query affinity. Search results lock focus onto item #1 without hover-stealing (single-click selects; double-click or `Enter` launches). |
| 📂 **Built-in NTFS MFT/USN Search** | Optional thin Windows Service (`MiruIndexSvc` over an SDDL-secured local Named Pipe) enumerates `$MFT` and streams `$UsnJrnl` deltas into a compact memory Arena with binary snapshot persistence and SIMD/Rayon search — or switch cleanly to **external Everything 1.4/1.5a IPC**. |
| 🫧 **Liquid Glass UI & Miru Companion** | Captures live desktop backdrop pixels (`BitBlt` + `WDA_EXCLUDEFROMCAPTURE` on Win10 2004+) for real blurred refraction, automatic light/dark adaptation, live color presets, and an optional interactive peeking mascot with click-to-cycle whispers. |

---

## 🖼️ Screenshots

| Light Frosted Glass & Companion | Dark Mode NTFS File Search | Live Appearance Settings |
| :---: | :---: | :---: |
| <img src="docs/assets/preview-light.png" alt="Light Mode Preview" /> | <img src="docs/assets/preview-dark.png" alt="Dark Mode File Search Preview" /> | <img src="docs/assets/preview-settings.png" alt="Settings View Preview" /> |

---

## ⌨️ Shortcuts & Syntax

| Shortcut / Action | Behavior |
| :--- | :--- |
| `Alt + Space` | Toggle Miru launcher globally (customizable) |
| `Tab` or `f ` | Switch to File Search mode (or enable Hybrid mode in Settings) |
| `←` `↑` `↓` `→` | Navigate between app grid tiles or file rows |
| `Click` / `Double-Click` | Single-click to select; double-click or press `↵` to launch/open |
| `Ctrl + ↵` | Reveal application or file in Windows Explorer |
| `Ctrl + Shift + ↵` | Launch / open as Administrator |
| `Alt + 1..9` | Quick-launch app result #1–9 |
| `Ctrl + C` / `Ctrl + Shift + C` | Copy full path / copy file object to clipboard |
| `Esc` | Clear query → return to app mode → hide window |

Everything-compatible search examples:

```text
f *.pdf !Windows               # All PDFs excluding paths containing Windows
f ext:docx;xlsx dm:thisweek     # Word & Excel documents modified this week
f size:>50mb folder:            # Large folders over 50 MB
f xmzg                          # Search Chinese filenames via Pinyin initials
```

---

## 📦 System Requirements & Notes

- **OS**: **Windows 10 (version 2004 / Build 19041+) or Windows 11 (x64)** with Evergreen WebView2 Runtime. Older Win10 builds fall back gracefully to a translucent frosted tint.
- **Filesystems**: The built-in engine indexes **fixed local NTFS partitions**. Removable FAT32/exFAT drives, ReFS, and SMB/NAS network shares require switching to the external [Everything](https://www.voidtools.com/) backend in Settings.
- **NSIS Installer vs. Portable**: Prefer the **NSIS Installer** (`Miru_*_x64-setup.exe`) when enabling `MiruIndexSvc`, so the service executable path remains stable and uninstall automatically removes services, scheduled tasks, and autostart entries.
- **Unsigned Builds**: Community binaries built via GitHub Actions are unsigned and include `SHA256SUMS.txt` checksums.

---

## 🛠️ Build & Diagnostics

Requires [Node.js](https://nodejs.org/) >= 20, [pnpm](https://pnpm.io/) >= 9, and [Rust](https://www.rust-lang.org/) >= 1.88 (`x86_64-pc-windows-msvc`).

```powershell
pnpm install                         # Install frontend dependencies
pnpm tauri dev                       # Launch development window with hot reload
pnpm check                           # CI-parity check: tsc + rustfmt + clippy -D warnings + cargo test
pnpm tauri build --bundles nsis      # Build release binary & NSIS installer
```

Headless CLI verification & performance benchmarks:

```powershell
.\src-tauri\target\release\miru.exe --self-test
.\src-tauri\target\release\miru.exe --bench-startup
.\src-tauri\target\release\miru.exe --bench-ntfs
```

See [ARCHITECTURE.md](./ARCHITECTURE.md) for deep technical details on the memory lifecycle, zero-IPC cold start, compact NTFS Arena, and security boundaries.

---

## 📄 License

Distributed under the [MIT License](./LICENSE).
