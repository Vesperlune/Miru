use crate::autostart;
use crate::config::save_config;
use crate::lifecycle::{open_settings_view, show_or_create_window};
use crate::{refresh_apps_index, AppState};
use std::sync::{Mutex, OnceLock};
use tauri::menu::{
    CheckMenuItem, CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, PredefinedMenuItem,
};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Wry};

static TRAY_AUTOSTART_ITEM: OnceLock<Mutex<Option<CheckMenuItem<Wry>>>> = OnceLock::new();

pub fn sync_autostart_menu_item(checked: bool) {
    if let Some(slot) = TRAY_AUTOSTART_ITEM.get() {
        if let Some(item) = slot.lock().unwrap().as_ref() {
            let _ = item.set_checked(checked);
        }
    }
}

pub fn setup_tray(app: &AppHandle) -> Result<(), String> {
    let state = app.state::<AppState>();
    let autostart_enabled = state.config.read().unwrap().autostart;

    let show_item = MenuItemBuilder::with_id("tray_show", "打开搜索框")
        .build(app)
        .map_err(|e| e.to_string())?;
    let settings_item = MenuItemBuilder::with_id("tray_settings", "偏好设置")
        .build(app)
        .map_err(|e| e.to_string())?;
    let rebuild_item = MenuItemBuilder::with_id("tray_rebuild", "重建应用索引")
        .build(app)
        .map_err(|e| e.to_string())?;
    let autostart_item = CheckMenuItemBuilder::with_id("tray_autostart", "开机静默自启")
        .checked(autostart_enabled)
        .build(app)
        .map_err(|e| e.to_string())?;
    let sep = PredefinedMenuItem::separator(app).map_err(|e| e.to_string())?;
    let quit_item = MenuItemBuilder::with_id("tray_quit", "退出 Miru")
        .build(app)
        .map_err(|e| e.to_string())?;

    let menu = MenuBuilder::new(app)
        .items(&[
            &show_item,
            &settings_item,
            &rebuild_item,
            &autostart_item,
            &sep,
            &quit_item,
        ])
        .build()
        .map_err(|e| e.to_string())?;

    let slot = TRAY_AUTOSTART_ITEM.get_or_init(|| Mutex::new(None));
    *slot.lock().unwrap() = Some(autostart_item.clone());

    let autostart_item_clone = autostart_item.clone();
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or_else(|| "缺少默认托盘图标".to_string())?;

    TrayIconBuilder::with_id("main-tray")
        .icon(icon)
        .tooltip("Miru · 按 Alt+Space 唤醒")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                show_or_create_window(app);
            }
        })
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "tray_show" => show_or_create_window(app),
            "tray_settings" => open_settings_view(app),
            "tray_rebuild" => {
                let app_handle = app.clone();
                std::thread::spawn(move || {
                    let _ = refresh_apps_index(&app_handle);
                });
            }
            "tray_autostart" => {
                let state = app.state::<AppState>();
                let old_val = state.config.read().unwrap().autostart;
                let new_val = !old_val;
                let app_handle = app.clone();
                let item_clone = autostart_item_clone.clone();
                std::thread::spawn(move || match autostart::set_autostart_enabled(new_val) {
                    Ok(mode) => {
                        let effective = mode != autostart::AutostartMode::Disabled;
                        let updated_cfg = {
                            let st = app_handle.state::<AppState>();
                            let mut cfg = st.config.write().unwrap();
                            cfg.autostart = effective;
                            let _ = save_config(&cfg);
                            cfg.clone()
                        };
                        let _ = item_clone.set_checked(effective);
                        let _ = app_handle.emit("miru:config-updated", updated_cfg);
                    }
                    Err(_) => {
                        let _ = item_clone.set_checked(old_val);
                    }
                });
            }
            "tray_quit" => {
                app.exit(0);
            }
            _ => {}
        })
        .build(app)
        .map_err(|e| format!("初始化托盘失败: {e}"))?;

    Ok(())
}

#[cfg(target_os = "windows")]
fn is_explorer_tray_ready() -> bool {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()).is_ok() }
}

/// Ensures the tray icon attaches cleanly if Windows Task Scheduler launches Miru
/// ahead of `explorer.exe` during early user logon.
#[cfg(target_os = "windows")]
pub fn spawn_early_boot_tray_guard(app: AppHandle) {
    use std::time::Duration;
    if is_explorer_tray_ready() {
        return;
    }

    std::thread::Builder::new()
        .name("miru-tray-guard".to_string())
        .spawn(move || {
            for _ in 0..75 {
                if app.tray_by_id("main-tray").is_none() {
                    return;
                }
                if is_explorer_tray_ready() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(400));
            }
            if !is_explorer_tray_ready() {
                return;
            }
            // Wait briefly for Explorer taskbar & TaskbarCreated broadcast to settle
            std::thread::sleep(Duration::from_millis(1500));
            let app_main = app.clone();
            let _ = app.run_on_main_thread(move || {
                let has_rect = app_main
                    .tray_by_id("main-tray")
                    .and_then(|t| t.rect().ok().flatten())
                    .is_some();
                if !has_rect {
                    let _ = app_main.remove_tray_by_id("main-tray");
                    let _ = setup_tray(&app_main);
                }
            });
        })
        .ok();
}

#[cfg(not(target_os = "windows"))]
pub fn spawn_early_boot_tray_guard(_app: AppHandle) {}
