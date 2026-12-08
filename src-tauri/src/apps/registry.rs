use crate::apps::icon::{extract_path_icon, fnv1a_64_hex};
use crate::apps::pe_meta::read_pe_meta;
use crate::apps::{is_noisy_app_name, is_valid_executable_file, AppEntry, AppSource, LaunchTarget};
use crate::search::pinyin_index::compile_search_keys;
use std::path::Path;

#[cfg(target_os = "windows")]
pub fn collect_registry_apps(icons_dir: &Path) -> Vec<AppEntry> {
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

    let mut entries = Vec::new();

    // 1. App Paths
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        collect_app_paths(
            root,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths",
            icons_dir,
            &mut entries,
        );
    }

    // 2. Uninstall registry fallback (catches apps without Start Menu entries, e.g. C:\Tools\MyApp\MyApp.exe)
    for (root, subkey) in [
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
        (
            HKEY_CURRENT_USER,
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
        ),
    ] {
        collect_uninstall_apps(root, subkey, icons_dir, &mut entries);
    }

    entries
}

#[cfg(not(target_os = "windows"))]
pub fn collect_registry_apps(_icons_dir: &Path) -> Vec<AppEntry> {
    Vec::new()
}

#[cfg(target_os = "windows")]
fn collect_app_paths(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    icons_dir: &Path,
    out: &mut Vec<AppEntry>,
) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, KEY_READ,
    };

    unsafe {
        let h_sub = HSTRING::from(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(h_sub.as_ptr()), None, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let err = RegEnumKeyExW(
                hkey,
                idx,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            );
            idx += 1;
            if err != ERROR_SUCCESS {
                break;
            }
            let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let full_sub = format!("{subkey}\\{key_name}");
            let Some(raw_val) = read_reg_string(root, &full_sub, "") else {
                continue;
            };
            let exe_path = clean_exe_path(&raw_val);
            if exe_path.is_empty() {
                continue;
            }
            let p = Path::new(&exe_path);
            if !is_valid_executable_file(p) {
                continue;
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if stem.is_empty() || is_noisy_app_name(&stem) {
                continue;
            }

            let pe = read_pe_meta(p);
            let display_name = pe
                .product_name
                .clone()
                .filter(|s| s.len() >= 2 && s.len() <= 56)
                .unwrap_or_else(|| {
                    key_name
                        .strip_suffix(".exe")
                        .or_else(|| key_name.strip_suffix(".EXE"))
                        .unwrap_or(&key_name)
                        .to_string()
                });
            let mut aliases = vec![stem.clone()];
            if let Some(pn) = pe.product_name {
                aliases.push(pn);
            }
            if let Some(fd) = pe.file_description {
                aliases.push(fd);
            }

            let work_dir = p
                .parent()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default();
            let launch_target = LaunchTarget::Win32 {
                exe: exe_path.clone(),
                args: String::new(),
                work_dir: work_dir.clone(),
                shortcut: None,
            };
            let id = launch_target.canonical_id();
            let icon_key = fnv1a_64_hex(&id);
            let icon_png = icons_dir.join(format!("{icon_key}.png"));
            if !icon_png.exists() {
                let _ = extract_path_icon(&exe_path, &icon_png);
            }

            let search_keys = compile_search_keys(&display_name, &stem.to_lowercase(), &aliases);
            out.push(AppEntry {
                id,
                name: display_name,
                subtitle: work_dir,
                launch_target,
                icon_key,
                source: AppSource::RegistryAppPaths,
                source_priority: 60,
                search_keys,
            });
        }
        let _ = RegCloseKey(hkey);
    }
}

#[cfg(target_os = "windows")]
fn collect_uninstall_apps(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    icons_dir: &Path,
    out: &mut Vec<AppEntry>,
) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, KEY_READ,
    };

    unsafe {
        let h_sub = HSTRING::from(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(h_sub.as_ptr()), None, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return;
        }
        let mut idx = 0u32;
        loop {
            let mut name_buf = [0u16; 260];
            let mut name_len = name_buf.len() as u32;
            let err = RegEnumKeyExW(
                hkey,
                idx,
                Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                &mut name_len,
                None,
                None,
                None,
                None,
            );
            idx += 1;
            if err != ERROR_SUCCESS {
                break;
            }
            let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
            let full_sub = format!("{subkey}\\{key_name}");

            if read_reg_dword(root, &full_sub, "SystemComponent") == Some(1) {
                continue;
            }
            let Some(display_name) = read_reg_string(root, &full_sub, "DisplayName") else {
                continue;
            };
            let display_name = strip_version_suffix(display_name.trim());
            if display_name.is_empty()
                || is_noisy_app_name(&display_name)
                || is_noisy_uninstall_component(&display_name)
            {
                continue;
            }

            let mut candidate_exe = read_reg_string(root, &full_sub, "DisplayIcon")
                .map(|s| clean_exe_path(&s))
                .unwrap_or_default();

            if candidate_exe.is_empty()
                || !candidate_exe.to_ascii_lowercase().ends_with(".exe")
                || !is_valid_executable_file(Path::new(&candidate_exe))
            {
                candidate_exe.clear();
                if let Some(loc) = read_reg_string(root, &full_sub, "InstallLocation") {
                    let loc_clean = loc.trim().trim_matches('"');
                    if !loc_clean.is_empty() {
                        if let Some(found) =
                            find_primary_exe_in_dir(Path::new(loc_clean), &display_name)
                        {
                            candidate_exe = found;
                        }
                    }
                }
            }

            if candidate_exe.is_empty() || !candidate_exe.to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            let p = Path::new(&candidate_exe);
            if !is_valid_executable_file(p) {
                continue;
            }
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if stem.is_empty() || is_noisy_app_name(&stem) {
                continue;
            }

            let pe = read_pe_meta(p);
            let mut aliases = Vec::new();
            if let Some(pn) = pe.product_name {
                aliases.push(pn);
            }
            if let Some(fd) = pe.file_description {
                aliases.push(fd);
            }

            let work_dir = p
                .parent()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default();
            let launch_target = LaunchTarget::Win32 {
                exe: candidate_exe.clone(),
                args: String::new(),
                work_dir: work_dir.clone(),
                shortcut: None,
            };
            let id = launch_target.canonical_id();
            let icon_key = fnv1a_64_hex(&id);
            let icon_png = icons_dir.join(format!("{icon_key}.png"));
            if !icon_png.exists() {
                let _ = extract_path_icon(&candidate_exe, &icon_png);
            }

            let search_keys = compile_search_keys(&display_name, &stem.to_lowercase(), &aliases);
            out.push(AppEntry {
                id,
                name: display_name,
                subtitle: work_dir,
                launch_target,
                icon_key,
                source: AppSource::RegistryUninstall,
                source_priority: 30,
                search_keys,
            });
        }
        let _ = RegCloseKey(hkey);
    }
}

#[cfg(target_os = "windows")]
fn read_reg_string(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, REG_EXPAND_SZ, REG_SZ,
        REG_VALUE_TYPE,
    };

    unsafe {
        let h_sub = HSTRING::from(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(h_sub.as_ptr()), None, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }
        let h_val = HSTRING::from(value_name);
        let val_ptr = if value_name.is_empty() {
            PCWSTR::null()
        } else {
            PCWSTR(h_val.as_ptr())
        };
        let mut rtype = REG_VALUE_TYPE::default();
        let mut size = 0u32;
        if RegQueryValueExW(hkey, val_ptr, None, Some(&mut rtype), None, Some(&mut size))
            != ERROR_SUCCESS
            || size == 0
            || size > 8192
        {
            let _ = RegCloseKey(hkey);
            return None;
        }
        if rtype != REG_SZ && rtype != REG_EXPAND_SZ {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let status = RegQueryValueExW(
            hkey,
            val_ptr,
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if status != ERROR_SUCCESS {
            return None;
        }
        let u16s = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (size as usize) / 2);
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        let s = String::from_utf16_lossy(&u16s[..end]).trim().to_string();
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(target_os = "windows")]
fn read_reg_dword(
    root: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value_name: &str,
) -> Option<u32> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, KEY_READ, REG_DWORD, REG_VALUE_TYPE,
    };

    unsafe {
        let h_sub = HSTRING::from(subkey);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(h_sub.as_ptr()), None, KEY_READ, &mut hkey) != ERROR_SUCCESS {
            return None;
        }
        let h_val = HSTRING::from(value_name);
        let mut rtype = REG_VALUE_TYPE::default();
        let mut data = 0u32;
        let mut size = std::mem::size_of::<u32>() as u32;
        let status = RegQueryValueExW(
            hkey,
            PCWSTR(h_val.as_ptr()),
            None,
            Some(&mut rtype),
            Some(&mut data as *mut u32 as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if status == ERROR_SUCCESS && rtype == REG_DWORD {
            Some(data)
        } else {
            None
        }
    }
}

fn clean_exe_path(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let no_quotes = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else {
        // Strip ",0" or ",-101" icon resource suffix
        trimmed.split(',').next().unwrap_or(trimmed).trim()
    };
    no_quotes.trim().to_string()
}

fn strip_version_suffix(name: &str) -> String {
    // e.g. "Everything 1.4.1.1028 (x64)" -> "Everything" when clean, keep reasonable names intact
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let mut parts: Vec<&str> = trimmed.split_whitespace().collect();
    while parts.len() > 1 {
        let last = parts.last().copied().unwrap_or("");
        let is_arch = matches!(
            last.to_ascii_lowercase().as_str(),
            "(x64)" | "(x86)" | "(64-bit)" | "(32-bit)" | "x64" | "x86" | "64-bit"
        );
        let is_ver = last
            .trim_start_matches('v')
            .chars()
            .next()
            .map(|c| c.is_ascii_digit())
            .unwrap_or(false)
            && last.contains('.');
        if is_arch || is_ver {
            parts.pop();
        } else {
            break;
        }
    }
    parts.join(" ")
}

fn find_primary_exe_in_dir(dir: &Path, display_name: &str) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    let name_lower = display_name.to_lowercase();
    let mut best: Option<(i32, String)> = None;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return None;
    };
    for ent in entries.flatten() {
        let p = ent.path();
        if !p.is_file() {
            continue;
        }
        if !is_valid_executable_file(&p) {
            continue;
        }
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if stem.is_empty() || is_noisy_app_name(&stem) {
            continue;
        }
        let score = if name_lower.contains(&stem) { 10 } else { 1 };
        if best.as_ref().map(|b| score > b.0).unwrap_or(true) {
            best = Some((score, p.to_string_lossy().to_string()));
        }
    }
    best.map(|b| b.1)
}

fn is_noisy_uninstall_component(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    const NOISE_PARTS: &[&str] = &[
        "redistributable",
        "visual c++",
        "windows sdk",
        "windows kits",
        "language pack",
        "hotfix",
        "security update",
        "update for",
        "driver",
        "runtime",
        "webview2",
        "targeting pack",
        "intellisense",
        "diagnostic",
        "vcredist",
        "universal crt",
        "winrt",
        "msi development",
        "clickonce",
        "icecap",
        "vs_",
        "vs-",
        "toolchain",
    ];
    if NOISE_PARTS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    // Match explicit Microsoft KB patch IDs like "KB5034441" without catching words like "Keyboard"
    let bytes = lower.as_bytes();
    for i in 0..bytes.len().saturating_sub(7) {
        if bytes[i] == b'k'
            && bytes[i + 1] == b'b'
            && bytes[i + 2..i + 8].iter().all(|b| b.is_ascii_digit())
        {
            return true;
        }
    }
    false
}
