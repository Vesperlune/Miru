use std::fs;
use std::path::Path;

pub fn fnv1a_64_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in input.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

#[cfg(target_os = "windows")]
pub struct ComGuard {
    initialized: bool,
}

#[cfg(target_os = "windows")]
impl ComGuard {
    pub fn new() -> Self {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self {
            initialized: hr.is_ok(),
        }
    }
}

#[cfg(target_os = "windows")]
impl Default for ComGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_os = "windows")]
impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                windows::Win32::System::Com::CoUninitialize();
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn extract_shell_item_icon(
    item: &windows::Win32::UI::Shell::IShellItem,
    out_png: &Path,
) -> bool {
    use windows::core::Interface;
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
    };

    if out_png.exists() {
        return true;
    }
    let Ok(factory) = item.cast::<IShellItemImageFactory>() else {
        return false;
    };

    let size = SIZE { cx: 64, cy: 64 };
    let hbmp = unsafe {
        factory
            .GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .or_else(|_| factory.GetImage(size, SIIGBF_RESIZETOFIT))
    };

    match hbmp {
        Ok(bmp) => {
            let ok = save_hbitmap_to_png(bmp, None, out_png);
            unsafe {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            ok
        }
        Err(_) => false,
    }
}

#[cfg(target_os = "windows")]
pub fn extract_path_icon(target_path: &str, out_png: &Path) -> bool {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::SIZE;
    use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
    use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_NORMAL;
    use windows::Win32::UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SHGetFileInfoW, SHFILEINFOW,
        SHGFI_ICON, SHGFI_LARGEICON, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY, SIIGBF_RESIZETOFIT,
    };
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    if out_png.exists() {
        return true;
    }

    let wide = HSTRING::from(target_path);
    if let Ok(factory) = unsafe {
        SHCreateItemFromParsingName::<_, _, IShellItemImageFactory>(PCWSTR(wide.as_ptr()), None)
    } {
        let size = SIZE { cx: 64, cy: 64 };
        if let Ok(bmp) = unsafe {
            factory
                .GetImage(size, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
                .or_else(|_| factory.GetImage(size, SIIGBF_RESIZETOFIT))
        } {
            let ok = save_hbitmap_to_png(bmp, None, out_png);
            unsafe {
                let _ = DeleteObject(HGDIOBJ(bmp.0));
            }
            if ok {
                return true;
            }
        }
    }

    // Fallback: SHGetFileInfoW
    unsafe {
        let mut sfi = SHFILEINFOW::default();
        let ret = SHGetFileInfoW(
            PCWSTR(wide.as_ptr()),
            FILE_ATTRIBUTE_NORMAL,
            Some(&mut sfi),
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ret == 0 || sfi.hIcon.is_invalid() {
            return false;
        }
        let mut info = ICONINFO::default();
        let ok = if GetIconInfo(sfi.hIcon, &mut info).is_ok() {
            let saved = if !info.hbmColor.is_invalid() {
                let mask_opt = (!info.hbmMask.is_invalid()).then_some(info.hbmMask);
                save_hbitmap_to_png(info.hbmColor, mask_opt, out_png)
            } else {
                false
            };
            if !info.hbmColor.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
            }
            if !info.hbmMask.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
            }
            saved
        } else {
            false
        };
        let _ = DestroyIcon(sfi.hIcon);
        ok
    }
}

#[cfg(target_os = "windows")]
pub fn save_hicon_to_png(
    hicon: windows::Win32::UI::WindowsAndMessaging::HICON,
    out_png: &Path,
) -> bool {
    use windows::Win32::Graphics::Gdi::{DeleteObject, HGDIOBJ};
    use windows::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    if out_png.exists() {
        return true;
    }
    unsafe {
        let mut info = ICONINFO::default();
        if GetIconInfo(hicon, &mut info).is_err() {
            return false;
        }
        let saved = if !info.hbmColor.is_invalid() {
            let mask_opt = (!info.hbmMask.is_invalid()).then_some(info.hbmMask);
            save_hbitmap_to_png(info.hbmColor, mask_opt, out_png)
        } else {
            false
        };
        if !info.hbmColor.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
        }
        if !info.hbmMask.is_invalid() {
            let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
        }
        saved
    }
}

#[cfg(target_os = "windows")]
fn read_bitmap_bgra(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
) -> Option<(u32, u32, Vec<u8>)> {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        GetDIBits, GetObjectW, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };

    unsafe {
        let mut bm = BITMAP::default();
        if GetObjectW(
            windows::Win32::Graphics::Gdi::HGDIOBJ(hbmp.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut c_void),
        ) == 0
        {
            return None;
        }
        let width = bm.bmWidth.max(1) as u32;
        let height = bm.bmHeight.unsigned_abs().max(1);
        if width > 512 || height > 512 {
            return None;
        }

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width as i32,
                biHeight: -(height as i32), // top-down
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let lines = GetDIBits(
            hdc,
            hbmp,
            0,
            height,
            Some(pixels.as_mut_ptr() as *mut c_void),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            return None;
        }
        Some((width, height, pixels))
    }
}

#[cfg(target_os = "windows")]
fn save_hbitmap_to_png(
    hbmp: windows::Win32::Graphics::Gdi::HBITMAP,
    mask: Option<windows::Win32::Graphics::Gdi::HBITMAP>,
    out_png: &Path,
) -> bool {
    use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, DeleteDC};

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return false;
        }
        let Some((width, height, mut bgra)) = read_bitmap_bgra(hdc, hbmp) else {
            let _ = DeleteDC(hdc);
            return false;
        };

        let mut has_alpha = false;
        let mut has_rgb = false;
        for px in bgra.as_chunks::<4>().0 {
            if px[3] != 0 {
                has_alpha = true;
            }
            if px[0] != 0 || px[1] != 0 || px[2] != 0 {
                has_rgb = true;
            }
        }

        if !has_rgb && !has_alpha {
            let _ = DeleteDC(hdc);
            return false;
        }

        let mask_bgra = if !has_alpha {
            mask.and_then(|m| read_bitmap_bgra(hdc, m))
        } else {
            None
        };
        let _ = DeleteDC(hdc);

        // Convert BGRA -> RGBA and recover alpha when legacy icon lacks alpha channel
        for (i, px) in bgra.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let b = px[0];
            let g = px[1];
            let r = px[2];
            let mut a = px[3];
            if !has_alpha {
                if let Some((mw, mh, ref mb)) = mask_bgra {
                    if mw == width && mh == height {
                        // Mask bit white (255) = transparent, black (0) = opaque
                        let mval = mb[i * 4];
                        a = if mval > 128 { 0 } else { 255 };
                    } else {
                        a = if r == 0 && g == 0 && b == 0 { 0 } else { 255 };
                    }
                } else {
                    a = if r == 0 && g == 0 && b == 0 { 0 } else { 255 };
                }
                px[0] = r;
                px[1] = g;
                px[2] = b;
                px[3] = a;
            } else if a > 0 && a < 255 {
                // IShellItemImageFactory returns PARGB32 (premultiplied); un-premultiply for clean edges
                let a16 = a as u16;
                px[0] = (((r as u16) * 255) / a16).min(255) as u8;
                px[1] = (((g as u16) * 255) / a16).min(255) as u8;
                px[2] = (((b as u16) * 255) / a16).min(255) as u8;
                px[3] = a;
            } else {
                px[0] = r;
                px[1] = g;
                px[2] = b;
                px[3] = a;
            }
        }

        if let Some(parent) = out_png.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let Some(img) = image::RgbaImage::from_raw(width, height, bgra) else {
            return false;
        };
        let tmp = out_png.with_extension("png.tmp");
        if img.save_with_format(&tmp, image::ImageFormat::Png).is_err() {
            let _ = fs::remove_file(&tmp);
            return false;
        }
        fs::rename(&tmp, out_png).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_png_via_tmp_rename_succeeds() {
        let dir = std::env::temp_dir().join(format!("miru_icon_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let out_png = dir.join("test_icon.png");
        let tmp = out_png.with_extension("png.tmp");
        let img = image::RgbaImage::from_pixel(16, 16, image::Rgba([37, 99, 235, 255]));
        img.save_with_format(&tmp, image::ImageFormat::Png)
            .expect("png.tmp save must succeed with explicit ImageFormat::Png");
        fs::rename(&tmp, &out_png).expect("rename must succeed");

        let bytes = fs::read(&out_png).expect("read png");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        let decoded = image::open(&out_png).expect("valid png");
        assert_eq!(decoded.width(), 16);
        let _ = fs::remove_dir_all(&dir);
    }
}
