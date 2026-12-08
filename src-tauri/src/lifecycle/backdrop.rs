use crate::lifecycle::WINDOW_WIDTH;
use crate::state::{AppState, BackdropMeta, BackdropOffsetPayload, BackdropPayload};
use std::sync::atomic::Ordering;
use tauri::{AppHandle, PhysicalPosition, Position, WebviewWindow};

#[derive(Debug, Clone, Copy)]
pub(crate) struct MonitorPlacement {
    pub mon_phys_x: i32,
    pub mon_phys_y: i32,
    pub mon_phys_w: i32,
    pub mon_phys_h: i32,
    pub scale: f64,
    pub win_phys_x: i32,
    pub win_phys_y: i32,
}

impl MonitorPlacement {
    pub(crate) fn win_logical_pos(self) -> (f64, f64) {
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        (
            self.win_phys_x as f64 / scale,
            self.win_phys_y as f64 / scale,
        )
    }
}

pub(crate) fn refresh_backdrop_snapshot(
    state: &AppState,
    placement: Option<MonitorPlacement>,
) -> bool {
    if let Some(p) = placement {
        if let Some(png) =
            capture_backdrop_png(p.mon_phys_x, p.mon_phys_y, p.mon_phys_w, p.mon_phys_h)
        {
            let scale = if p.scale > 0.0 { p.scale } else { 1.0 };
            let mut guard = state.backdrop.write().unwrap();
            let next_ver = guard.0.ver.wrapping_add(1).max(1);
            guard.0 = BackdropMeta {
                ver: next_ver,
                mon_phys_x: p.mon_phys_x,
                mon_phys_y: p.mon_phys_y,
                mon_phys_w: p.mon_phys_w,
                mon_phys_h: p.mon_phys_h,
                mon_logical_w: p.mon_phys_w as f64 / scale,
                mon_logical_h: p.mon_phys_h as f64 / scale,
                scale,
                offset_x: (p.win_phys_x - p.mon_phys_x) as f64 / scale,
                offset_y: (p.win_phys_y - p.mon_phys_y) as f64 / scale,
            };
            guard.1 = png;
            return true;
        }
    }
    let mut guard = state.backdrop.write().unwrap();
    guard.0 = BackdropMeta::default();
    guard.1.clear();
    false
}

/// Updates CSS backdrop scroll offsets immediately when moving within the captured monitor.
/// Returns `(is_same_monitor, updated_offset)`.
pub(crate) fn update_backdrop_offset_if_same_monitor(
    state: &AppState,
    win_phys_x: i32,
    win_phys_y: i32,
) -> (bool, Option<BackdropOffsetPayload>) {
    let show_mascot = state.config.read().unwrap().show_mascot;
    let mut guard = state.backdrop.write().unwrap();
    let meta = &mut guard.0;
    if meta.ver == 0 || meta.mon_phys_w <= 0 || meta.mon_phys_h <= 0 {
        return (false, None);
    }

    let scale = if meta.scale > 0.0 { meta.scale } else { 1.0 };
    let pill_mid_y = if show_mascot { 109.0 } else { 43.0 };
    let center_x = win_phys_x + (WINDOW_WIDTH * scale * 0.5).round() as i32;
    let center_y = win_phys_y + (pill_mid_y * scale).round() as i32;
    let same_monitor = center_x >= meta.mon_phys_x
        && center_x < meta.mon_phys_x + meta.mon_phys_w
        && center_y >= meta.mon_phys_y
        && center_y < meta.mon_phys_y + meta.mon_phys_h;

    let offset_x = (win_phys_x - meta.mon_phys_x) as f64 / scale;
    let offset_y = (win_phys_y - meta.mon_phys_y) as f64 / scale;
    meta.offset_x = offset_x;
    meta.offset_y = offset_y;

    (
        same_monitor,
        Some(BackdropOffsetPayload {
            x: offset_x,
            y: offset_y,
        }),
    )
}

#[cfg(target_os = "windows")]
pub(crate) fn is_left_mouse_button_down() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn is_left_mouse_button_down() -> bool {
    false
}

#[cfg(target_os = "windows")]
async fn set_window_capture_excluded(win: &WebviewWindow, excluded: bool) -> bool {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let win_main = win.clone();
    if win
        .run_on_main_thread(move || {
            use windows::Win32::Foundation::HWND;
            use windows::Win32::UI::WindowsAndMessaging::{
                SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE,
            };
            let ok = win_main
                .hwnd()
                .ok()
                .map(|raw| unsafe {
                    let hwnd = HWND(raw.0);
                    let flag = if excluded {
                        WDA_EXCLUDEFROMCAPTURE
                    } else {
                        WDA_NONE
                    };
                    SetWindowDisplayAffinity(hwnd, flag).is_ok()
                })
                .unwrap_or(false);
            let _ = tx.send(ok);
        })
        .is_err()
    {
        return false;
    }
    rx.await.unwrap_or(false)
}

#[cfg(target_os = "windows")]
pub(crate) async fn recapture_backdrop_at_current_pos(
    app: &AppHandle,
    win: &WebviewWindow,
    state: &AppState,
    expected_mgen: u64,
) -> Option<BackdropPayload> {
    let Ok(pos) = win.outer_position() else {
        return None;
    };
    let (mon_x, mon_y, mon_w, mon_h, scale) = find_monitor_bounds_for_point(app, pos.x, pos.y)
        .unwrap_or_else(|| {
            let s = win.scale_factor().unwrap_or(1.0);
            (
                pos.x,
                pos.y,
                (WINDOW_WIDTH * s).round() as i32,
                (560.0 * s).round() as i32,
                s,
            )
        });

    if !set_window_capture_excluded(win, true).await {
        return None;
    }

    let png_opt = tokio::task::spawn_blocking(move || {
        unsafe {
            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
            let _ = windows::Win32::Graphics::Dwm::DwmFlush();
        }
        capture_backdrop_png(mon_x, mon_y, mon_w, mon_h)
    })
    .await
    .ok()
    .flatten();

    // Always restore WDA_NONE unconditionally so normal screenshots can still capture Miru
    let _ = set_window_capture_excluded(win, false).await;

    let visible_end = state.lifecycle.is_visible.load(Ordering::SeqCst);
    if !visible_end || state.lifecycle.move_generation.load(Ordering::SeqCst) != expected_mgen {
        return None;
    }

    let final_pos = win.outer_position().unwrap_or(pos);
    let safe_scale = if scale > 0.0 { scale } else { 1.0 };

    match png_opt {
        Some(png) => {
            let mut guard = state.backdrop.write().unwrap();
            let next_ver = guard.0.ver.wrapping_add(1).max(1);
            let meta = BackdropMeta {
                ver: next_ver,
                mon_phys_x: mon_x,
                mon_phys_y: mon_y,
                mon_phys_w: mon_w,
                mon_phys_h: mon_h,
                mon_logical_w: mon_w as f64 / safe_scale,
                mon_logical_h: mon_h as f64 / safe_scale,
                scale: safe_scale,
                offset_x: (final_pos.x - mon_x) as f64 / safe_scale,
                offset_y: (final_pos.y - mon_y) as f64 / safe_scale,
            };
            let payload = meta.to_payload();
            guard.0 = meta;
            guard.1 = png;
            Some(payload)
        }
        None => {
            let mut guard = state.backdrop.write().unwrap();
            guard.0 = BackdropMeta::default();
            guard.1.clear();
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) async fn recapture_backdrop_at_current_pos(
    _app: &AppHandle,
    _win: &WebviewWindow,
    _state: &AppState,
    _expected_mgen: u64,
) -> Option<BackdropPayload> {
    None
}

#[cfg(target_os = "windows")]
fn find_monitor_bounds_for_point(
    app: &AppHandle,
    px: i32,
    py: i32,
) -> Option<(i32, i32, i32, i32, f64)> {
    let monitors = app.available_monitors().ok()?;
    let target = monitors
        .iter()
        .find(|m| {
            let mp = m.position();
            let ms = m.size();
            px >= mp.x && px < mp.x + ms.width as i32 && py >= mp.y && py < mp.y + ms.height as i32
        })
        .or_else(|| monitors.first())?;
    let mp = target.position();
    let ms = target.size();
    Some((
        mp.x,
        mp.y,
        ms.width as i32,
        ms.height as i32,
        target.scale_factor(),
    ))
}

#[cfg(target_os = "windows")]
pub(crate) fn capture_backdrop_png(
    phys_x: i32,
    phys_y: i32,
    phys_w: i32,
    phys_h: i32,
) -> Option<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits,
        ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, COLORONCOLOR, DIB_RGB_COLORS, HGDIOBJ, SRCCOPY,
    };

    if phys_w <= 0 || phys_h <= 0 || phys_w > 8192 || phys_h > 8192 {
        return None;
    }

    let out_w = (phys_w / 4).max(1);
    let out_h = (phys_h / 4).max(1);

    unsafe {
        let hdc_screen = GetDC(None);
        if hdc_screen.is_invalid() {
            return None;
        }
        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        if hdc_mem.is_invalid() {
            let _ = ReleaseDC(None, hdc_screen);
            return None;
        }
        // Allocate bitmap at 1/4 resolution directly (1.6 MB vs 25.6 MB at 3200x2000) and
        // let GDI StretchBlt perform hardware-accelerated downsample into system RAM.
        let hbmp = CreateCompatibleBitmap(hdc_screen, out_w, out_h);
        if hbmp.is_invalid() {
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(None, hdc_screen);
            return None;
        }

        let old_obj = SelectObject(hdc_mem, HGDIOBJ(hbmp.0));
        let _ = SetStretchBltMode(hdc_mem, COLORONCOLOR);
        let blt_ok = StretchBlt(
            hdc_mem,
            0,
            0,
            out_w,
            out_h,
            Some(hdc_screen),
            phys_x,
            phys_y,
            phys_w,
            phys_h,
            SRCCOPY,
        )
        .as_bool();
        let _ = SelectObject(hdc_mem, old_obj);

        let mut buf = vec![0u8; (out_w as usize) * (out_h as usize) * 4];
        let mut dib_ok = false;
        if blt_ok {
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: out_w,
                    biHeight: -out_h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let lines = GetDIBits(
                hdc_screen,
                hbmp,
                0,
                out_h as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            dib_ok = lines > 0;
        }

        let _ = DeleteObject(HGDIOBJ(hbmp.0));
        let _ = DeleteDC(hdc_mem);
        let _ = ReleaseDC(None, hdc_screen);

        if !dib_ok {
            return None;
        }

        // Convert BGRA -> RGBA in place with zero secondary buffer allocation
        for px in buf.as_chunks_mut::<4>().0 {
            px.swap(0, 2);
            px[3] = 255;
        }

        let mut png_bytes = Vec::with_capacity(64 * 1024);
        let encoder = PngEncoder::new_with_quality(
            &mut png_bytes,
            CompressionType::Fast,
            FilterType::NoFilter,
        );
        encoder
            .write_image(&buf, out_w as u32, out_h as u32, ExtendedColorType::Rgba8)
            .ok()?;
        Some(png_bytes)
    }
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn capture_backdrop_png(
    _phys_x: i32,
    _phys_y: i32,
    _phys_w: i32,
    _phys_h: i32,
) -> Option<Vec<u8>> {
    None
}

pub(crate) fn compute_cursor_monitor_placement(
    app: &AppHandle,
    state: &AppState,
) -> Option<MonitorPlacement> {
    let Ok(monitors) = app.available_monitors() else {
        *state.lifecycle.expected_pos.lock().unwrap() = None;
        return None;
    };
    let cursor = app.cursor_position().ok();

    let target_monitor = cursor
        .and_then(|pos| {
            monitors.iter().find(|m| {
                let mp = m.position();
                let ms = m.size();
                pos.x >= mp.x as f64
                    && pos.x < (mp.x + ms.width as i32) as f64
                    && pos.y >= mp.y as f64
                    && pos.y < (mp.y + ms.height as i32) as f64
            })
        })
        .or_else(|| {
            app.primary_monitor()
                .ok()
                .flatten()
                .as_ref()
                .and_then(|pm| monitors.iter().find(|m| m.name() == pm.name()))
        })
        .or_else(|| monitors.first());

    let Some(mon) = target_monitor else {
        *state.lifecycle.expected_pos.lock().unwrap() = None;
        return None;
    };

    let scale = mon.scale_factor();
    let mon_pos = mon.position();
    let mon_size = mon.size();
    let work = mon.work_area();
    let logical_x = work.position.x as f64 / scale;
    let logical_y = work.position.y as f64 / scale;
    let logical_w = work.size.width as f64 / scale;
    let logical_h = work.size.height as f64 / scale;

    let show_mascot = state.config.read().unwrap().show_mascot;
    let mascot_headroom = if show_mascot { 66.0 } else { 0.0 };
    let x = logical_x + ((logical_w - WINDOW_WIDTH) / 2.0).max(0.0);
    let max_y = (logical_h - 460.0 - mascot_headroom).max(8.0);
    let y = logical_y + (logical_h * 0.27 - mascot_headroom).clamp(8.0, max_y);
    let phys_x = (x * scale).round() as i32;
    let phys_y = (y * scale).round() as i32;
    *state.lifecycle.expected_pos.lock().unwrap() = Some((phys_x, phys_y));

    Some(MonitorPlacement {
        mon_phys_x: mon_pos.x,
        mon_phys_y: mon_pos.y,
        mon_phys_w: mon_size.width as i32,
        mon_phys_h: mon_size.height as i32,
        scale,
        win_phys_x: phys_x,
        win_phys_y: phys_y,
    })
}

pub(crate) fn position_window_on_cursor_monitor(
    app: &AppHandle,
    win: &WebviewWindow,
    state: &AppState,
) -> Option<MonitorPlacement> {
    if let Some(placement) = compute_cursor_monitor_placement(app, state) {
        let _ = win.set_position(Position::Physical(PhysicalPosition::new(
            placement.win_phys_x,
            placement.win_phys_y,
        )));
        Some(placement)
    } else {
        let _ = win.center();
        None
    }
}
