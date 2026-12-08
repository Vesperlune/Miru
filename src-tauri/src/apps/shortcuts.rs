use crate::apps::icon::{extract_path_icon, fnv1a_64_hex};
use crate::apps::pe_meta::read_pe_meta;
use crate::apps::{
    is_noisy_app_name, is_valid_executable_file, is_windows_installer_stub_path, AppEntry,
    AppSource, LaunchTarget,
};
use crate::search::pinyin_index::compile_search_keys;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
pub fn collect_shortcuts_and_custom(icons_dir: &Path, custom_dirs: &[String]) -> Vec<AppEntry> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonPrograms, FOLDERID_CommonStartMenu, FOLDERID_Desktop, FOLDERID_Programs,
        FOLDERID_PublicDesktop, FOLDERID_StartMenu, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };

    let get_kf = |guid: &windows::core::GUID| -> Option<PathBuf> {
        unsafe {
            let pw = SHGetKnownFolderPath(guid, KF_FLAG_DEFAULT, None).ok()?;
            let s = pw.to_string().ok();
            CoTaskMemFree(Some(pw.0 as *const _));
            s.map(PathBuf::from)
        }
    };

    let mut entries = Vec::new();
    let mut visited_dirs: HashSet<String> = HashSet::new();

    // Start menu roots (recursive, depth up to 6)
    let start_menu_roots: Vec<PathBuf> = [
        get_kf(&FOLDERID_CommonPrograms),
        get_kf(&FOLDERID_Programs),
        get_kf(&FOLDERID_CommonStartMenu),
        get_kf(&FOLDERID_StartMenu),
    ]
    .into_iter()
    .flatten()
    .collect();

    for dir in start_menu_roots {
        let key = dir.to_string_lossy().to_ascii_lowercase();
        if visited_dirs.insert(key) {
            scan_dir(
                &dir,
                0,
                6,
                AppSource::StartMenu,
                95,
                icons_dir,
                &mut entries,
            );
        }
    }

    // Desktop roots (top-level only, depth 1)
    let desktop_roots: Vec<PathBuf> = [get_kf(&FOLDERID_Desktop), get_kf(&FOLDERID_PublicDesktop)]
        .into_iter()
        .flatten()
        .collect();

    for dir in desktop_roots {
        let key = dir.to_string_lossy().to_ascii_lowercase();
        if visited_dirs.insert(key) {
            scan_dir(&dir, 0, 1, AppSource::Desktop, 90, icons_dir, &mut entries);
        }
    }

    // User custom portable directories (depth up to 2)
    for raw in custom_dirs {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let dir = PathBuf::from(trimmed);
        if dir.is_dir() {
            scan_dir(
                &dir,
                0,
                2,
                AppSource::CustomDir,
                85,
                icons_dir,
                &mut entries,
            );
        }
    }

    entries
}

#[cfg(not(target_os = "windows"))]
pub fn collect_shortcuts_and_custom(_icons_dir: &Path, _custom_dirs: &[String]) -> Vec<AppEntry> {
    Vec::new()
}

pub fn monitored_directories(custom_dirs: &[String]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    unsafe {
        use windows::Win32::System::Com::CoTaskMemFree;
        use windows::Win32::UI::Shell::{
            FOLDERID_CommonStartMenu, FOLDERID_Desktop, FOLDERID_PublicDesktop, FOLDERID_StartMenu,
            SHGetKnownFolderPath, KF_FLAG_DEFAULT,
        };
        for guid in [
            &FOLDERID_CommonStartMenu,
            &FOLDERID_StartMenu,
            &FOLDERID_Desktop,
            &FOLDERID_PublicDesktop,
        ] {
            if let Ok(pw) = SHGetKnownFolderPath(guid, KF_FLAG_DEFAULT, None) {
                if let Ok(s) = pw.to_string() {
                    let p = PathBuf::from(s);
                    if p.is_dir() {
                        dirs.push(p);
                    }
                }
                CoTaskMemFree(Some(pw.0 as *const _));
            }
        }
    }
    for d in custom_dirs {
        let p = PathBuf::from(d.trim());
        if p.is_dir() {
            dirs.push(p);
        }
    }
    dirs
}

fn scan_dir(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    source: AppSource,
    priority: u8,
    icons_dir: &Path,
    out: &mut Vec<AppEntry>,
) {
    let Ok(read_dir) = fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if depth + 1 < max_depth {
                scan_dir(
                    &path,
                    depth + 1,
                    max_depth,
                    source,
                    priority,
                    icons_dir,
                    out,
                );
            }
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        match ext.as_str() {
            "lnk" => {
                if let Some(app) = parse_lnk_file(&path, source, priority, icons_dir) {
                    out.push(app);
                }
            }
            "url" => {
                if let Some(app) = parse_url_file(&path, source, priority, icons_dir) {
                    out.push(app);
                }
            }
            "exe" if source == AppSource::Desktop || source == AppSource::CustomDir => {
                if let Some(app) = parse_direct_exe(&path, source, priority, icons_dir) {
                    out.push(app);
                }
            }
            _ => {}
        }
    }
}

#[cfg(target_os = "windows")]
fn resolve_msi_shortcut_target(lnk_path: &Path) -> Option<PathBuf> {
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::System::ApplicationInstallationAndServicing::{
        MsiGetComponentPathW, MsiGetShortcutTargetW, INSTALLSTATE_DEFAULT, INSTALLSTATE_LOCAL,
        INSTALLSTATE_SOURCE,
    };

    unsafe {
        let wide_lnk = HSTRING::from(lnk_path.as_os_str());
        let mut prod = [0u16; 64];
        let mut feat = [0u16; 64];
        let mut comp = [0u16; 64];
        let status = MsiGetShortcutTargetW(
            PCWSTR(wide_lnk.as_ptr()),
            Some(PWSTR(prod.as_mut_ptr())),
            Some(PWSTR(feat.as_mut_ptr())),
            Some(PWSTR(comp.as_mut_ptr())),
        );
        if status != 0 {
            return None;
        }

        let mut path_buf = [0u16; 1024];
        let mut buf_len = path_buf.len() as u32;
        let state = MsiGetComponentPathW(
            PCWSTR(prod.as_ptr()),
            PCWSTR(comp.as_ptr()),
            Some(PWSTR(path_buf.as_mut_ptr())),
            Some(&mut buf_len),
        );
        if state != INSTALLSTATE_LOCAL
            && state != INSTALLSTATE_DEFAULT
            && state != INSTALLSTATE_SOURCE
        {
            return None;
        }
        let resolved = utf16_z_to_string(&path_buf);
        if resolved.is_empty() {
            return None;
        }
        let p = PathBuf::from(resolved);
        is_valid_executable_file(&p).then_some(p)
    }
}

#[cfg(target_os = "windows")]
fn parse_lnk_file(
    lnk_path: &Path,
    source: AppSource,
    priority: u8,
    icons_dir: &Path,
) -> Option<AppEntry> {
    use windows::core::{Interface, HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::WIN32_FIND_DATAW;
    use windows::Win32::System::Com::{
        CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER, STGM_READ,
    };
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};

    let name = lnk_path.file_stem()?.to_string_lossy().trim().to_string();
    if name.is_empty() || is_noisy_app_name(&name) {
        return None;
    }

    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let persist: IPersistFile = link.cast().ok()?;
        let wide_lnk = HSTRING::from(lnk_path.as_os_str());
        persist.Load(PCWSTR(wide_lnk.as_ptr()), STGM_READ).ok()?;

        let mut target_buf = [0u16; 1024];
        let mut find_data = WIN32_FIND_DATAW::default();
        let _ = link.GetPath(&mut target_buf, &mut find_data, 0);
        let target_raw = utf16_z_to_string(&target_buf);
        let target_expanded = expand_env_vars(&target_raw);

        let mut args_buf = [0u16; 1024];
        let _ = link.GetArguments(&mut args_buf);
        let args = utf16_z_to_string(&args_buf);

        let mut dir_buf = [0u16; 1024];
        let _ = link.GetWorkingDirectory(&mut dir_buf);
        let work_dir = expand_env_vars(&utf16_z_to_string(&dir_buf));

        let mut icon_buf = [0u16; 1024];
        let mut icon_idx = 0i32;
        let _ = link.GetIconLocation(&mut icon_buf, &mut icon_idx);
        let custom_icon_path = expand_env_vars(&utf16_z_to_string(&icon_buf));

        let msi_target = resolve_msi_shortcut_target(lnk_path);
        let lnk_str_owned = lnk_path.to_string_lossy().to_string();

        // MSI Advertised Shortcuts often return empty GetPath or point into C:\Windows\Installer\{GUID}\*.exe stubs.
        // Prefer the official MSI component path for display/icon/reveal while keeping `shortcut` for native Shell launch.
        let (launch_exe, is_direct_lnk) = if let Some(real_target) = msi_target {
            (real_target.to_string_lossy().to_string(), false)
        } else if target_expanded.is_empty()
            || is_windows_installer_stub_path(Path::new(&target_expanded))
        {
            (lnk_str_owned.clone(), true)
        } else {
            let target_p = Path::new(&target_expanded);
            if !target_p.exists() || target_p.is_dir() {
                return None;
            }
            let ext = target_p
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if !matches!(
                ext.as_str(),
                "exe" | "bat" | "cmd" | "msc" | "ps1" | "com" | "vbs"
            ) {
                return None;
            }
            if ext == "exe" && !is_valid_executable_file(target_p) {
                return None;
            }
            if let Some(fname) = target_p.file_name() {
                if is_noisy_app_name(&fname.to_string_lossy()) {
                    return None;
                }
            }
            (target_expanded, false)
        };

        let target_p = Path::new(&launch_exe);
        let exe_stem = target_p
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let mut aliases = Vec::new();
        if !is_direct_lnk
            && target_p
                .extension()
                .map(|e| e.eq_ignore_ascii_case("exe"))
                .unwrap_or(false)
        {
            let pe = read_pe_meta(target_p);
            if let Some(pn) = pe.product_name {
                aliases.push(pn);
            }
            if let Some(fd) = pe.file_description {
                aliases.push(fd);
            }
        }

        let final_work_dir = if !work_dir.is_empty() && Path::new(&work_dir).is_dir() {
            work_dir
        } else {
            target_p
                .parent()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default()
        };

        let launch_target = LaunchTarget::Win32 {
            exe: launch_exe.clone(),
            args,
            work_dir: final_work_dir.clone(),
            shortcut: Some(lnk_str_owned),
        };
        let id = launch_target.canonical_id();
        let icon_key = fnv1a_64_hex(&id);
        let icon_png = icons_dir.join(format!("{icon_key}.png"));

        if !icon_png.exists() {
            // Prefer extracting icon from the .lnk itself (preserves custom icons), fallback to target
            let lnk_str = lnk_path.to_string_lossy();
            let extracted = extract_path_icon(&lnk_str, &icon_png)
                || (!custom_icon_path.is_empty()
                    && Path::new(&custom_icon_path).exists()
                    && extract_path_icon(&custom_icon_path, &icon_png))
                || extract_path_icon(&launch_exe, &icon_png);
            let _ = extracted;
        }

        let subtitle = if !final_work_dir.is_empty() {
            final_work_dir
        } else {
            lnk_path
                .parent()
                .map(|d| d.to_string_lossy().to_string())
                .unwrap_or_default()
        };

        let search_keys = compile_search_keys(&name, &exe_stem, &aliases);
        Some(AppEntry {
            id,
            name,
            subtitle,
            launch_target,
            icon_key,
            source,
            source_priority: priority,
            search_keys,
        })
    }
}

#[cfg(not(target_os = "windows"))]
fn parse_lnk_file(
    _lnk_path: &Path,
    _source: AppSource,
    _priority: u8,
    _icons_dir: &Path,
) -> Option<AppEntry> {
    None
}

fn parse_url_file(
    url_path: &Path,
    source: AppSource,
    priority: u8,
    icons_dir: &Path,
) -> Option<AppEntry> {
    let name = url_path.file_stem()?.to_string_lossy().trim().to_string();
    if name.is_empty() || is_noisy_app_name(&name) {
        return None;
    }
    let content = fs::read_to_string(url_path).ok()?;
    let mut url_val: Option<String> = None;
    let mut icon_file: Option<String> = None;
    for line in content.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("URL=") {
            url_val = Some(rest.trim().to_string());
        } else if let Some(rest) = trimmed.strip_prefix("IconFile=") {
            icon_file = Some(rest.trim().to_string());
        }
    }
    let url = url_val?;
    let lower_url = url.to_ascii_lowercase();
    // Skip StartMenu web bookmarks (keep game/app protocol handlers & explicit desktop .url)
    if (lower_url.starts_with("http://") || lower_url.starts_with("https://"))
        && source == AppSource::StartMenu
    {
        return None;
    }

    let launch_target = LaunchTarget::ShellUri(url.clone());
    let id = launch_target.canonical_id();
    let icon_key = fnv1a_64_hex(&id);
    let icon_png = icons_dir.join(format!("{icon_key}.png"));
    if !icon_png.exists() {
        let extracted = icon_file
            .as_deref()
            .filter(|p| Path::new(p).exists())
            .map(|p| extract_path_icon(p, &icon_png))
            .unwrap_or(false)
            || extract_path_icon(&url_path.to_string_lossy(), &icon_png);
        let _ = extracted;
    }

    let search_keys = compile_search_keys(&name, "", &[]);
    Some(AppEntry {
        id,
        name,
        subtitle: url,
        launch_target,
        icon_key,
        source,
        source_priority: priority.saturating_sub(5),
        search_keys,
    })
}

fn parse_direct_exe(
    exe_path: &Path,
    source: AppSource,
    priority: u8,
    icons_dir: &Path,
) -> Option<AppEntry> {
    if !is_valid_executable_file(exe_path) {
        return None;
    }
    let stem = exe_path.file_stem()?.to_string_lossy().trim().to_string();
    if stem.is_empty() || is_noisy_app_name(&stem) {
        return None;
    }
    let pe = read_pe_meta(exe_path);
    let display_name = pe
        .product_name
        .clone()
        .filter(|s| s.len() >= 2 && s.len() <= 48)
        .unwrap_or_else(|| stem.clone());
    let mut aliases = Vec::new();
    if let Some(pn) = pe.product_name {
        aliases.push(pn);
    }
    if let Some(fd) = pe.file_description {
        aliases.push(fd);
    }

    let exe_str = exe_path.to_string_lossy().to_string();
    let work_dir = exe_path
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let launch_target = LaunchTarget::Win32 {
        exe: exe_str.clone(),
        args: String::new(),
        work_dir: work_dir.clone(),
        shortcut: None,
    };
    let id = launch_target.canonical_id();
    let icon_key = fnv1a_64_hex(&id);
    let icon_png = icons_dir.join(format!("{icon_key}.png"));
    if !icon_png.exists() {
        let _ = extract_path_icon(&exe_str, &icon_png);
    }

    let search_keys = compile_search_keys(&display_name, &stem.to_lowercase(), &aliases);
    Some(AppEntry {
        id,
        name: display_name,
        subtitle: work_dir,
        launch_target,
        icon_key,
        source,
        source_priority: priority.saturating_sub(10),
        search_keys,
    })
}

fn utf16_z_to_string(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end]).trim().to_string()
}

fn expand_env_vars(input: &str) -> String {
    if !input.contains('%') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '%' {
            let mut var = String::new();
            let mut closed = false;
            for vc in chars.by_ref() {
                if vc == '%' {
                    closed = true;
                    break;
                }
                var.push(vc);
            }
            if closed && !var.is_empty() {
                if let Ok(val) = std::env::var(&var) {
                    out.push_str(&val);
                } else {
                    out.push('%');
                    out.push_str(&var);
                    out.push('%');
                }
            } else {
                out.push('%');
                out.push_str(&var);
            }
        } else {
            out.push(c);
        }
    }
    out
}
