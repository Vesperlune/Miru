use crate::apps::icon::{extract_path_icon, fnv1a_64_hex, save_hicon_to_png};
use crate::config::icons_dir;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Mutex;

static FILE_ICON_DONE: Mutex<Option<HashSet<String>>> = Mutex::new(None);

pub fn resolve_file_icon_key(ext: &str, full_path: &str, is_dir: bool) -> String {
    let key_seed = if is_dir {
        "file_ext:__folder__".to_string()
    } else if matches!(ext, "exe" | "lnk" | "ico") {
        format!("file_path:{}", full_path.to_ascii_lowercase())
    } else if ext.is_empty() {
        "file_ext:__none__".to_string()
    } else {
        format!("file_ext:{ext}")
    };
    let icon_key = fnv1a_64_hex(&key_seed);

    {
        let mut guard = FILE_ICON_DONE.lock().unwrap();
        let set = guard.get_or_insert_with(HashSet::new);
        if set.contains(&icon_key) {
            return icon_key;
        }
    }

    let png_path = icons_dir().join(format!("{icon_key}.png"));
    if !png_path.exists() {
        let ok = if !is_dir && matches!(ext, "exe" | "lnk" | "ico") && Path::new(full_path).exists()
        {
            extract_path_icon(full_path, &png_path)
        } else {
            extract_ext_icon(ext, is_dir, &png_path)
        };
        if !ok {
            return String::new();
        }
    }

    let mut guard = FILE_ICON_DONE.lock().unwrap();
    let set = guard.get_or_insert_with(HashSet::new);
    set.insert(icon_key.clone());
    icon_key
}

#[cfg(target_os = "windows")]
fn extract_ext_icon(ext: &str, is_dir: bool, out_png: &Path) -> bool {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL};
    use windows::Win32::UI::Shell::{
        SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES,
    };
    use windows::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let dummy = if is_dir {
        "folder".to_string()
    } else if ext.is_empty() {
        "file".to_string()
    } else {
        format!("dummy.{ext}")
    };
    let attr = if is_dir {
        FILE_ATTRIBUTE_DIRECTORY
    } else {
        FILE_ATTRIBUTE_NORMAL
    };
    let wide = HSTRING::from(dummy);
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let ret = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            attr,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_USEFILEATTRIBUTES | SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ret == 0 || sfi.hIcon.is_invalid() {
            return false;
        }
        let ok = save_hicon_to_png(sfi.hIcon, out_png);
        let _ = DestroyIcon(sfi.hIcon);
        ok
    }
}

#[cfg(not(target_os = "windows"))]
fn extract_ext_icon(_ext: &str, _is_dir: bool, _out_png: &Path) -> bool {
    false
}
