pub mod apps_folder;
pub mod icon;
pub mod pe_meta;
pub mod registry;
pub mod shortcuts;
pub mod system_items;
pub mod watcher;

use crate::apps::icon::ComGuard;
use crate::config::data_dir;
use crate::search::pinyin_index::SearchKeys;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const INDEX_SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum AppSource {
    StartMenu,
    Desktop,
    CustomDir,
    AppsFolder,
    RegistryAppPaths,
    SystemBuiltin,
    RegistryUninstall,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum LaunchTarget {
    Win32 {
        exe: String,
        args: String,
        work_dir: String,
        #[serde(default)]
        shortcut: Option<String>,
    },
    Uwp {
        aumid: String,
    },
    ShellUri(String),
}

impl LaunchTarget {
    pub fn canonical_id(&self) -> String {
        match self {
            LaunchTarget::Win32 { exe, args, .. } => {
                let norm_exe = normalize_win_path_lower(exe);
                let norm_args = args.trim().to_ascii_lowercase();
                format!("win32:{norm_exe}|{norm_args}")
            }
            LaunchTarget::Uwp { aumid } => format!("uwp:{}", aumid.trim().to_ascii_lowercase()),
            LaunchTarget::ShellUri(uri) => format!("uri:{}", uri.trim().to_ascii_lowercase()),
        }
    }

    pub fn display_path(&self) -> Option<&str> {
        match self {
            LaunchTarget::Win32 { exe, .. } => Some(exe.as_str()),
            LaunchTarget::Uwp { .. } => None,
            LaunchTarget::ShellUri(uri) => Some(uri.as_str()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppEntry {
    pub id: String,
    pub name: String,
    pub subtitle: String,
    pub launch_target: LaunchTarget,
    pub icon_key: String,
    pub source: AppSource,
    pub source_priority: u8,
    pub search_keys: SearchKeys,
}

#[derive(Serialize, Deserialize)]
struct PersistedIndex {
    version: u32,
    entries: Vec<AppEntry>,
}

pub fn normalize_win_path_lower(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let p = Path::new(trimmed);
    let resolved = fs::canonicalize(p)
        .map(|c| c.to_string_lossy().to_string())
        .unwrap_or_else(|_| trimmed.to_string());
    let no_unc = resolved.strip_prefix(r"\\?\").unwrap_or(&resolved);
    let normalized = no_unc.replace('/', "\\").to_ascii_lowercase();
    if normalized.len() > 3 {
        normalized.trim_end_matches('\\').to_string()
    } else {
        normalized
    }
}

/// Returns true if the path resides inside `%SystemRoot%\Installer`, which holds MSI
/// advertised shortcut icon stubs rather than user-facing launchable binaries.
pub fn is_windows_installer_stub_path(path: &Path) -> bool {
    path.to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
        .contains("\\windows\\installer\\")
}

/// Verifies that a target path exists on disk, is not a Windows Installer icon cache stub,
/// and (for `.exe` targets) begins with a valid PE `MZ` header rather than being a renamed `.ico`.
pub fn is_valid_executable_file(path: &Path) -> bool {
    use std::io::Read;
    if !path.is_file() || is_windows_installer_stub_path(path) {
        return false;
    }
    let is_exe = path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    if is_exe {
        let mut magic = [0u8; 2];
        let Ok(mut file) = fs::File::open(path) else {
            return false;
        };
        if file.read_exact(&mut magic).is_err() || &magic != b"MZ" {
            return false;
        }
    }
    true
}

pub fn is_noisy_app_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    const NOISE_KEYWORDS: &[&str] = &[
        "uninstall",
        "uninst",
        "unins000",
        "卸载",
        "删除",
        "readme",
        "read me",
        "changelog",
        "更新日志",
        "发行说明",
        "release notes",
        "help",
        "帮助",
        "manual",
        "手册",
        "用户指南",
        "documentation",
        "license",
        "许可",
        "home page",
        "homepage",
        "website",
        "主页",
        "官网",
        "修复",
        "repair",
    ];
    NOISE_KEYWORDS.iter().any(|k| lower.contains(k))
}

pub fn index_snapshot_path() -> PathBuf {
    data_dir().join("index.bin")
}

pub fn index_snapshot_age() -> Option<std::time::Duration> {
    fs::metadata(index_snapshot_path())
        .ok()?
        .modified()
        .ok()?
        .elapsed()
        .ok()
}

pub fn load_index_snapshot() -> Option<Vec<AppEntry>> {
    let bytes = fs::read(index_snapshot_path()).ok()?;
    let parsed: PersistedIndex = bincode::deserialize(&bytes).ok()?;
    if parsed.version != INDEX_SCHEMA_VERSION {
        return None;
    }
    Some(parsed.entries)
}

pub fn save_index_snapshot(entries: &[AppEntry]) -> Result<(), String> {
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建索引目录失败: {e}"))?;
    let payload = PersistedIndex {
        version: INDEX_SCHEMA_VERSION,
        entries: entries.to_vec(),
    };
    let bytes = bincode::serialize(&payload).map_err(|e| format!("序列化索引失败: {e}"))?;
    let tmp = dir.join("index.bin.tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("写入临时索引失败: {e}"))?;
    fs::rename(&tmp, index_snapshot_path()).map_err(|e| format!("更新索引快照失败: {e}"))?;
    Ok(())
}

/// Performs full 6-layer discovery, deduplication, noise filtering, and icon caching.
pub fn scan_all_apps(icons_dir: &Path, custom_dirs: &[String]) -> Vec<AppEntry> {
    let _com = ComGuard::new();
    let _ = fs::create_dir_all(icons_dir);

    let mut raw = Vec::with_capacity(512);
    raw.extend(shortcuts::collect_shortcuts_and_custom(
        icons_dir,
        custom_dirs,
    ));
    raw.extend(apps_folder::collect_apps_folder(icons_dir));
    raw.extend(system_items::collect_system_items(icons_dir));
    raw.extend(registry::collect_registry_apps(icons_dir));

    deduplicate_entries(raw)
}

pub fn deduplicate_entries(raw: Vec<AppEntry>) -> Vec<AppEntry> {
    let mut map: HashMap<String, AppEntry> = HashMap::with_capacity(raw.len());

    for mut item in raw {
        if is_noisy_app_name(&item.name) {
            continue;
        }
        // Normalize id again consistently
        let key = item.launch_target.canonical_id();
        item.id = key.clone();

        if let Some(existing) = map.get_mut(&key) {
            if item.source_priority > existing.source_priority {
                // Keep new winner's primary display info, merge old aliases
                let mut merged = item;
                let mut extra_aliases = existing.search_keys.aliases.clone();
                extra_aliases.push(existing.name.clone());
                merged.search_keys.merge_aliases(&extra_aliases);
                *existing = merged;
            } else {
                let mut extra_aliases = item.search_keys.aliases;
                extra_aliases.push(item.name);
                existing.search_keys.merge_aliases(&extra_aliases);
            }
        } else {
            map.insert(key, item);
        }
    }

    let mut by_name: HashMap<String, AppEntry> = HashMap::with_capacity(map.len());
    for item in map.into_values() {
        let name_key = item.name.trim().to_lowercase();
        if let Some(existing) = by_name.get_mut(&name_key) {
            let same_stem = !item.search_keys.exe_stem.is_empty()
                && item.search_keys.exe_stem == existing.search_keys.exe_stem;
            let diff_source = item.source != existing.source;
            if same_stem || diff_source {
                if item.source_priority > existing.source_priority {
                    let mut merged = item;
                    let mut extra_aliases = existing.search_keys.aliases.clone();
                    extra_aliases.push(existing.name.clone());
                    merged.search_keys.merge_aliases(&extra_aliases);
                    *existing = merged;
                } else {
                    let mut extra_aliases = item.search_keys.aliases;
                    extra_aliases.push(item.name);
                    existing.search_keys.merge_aliases(&extra_aliases);
                }
                continue;
            }
        }
        by_name.insert(name_key, item);
    }

    let mut out: Vec<AppEntry> = by_name.into_values().collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::search::pinyin_index::compile_search_keys;

    #[test]
    fn dedup_merges_same_exe_and_filters_uninstall() {
        let a = AppEntry {
            id: "1".into(),
            name: "微信".into(),
            subtitle: "StartMenu".into(),
            launch_target: LaunchTarget::Win32 {
                exe: r"C:\Program Files\Tencent\Weixin\Weixin.exe".into(),
                args: "".into(),
                work_dir: r"C:\Program Files\Tencent\Weixin".into(),
                shortcut: None,
            },
            icon_key: "abc".into(),
            source: AppSource::StartMenu,
            source_priority: 95,
            search_keys: compile_search_keys("微信", "weixin", &[]),
        };
        let b = AppEntry {
            id: "2".into(),
            name: "Weixin Desktop".into(),
            subtitle: "AppsFolder".into(),
            launch_target: LaunchTarget::Win32 {
                exe: r"c:/Program Files/Tencent/Weixin/Weixin.exe".into(),
                args: "".into(),
                work_dir: "".into(),
                shortcut: None,
            },
            icon_key: "def".into(),
            source: AppSource::AppsFolder,
            source_priority: 70,
            search_keys: compile_search_keys("Weixin Desktop", "weixin", &[]),
        };
        let c = AppEntry {
            id: "3".into(),
            name: "卸载微信".into(),
            subtitle: "".into(),
            launch_target: LaunchTarget::Win32 {
                exe: r"C:\Program Files\Tencent\Weixin\Uninstall.exe".into(),
                args: "".into(),
                work_dir: "".into(),
                shortcut: None,
            },
            icon_key: "ghi".into(),
            source: AppSource::StartMenu,
            source_priority: 95,
            search_keys: compile_search_keys("卸载微信", "uninstall", &[]),
        };

        let deduped = deduplicate_entries(vec![b, a, c]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].name, "微信");
        assert!(deduped[0]
            .search_keys
            .aliases
            .iter()
            .any(|al| al.contains("weixin desktop")));
    }

    #[test]
    fn dedup_merges_same_display_name_across_sources() {
        let lnk = AppEntry {
            id: "1".into(),
            name: "Visual Studio Code".into(),
            subtitle: r"C:\Apps\VSCode".into(),
            launch_target: LaunchTarget::Win32 {
                exe: r"C:\Apps\VSCode\Code.exe".into(),
                args: "".into(),
                work_dir: r"C:\Apps\VSCode".into(),
                shortcut: None,
            },
            icon_key: "111".into(),
            source: AppSource::StartMenu,
            source_priority: 95,
            search_keys: compile_search_keys("Visual Studio Code", "code", &[]),
        };
        let uwp = AppEntry {
            id: "2".into(),
            name: "Visual Studio Code".into(),
            subtitle: "Microsoft Store / 系统应用".into(),
            launch_target: LaunchTarget::Uwp {
                aumid: "Microsoft.VisualStudioCode".into(),
            },
            icon_key: "222".into(),
            source: AppSource::AppsFolder,
            source_priority: 70,
            search_keys: compile_search_keys(
                "Visual Studio Code",
                "microsoft.visualstudiocode",
                &[],
            ),
        };
        let deduped = deduplicate_entries(vec![uwp, lnk]);
        assert_eq!(deduped.len(), 1);
        assert_eq!(deduped[0].source, AppSource::StartMenu);
    }

    #[test]
    fn validates_pe_and_rejects_installer_stubs() {
        assert!(is_windows_installer_stub_path(Path::new(
            r"C:\Windows\Installer\{DB2C3F1B-3025-4743-AAA8-1B5E20047E34}\i386_SldWorks.exe"
        )));
        assert!(!is_windows_installer_stub_path(Path::new(
            r"D:\SW2025\SOLIDWORKS\SLDWORKS.exe"
        )));

        let tmp = std::env::temp_dir().join(format!("miru_pe_check_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp);
        let fake_exe = tmp.join("ZeroTierIcon.exe");
        let real_exe = tmp.join("RealApp.exe");
        fs::write(&fake_exe, [0x00, 0x00, 0x01, 0x00]).unwrap();
        fs::write(&real_exe, [0x4D, 0x5A, 0x90, 0x00]).unwrap();

        assert!(!is_valid_executable_file(&fake_exe));
        assert!(is_valid_executable_file(&real_exe));
        let _ = fs::remove_dir_all(&tmp);
    }
}
