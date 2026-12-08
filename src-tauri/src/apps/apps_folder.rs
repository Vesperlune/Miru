use crate::apps::icon::{extract_shell_item_icon, fnv1a_64_hex};
use crate::apps::pe_meta::read_pe_meta;
use crate::apps::{
    is_noisy_app_name, is_valid_executable_file, is_windows_installer_stub_path, AppEntry,
    AppSource, LaunchTarget,
};
use crate::search::pinyin_index::compile_search_keys;
use std::collections::HashMap;
use std::path::Path;

#[cfg(target_os = "windows")]
pub fn collect_apps_folder(icons_dir: &Path) -> Vec<AppEntry> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_LocalAppData, FOLDERID_ProgramData,
        FOLDERID_ProgramFiles, FOLDERID_ProgramFilesX64, FOLDERID_ProgramFilesX86,
        FOLDERID_RoamingAppData, FOLDERID_System, FOLDERID_SystemX86, FOLDERID_UserProgramFiles,
        FOLDERID_Windows, IEnumShellItems, IShellItem, SHGetKnownFolderItem, KF_FLAG_DEFAULT,
        SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
    };

    let mut results = Vec::new();
    let known_map = build_known_folder_map(&[
        (
            FOLDERID_ProgramFilesX64,
            "{6D809377-6AF0-444B-8957-A3773F02200E}",
        ),
        (
            FOLDERID_ProgramFilesX86,
            "{7C5A40EF-A0FB-4BFC-874A-C0F2E0B9FA8E}",
        ),
        (
            FOLDERID_ProgramFiles,
            "{905E63B6-C1BF-494E-B29C-65B732D3D21A}",
        ),
        (
            FOLDERID_UserProgramFiles,
            "{5CD7AEE2-2219-4A67-B85D-6C9CE15660CB}",
        ),
        (
            FOLDERID_ProgramData,
            "{62AB5D82-FDC1-4DC3-A9DD-070D1D495D97}",
        ),
        (
            FOLDERID_RoamingAppData,
            "{3EB685DB-65F9-4CF6-A03A-E3EF65729F3D}",
        ),
        (FOLDERID_System, "{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}"),
        (FOLDERID_SystemX86, "{D65231B0-B2F1-4857-A4CE-A8E7C6EA7D27}"),
        (FOLDERID_Windows, "{F38BF404-1D43-42F2-9305-67DE0B28FC23}"),
        (
            FOLDERID_LocalAppData,
            "{F1B32785-6FBA-4FCF-9D55-7B8E7F157091}",
        ),
    ]);

    unsafe {
        let Ok(folder): windows::core::Result<IShellItem> =
            SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
        else {
            return results;
        };

        let Ok(enumerator): windows::core::Result<IEnumShellItems> =
            folder.BindToHandler(None, &BHID_EnumItems)
        else {
            return results;
        };

        loop {
            let mut items: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0u32;
            if enumerator.Next(&mut items, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = items[0].take() else {
                continue;
            };

            let display_name = match item.GetDisplayName(SIGDN_NORMALDISPLAY) {
                Ok(p) => {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s.trim().to_string()
                }
                Err(_) => continue,
            };
            if display_name.is_empty() || is_noisy_app_name(&display_name) {
                continue;
            }

            let parsing_name = match item.GetDisplayName(SIGDN_DESKTOPABSOLUTEPARSING) {
                Ok(p) => {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s.trim().to_string()
                }
                Err(_) => continue,
            };
            if parsing_name.is_empty() {
                continue;
            }

            // Skip raw http/https links exposed in AppsFolder
            let lower_parse = parsing_name.to_ascii_lowercase();
            if lower_parse.starts_with("http://") || lower_parse.starts_with("https://") {
                continue;
            }

            let expanded = expand_known_folder_prefix(&parsing_name, &known_map);
            let is_win32_path = !expanded.contains('!')
                && (expanded.get(1..3) == Some(":\\") || expanded.starts_with("\\\\"));

            let (launch_target, subtitle, exe_stem, aliases) = if is_win32_path {
                let p = Path::new(&expanded);
                if !p.exists() || is_windows_installer_stub_path(p) {
                    continue;
                }
                let lower_ext = p
                    .extension()
                    .map(|e| e.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default();
                if matches!(lower_ext.as_str(), "chm" | "hlp" | "txt" | "html" | "htm") {
                    continue;
                }
                if lower_ext == "exe" && !is_valid_executable_file(p) {
                    continue;
                }
                let stem = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let mut aliases = Vec::new();
                if lower_ext == "exe" {
                    let pe = read_pe_meta(p);
                    if let Some(pn) = pe.product_name {
                        aliases.push(pn);
                    }
                    if let Some(fd) = pe.file_description {
                        aliases.push(fd);
                    }
                }
                let parent = p
                    .parent()
                    .map(|d| d.to_string_lossy().to_string())
                    .unwrap_or_default();
                (
                    LaunchTarget::Win32 {
                        exe: expanded.clone(),
                        args: String::new(),
                        work_dir: parent.clone(),
                        shortcut: None,
                    },
                    parent,
                    stem,
                    aliases,
                )
            } else {
                // UWP / MSIX AUMID or virtual Shell App
                let stem = parsing_name
                    .split('!')
                    .next()
                    .and_then(|pkg| pkg.split('_').next())
                    .unwrap_or("")
                    .to_lowercase();
                (
                    LaunchTarget::Uwp {
                        aumid: parsing_name.clone(),
                    },
                    "Microsoft Store / 系统应用".to_string(),
                    stem,
                    Vec::new(),
                )
            };

            let id = launch_target.canonical_id();
            let icon_key = fnv1a_64_hex(&id);
            let icon_png = icons_dir.join(format!("{icon_key}.png"));
            if !icon_png.exists() {
                let _ = extract_shell_item_icon(&item, &icon_png);
            }

            let search_keys = compile_search_keys(&display_name, &exe_stem, &aliases);
            results.push(AppEntry {
                id,
                name: display_name,
                subtitle,
                launch_target,
                icon_key,
                source: AppSource::AppsFolder,
                source_priority: 70,
                search_keys,
            });
        }
    }

    results
}

#[cfg(target_os = "windows")]
fn build_known_folder_map(list: &[(windows::core::GUID, &str)]) -> HashMap<String, String> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    let mut m = HashMap::new();
    unsafe {
        for (guid, key) in list {
            if let Ok(pwstr) = SHGetKnownFolderPath(guid, KF_FLAG_DEFAULT, None) {
                if let Ok(s) = pwstr.to_string() {
                    m.insert(key.to_ascii_lowercase(), s);
                }
                CoTaskMemFree(Some(pwstr.0 as *const _));
            }
        }
    }
    m
}

#[cfg(not(target_os = "windows"))]
pub fn collect_apps_folder(_icons_dir: &Path) -> Vec<AppEntry> {
    Vec::new()
}

fn expand_known_folder_prefix(raw: &str, known_map: &HashMap<String, String>) -> String {
    if !raw.starts_with('{') {
        return raw.to_string();
    }
    if let Some(end) = raw.find('}') {
        let prefix = raw[..=end].to_ascii_lowercase();
        if let Some(base) = known_map.get(&prefix) {
            let rest = raw[end + 1..].trim_start_matches('\\');
            if rest.is_empty() {
                return base.clone();
            }
            return format!("{}\\{}", base.trim_end_matches('\\'), rest);
        }
    }
    raw.to_string()
}
