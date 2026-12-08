pub mod file_icon;
pub mod ipc_v14;

use crate::everything::file_icon::resolve_file_icon_key;
use crate::everything::ipc_v14::{
    win_ipc, EverythingAvailability, EverythingQueryOutcome, SORT_NAME_ASCENDING,
    SORT_RUN_COUNT_DESCENDING,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static QUERY_GENERATION: AtomicU64 = AtomicU64::new(0);

pub fn next_generation() -> u64 {
    QUERY_GENERATION.fetch_add(1, Ordering::SeqCst) + 1
}

pub fn current_generation() -> u64 {
    QUERY_GENERATION.load(Ordering::SeqCst)
}

pub fn probe_status(configured_path: Option<&str>) -> (EverythingAvailability, Option<String>) {
    let status = win_ipc::probe_running();
    let exe_path =
        discover_everything_exe(configured_path).map(|p| p.to_string_lossy().to_string());
    (status, exe_path)
}

pub fn search_files(query: &str, max_results: u32, gen_id: u64) -> Option<EverythingQueryOutcome> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Some(EverythingQueryOutcome {
            status: win_ipc::probe_running(),
            total_items: 0,
            items: Vec::new(),
            elapsed_ms: 0,
            instance_kind: String::new(),
            error_detail: None,
        });
    }

    // Prefer RunCountDescending when searching generally, fallback cleanly handled by Everything
    let sort = if trimmed.contains(' ') {
        SORT_NAME_ASCENDING
    } else {
        SORT_RUN_COUNT_DESCENDING
    };

    let mut outcome = win_ipc::query_sync(trimmed, max_results, sort);
    if current_generation() != gen_id {
        return None;
    }

    // Populate extension/file icons efficiently
    for item in &mut outcome.items {
        if current_generation() != gen_id {
            return None;
        }
        item.icon_key = resolve_file_icon_key(&item.ext, &item.full_path, item.is_dir);
    }

    Some(outcome)
}

pub fn discover_everything_exe(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = configured {
        let trimmed = raw.trim().trim_matches('"');
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    // Check Uninstall registry entries
    #[cfg(target_os = "windows")]
    {
        if let Some(p) = find_everything_from_registry() {
            return Some(p);
        }
    }

    // Check standard install directories (custom locations are discovered via registry above)
    for candidate in [
        r"C:\Program Files\Everything\Everything.exe",
        r"C:\Program Files (x86)\Everything\Everything.exe",
        r"C:\Program Files\Everything 1.5a\Everything64.exe",
    ] {
        let p = Path::new(candidate);
        if p.is_file() {
            return Some(p.to_path_buf());
        }
    }

    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let p = PathBuf::from(local)
            .join("Everything")
            .join("Everything.exe");
        if p.is_file() {
            return Some(p);
        }
    }

    None
}

#[cfg(target_os = "windows")]
fn find_everything_from_registry() -> Option<PathBuf> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{
        RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
        HKEY_LOCAL_MACHINE, KEY_READ, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };

    unsafe fn read_str(root: HKEY, sub: &str, name: &str) -> Option<String> {
        let h_sub = HSTRING::from(sub);
        let mut hk = HKEY::default();
        if RegOpenKeyExW(root, PCWSTR(h_sub.as_ptr()), None, KEY_READ, &mut hk) != ERROR_SUCCESS {
            return None;
        }
        let h_name = HSTRING::from(name);
        let mut rtype = REG_VALUE_TYPE::default();
        let mut sz = 0u32;
        if RegQueryValueExW(
            hk,
            PCWSTR(h_name.as_ptr()),
            None,
            Some(&mut rtype),
            None,
            Some(&mut sz),
        ) != ERROR_SUCCESS
            || sz == 0
            || sz > 4096
            || (rtype != REG_SZ && rtype != REG_EXPAND_SZ)
        {
            let _ = RegCloseKey(hk);
            return None;
        }
        let mut buf = vec![0u8; sz as usize];
        let err = RegQueryValueExW(
            hk,
            PCWSTR(h_name.as_ptr()),
            None,
            Some(&mut rtype),
            Some(buf.as_mut_ptr()),
            Some(&mut sz),
        );
        let _ = RegCloseKey(hk);
        if err != ERROR_SUCCESS {
            return None;
        }
        let u16s = std::slice::from_raw_parts(buf.as_ptr() as *const u16, (sz as usize) / 2);
        let end = u16s.iter().position(|&c| c == 0).unwrap_or(u16s.len());
        Some(String::from_utf16_lossy(&u16s[..end]).trim().to_string())
    }

    unsafe {
        for (root, base) in [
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
            let h_base = HSTRING::from(base);
            let mut hk = HKEY::default();
            if RegOpenKeyExW(root, PCWSTR(h_base.as_ptr()), None, KEY_READ, &mut hk)
                != ERROR_SUCCESS
            {
                continue;
            }
            let mut idx = 0u32;
            loop {
                let mut name_buf = [0u16; 260];
                let mut name_len = name_buf.len() as u32;
                if RegEnumKeyExW(
                    hk,
                    idx,
                    Some(windows::core::PWSTR(name_buf.as_mut_ptr())),
                    &mut name_len,
                    None,
                    None,
                    None,
                    None,
                ) != ERROR_SUCCESS
                {
                    break;
                }
                idx += 1;
                let key_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
                if !key_name.to_ascii_lowercase().contains("everything") {
                    continue;
                }
                let sub = format!("{base}\\{key_name}");
                if let Some(icon) = read_str(root, &sub, "DisplayIcon") {
                    let clean = icon
                        .trim()
                        .trim_matches('"')
                        .split(',')
                        .next()
                        .unwrap_or("");
                    let p = PathBuf::from(clean);
                    if p.is_file() {
                        let _ = RegCloseKey(hk);
                        return Some(p);
                    }
                }
                if let Some(loc) = read_str(root, &sub, "InstallLocation") {
                    let p = PathBuf::from(loc.trim().trim_matches('"')).join("Everything.exe");
                    if p.is_file() {
                        let _ = RegCloseKey(hk);
                        return Some(p);
                    }
                }
            }
            let _ = RegCloseKey(hk);
        }
    }
    None
}

pub fn launch_everything_background(configured: Option<&str>) -> Result<String, String> {
    let exe = discover_everything_exe(configured)
        .ok_or_else(|| "未在本机找到 Everything.exe，请在设置中手动指定路径".to_string())?;

    #[cfg(target_os = "windows")]
    unsafe {
        use windows::core::{HSTRING, PCWSTR};
        use windows::Win32::UI::Shell::ShellExecuteW;
        use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

        let op = HSTRING::from("open");
        let file = HSTRING::from(exe.as_os_str());
        let args = HSTRING::from("-startup");
        let work_dir = exe
            .parent()
            .map(|p| HSTRING::from(p.as_os_str()))
            .unwrap_or_else(|| HSTRING::from(""));

        let res = ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(args.as_ptr()),
            if work_dir.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(work_dir.as_ptr())
            },
            SW_HIDE,
        );
        if (res.0 as isize) <= 32 {
            return Err(format!(
                "拉起 Everything 失败 (ShellExecute code={})",
                res.0 as isize
            ));
        }
    }

    Ok(exe.to_string_lossy().to_string())
}
