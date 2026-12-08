use std::path::Path;

#[derive(Debug, Default, Clone)]
pub struct PeMeta {
    pub product_name: Option<String>,
    pub file_description: Option<String>,
}

#[cfg(target_os = "windows")]
pub fn read_pe_meta(path: &Path) -> PeMeta {
    use std::ffi::c_void;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };

    if !path.is_file() {
        return PeMeta::default();
    }

    let wide_path = HSTRING::from(path.as_os_str());
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(wide_path.as_ptr()), Some(&mut handle));
        if size == 0 || size > 4 * 1024 * 1024 {
            return PeMeta::default();
        }

        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(
            PCWSTR(wide_path.as_ptr()),
            None,
            size,
            buf.as_mut_ptr() as *mut c_void,
        )
        .is_err()
        {
            return PeMeta::default();
        }

        // Read language/codepage pairs first
        let mut codepages: Vec<(u16, u16)> = Vec::new();
        let trans_key = HSTRING::from(r"\VarFileInfo\Translation");
        let mut trans_ptr: *mut c_void = std::ptr::null_mut();
        let mut trans_len = 0u32;
        if VerQueryValueW(
            buf.as_ptr() as *const c_void,
            PCWSTR(trans_key.as_ptr()),
            &mut trans_ptr,
            &mut trans_len,
        )
        .as_bool()
            && !trans_ptr.is_null()
            && trans_len >= 4
        {
            let count = (trans_len as usize) / 4;
            let pairs = std::slice::from_raw_parts(trans_ptr as *const [u16; 2], count);
            for &[lang, cp] in pairs {
                codepages.push((lang, cp));
            }
        }
        // Fallback common codepages: Chinese (zh-CN) & English (en-US)
        codepages.push((0x0804, 0x04B0));
        codepages.push((0x0409, 0x04B0));
        codepages.push((0x0409, 0x04E4));

        let query_str = |field: &str| -> Option<String> {
            for &(lang, cp) in &codepages {
                let sub = format!(r"\StringFileInfo\{lang:04X}{cp:04X}\{field}");
                let hsub = HSTRING::from(&sub);
                let mut val_ptr: *mut c_void = std::ptr::null_mut();
                let mut val_len = 0u32;
                if VerQueryValueW(
                    buf.as_ptr() as *const c_void,
                    PCWSTR(hsub.as_ptr()),
                    &mut val_ptr,
                    &mut val_len,
                )
                .as_bool()
                    && !val_ptr.is_null()
                    && val_len > 1
                {
                    let slice = std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize);
                    let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                    let s = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                    if !s.is_empty() {
                        return Some(s);
                    }
                }
            }
            None
        };

        PeMeta {
            product_name: query_str("ProductName"),
            file_description: query_str("FileDescription"),
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn read_pe_meta(_path: &Path) -> PeMeta {
    PeMeta::default()
}
