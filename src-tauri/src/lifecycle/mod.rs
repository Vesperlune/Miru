pub mod backdrop;
pub mod memory;

use crate::config::AppConfig;
use crate::state::{AppState, BootstrapInfo};
use backdrop::{
    compute_cursor_monitor_placement, is_left_mouse_button_down, position_window_on_cursor_monitor,
    recapture_backdrop_at_current_pos, refresh_backdrop_snapshot,
    update_backdrop_offset_if_same_monitor, MonitorPlacement,
};
use memory::{
    compact_webview_child_working_sets, configure_lean_webview_settings,
    resume_webview_if_suspended, set_webview_memory_low, suspend_webview,
};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    AppHandle, Emitter, LogicalSize, Manager, PhysicalPosition, Position, Size, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

pub use memory::{compact_process_tree_working_sets, lower_current_thread_io_priority};

pub const WINDOW_WIDTH: f64 = 768.0;
pub const WINDOW_MIN_HEIGHT: f64 = 96.0;
pub const WINDOW_MAX_HEIGHT: f64 = 626.0;
const LEAN_WEBVIEW2_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,MediaRouter --disable-background-networking --disable-sync --disable-component-update --disable-domain-reliability --no-first-run";

pub struct LifecycleState {
    pub is_visible: AtomicBool,
    pub pending_cold_show: AtomicBool,
    pub hide_generation: AtomicU64,
    pub move_generation: AtomicU64,
    pub last_shown_at: Mutex<Instant>,
    pub expected_pos: Mutex<Option<(i32, i32)>>,
}

impl LifecycleState {
    pub fn new() -> Self {
        Self {
            is_visible: AtomicBool::new(false),
            pending_cold_show: AtomicBool::new(false),
            hide_generation: AtomicU64::new(0),
            move_generation: AtomicU64::new(0),
            last_shown_at: Mutex::new(Instant::now() - Duration::from_secs(10)),
            expected_pos: Mutex::new(None),
        }
    }
}

impl Default for LifecycleState {
    fn default() -> Self {
        Self::new()
    }
}

pub fn compute_initial_window_height(
    cfg: &AppConfig,
    recent_count: usize,
    open_settings: bool,
) -> f64 {
    let top_pad = if cfg.show_mascot { 82.0 } else { 16.0 };
    let outer_chrome_height = top_pad + 54.0 + 26.0;
    let max_window_height = 560.0 + (top_pad - 16.0);

    if open_settings {
        return top_pad + 54.0 + 10.0 + 320.0 + 24.0;
    }

    let visible_recent = if cfg.show_recent_apps {
        recent_count.min(7)
    } else {
        0
    };
    if visible_recent == 0 {
        return outer_chrome_height;
    }

    let panel_h = 24.0 + 94.0 + 22.0;
    (top_pad + 54.0 + 10.0 + panel_h + 24.0).clamp(outer_chrome_height, max_window_height)
}

pub fn build_cold_start_init_script(bootstrap: &BootstrapInfo, initial_height: f64) -> String {
    let json = serde_json::to_string(bootstrap)
        .unwrap_or_else(|_| "null".to_string())
        .replace("</", "<\\/");
    format!(
        "window.__MIRU_BOOTSTRAP__ = {json};\n\
         window.__MIRU_INITIAL_HEIGHT__ = {initial_height};\n\
         if (window.__MIRU_BOOTSTRAP__ && window.__MIRU_BOOTSTRAP__.backdrop && window.__MIRU_BOOTSTRAP__.backdrop.ver > 0) {{\n\
           var __miruImg = new Image();\n\
           __miruImg.src = \"http://miruicon.localhost/__backdrop.png?v=\" + window.__MIRU_BOOTSTRAP__.backdrop.ver;\n\
           window.__MIRU_PRELOAD_BACKDROP__ = __miruImg;\n\
         }}\n"
    )
}

pub fn toggle_window(app: &AppHandle) {
    let state = app.state::<AppState>();
    if state.lifecycle.pending_cold_show.load(Ordering::SeqCst) {
        hide_window_and_schedule_suspend(app);
        return;
    }
    if let Some(win) = app.get_webview_window("main") {
        let visible = win.is_visible().unwrap_or(false);
        if visible && state.lifecycle.is_visible.load(Ordering::SeqCst) {
            hide_window_and_schedule_suspend(app);
            return;
        }
    }
    show_or_create_window_internal(app, false);
}

pub fn open_settings_view(app: &AppHandle) {
    let state = app.state::<AppState>();
    if let Some(win) = app.get_webview_window("main") {
        if win.is_visible().unwrap_or(false) && state.lifecycle.is_visible.load(Ordering::SeqCst) {
            let _ = win.set_focus();
            let _ = app.emit("miru:open-settings", ());
            return;
        }
    }
    show_or_create_window_internal(app, true);
}

pub fn show_or_create_window(app: &AppHandle) {
    show_or_create_window_internal(app, false);
}

fn show_or_create_window_internal(app: &AppHandle, open_settings: bool) {
    let state = app.state::<AppState>();
    // Invalidate any pending suspend / recycle / drag recapture timers
    state
        .lifecycle
        .hide_generation
        .fetch_add(1, Ordering::SeqCst);
    state
        .lifecycle
        .move_generation
        .fetch_add(1, Ordering::SeqCst);

    if let Some(w) = app.get_webview_window("main") {
        state
            .lifecycle
            .pending_cold_show
            .store(false, Ordering::SeqCst);
        state.lifecycle.is_visible.store(false, Ordering::SeqCst);
        if w.is_visible().unwrap_or(false) {
            let _ = w.hide();
        }
        resume_webview_if_suspended(&w);
        let placement = position_window_on_cursor_monitor(app, &w, &state);
        refresh_backdrop_snapshot(&state, placement);
        let payload = state.snapshot_shown_payload();
        *state.lifecycle.last_shown_at.lock().unwrap() = Instant::now();
        state.lifecycle.is_visible.store(true, Ordering::SeqCst);
        let _ = w.show();
        let _ = w.set_focus();
        let _ = w.emit("miru:shown", payload);
        if open_settings {
            let _ = app.emit("miru:open-settings", ());
        }
        return;
    }

    let show_gen = state.lifecycle.hide_generation.load(Ordering::SeqCst);
    let placement = compute_cursor_monitor_placement(app, &state);
    refresh_backdrop_snapshot(&state, placement);
    let bootstrap = state.snapshot_bootstrap_info(open_settings);
    let initial_height = compute_initial_window_height(
        &bootstrap.config,
        bootstrap.recent_apps.len(),
        open_settings,
    );

    state
        .lifecycle
        .pending_cold_show
        .store(true, Ordering::SeqCst);
    if create_main_window(app, &state, placement, initial_height, &bootstrap).is_err() {
        state
            .lifecycle
            .pending_cold_show
            .store(false, Ordering::SeqCst);
        return;
    }

    // Failsafe reveal in case WebView2 initialization script / IPC stalls past 400ms
    let app_failsafe = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let current_gen = app_failsafe
            .state::<AppState>()
            .lifecycle
            .hide_generation
            .load(Ordering::SeqCst);
        if current_gen == show_gen {
            notify_window_ready(&app_failsafe);
        }
    });
}

pub fn notify_window_ready(app: &AppHandle) {
    let state = app.state::<AppState>();
    if !state
        .lifecycle
        .pending_cold_show
        .swap(false, Ordering::SeqCst)
    {
        return;
    }
    if let Some(win) = app.get_webview_window("main") {
        *state.lifecycle.last_shown_at.lock().unwrap() = Instant::now();
        state.lifecycle.is_visible.store(true, Ordering::SeqCst);
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn hide_window_and_schedule_suspend(app: &AppHandle) {
    let state = app.state::<AppState>();
    let was_pending = state
        .lifecycle
        .pending_cold_show
        .swap(false, Ordering::SeqCst);
    if !state.lifecycle.is_visible.swap(false, Ordering::SeqCst) && !was_pending {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.hide();
        }
        return;
    }

    let gen = state
        .lifecycle
        .hide_generation
        .fetch_add(1, Ordering::SeqCst)
        + 1;
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
        set_webview_memory_low(&win);
    }

    let idle_minutes = state.config.read().unwrap().idle_recycle_minutes;
    let app_handle = app.clone();
    tauri::async_runtime::spawn(async move {
        // Tier 1 (5s hidden): suspend WebView2 script/timers while keeping dirty RAM hot
        tokio::time::sleep(Duration::from_secs(5)).await;
        {
            let st = app_handle.state::<AppState>();
            if st.lifecycle.is_visible.load(Ordering::SeqCst)
                || st.lifecycle.hide_generation.load(Ordering::SeqCst) != gen
            {
                return;
            }
            if let Some(win) = app_handle.get_webview_window("main") {
                suspend_webview(&win);
            }
        }

        // Tier 2 (45s hidden): trim only msedgewebview2 child working sets; keep miru.exe hot
        let stage2_secs = (idle_minutes as u64).saturating_mul(60);
        let mut elapsed_secs = 5u64;
        if idle_minutes == 0 || stage2_secs > 45 {
            tokio::time::sleep(Duration::from_secs(40)).await;
            elapsed_secs = 45;
            let st = app_handle.state::<AppState>();
            if st.lifecycle.is_visible.load(Ordering::SeqCst)
                || st.lifecycle.hide_generation.load(Ordering::SeqCst) != gen
            {
                return;
            }
            compact_webview_child_working_sets();
        }

        // Stage 2: optional full WebView recycle back to ~1.5 MB pure Rust daemon
        if idle_minutes > 0 {
            let remain = stage2_secs.saturating_sub(elapsed_secs);
            if remain > 0 {
                tokio::time::sleep(Duration::from_secs(remain)).await;
            }
            let st = app_handle.state::<AppState>();
            if st.lifecycle.is_visible.load(Ordering::SeqCst)
                || st.lifecycle.hide_generation.load(Ordering::SeqCst) != gen
            {
                return;
            }
            if st.config.read().unwrap().ntfs_recycle_with_idle {
                st.file_search.evict_to_disk();
            }
            st.clear_icon_cache();
            if let Some(win) = app_handle.get_webview_window("main") {
                let _ = win.destroy();
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
            compact_process_tree_working_sets();
        }
    });
}

pub fn set_window_height(win: &WebviewWindow, height: f64) {
    let clamped = height.clamp(WINDOW_MIN_HEIGHT, WINDOW_MAX_HEIGHT);
    let _ = win.set_size(Size::Logical(LogicalSize::new(WINDOW_WIDTH, clamped)));
}

fn create_main_window(
    app: &AppHandle,
    _state: &AppState,
    placement: Option<MonitorPlacement>,
    initial_height: f64,
    bootstrap: &BootstrapInfo,
) -> Result<WebviewWindow, String> {
    let init_script = build_cold_start_init_script(bootstrap, initial_height);
    let clamped_h = initial_height.clamp(WINDOW_MIN_HEIGHT, WINDOW_MAX_HEIGHT);

    let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
        .title("Miru")
        .inner_size(WINDOW_WIDTH, clamped_h)
        .additional_browser_args(LEAN_WEBVIEW2_ARGS)
        .browser_extensions_enabled(false)
        .browser_accelerator_keys(false)
        .disable_drag_drop_handler()
        .initialization_script(init_script)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .visible(false);

    if let Some(p) = placement {
        let (lx, ly) = p.win_logical_pos();
        builder = builder.position(lx, ly);
    }

    let win = builder
        .build()
        .map_err(|e| format!("创建主窗口失败: {e}"))?;

    if let Some(p) = placement {
        let _ = win.set_position(Position::Physical(PhysicalPosition::new(
            p.win_phys_x,
            p.win_phys_y,
        )));
    } else {
        let _ = win.center();
    }

    configure_lean_webview_settings(&win);

    let app_handle = app.clone();
    let win_for_events = win.clone();
    win.on_window_event(move |event| match event {
        WindowEvent::Focused(false) => {
            let st = app_handle.state::<AppState>();
            // 180ms focus grace period after showing so Windows activation settles
            let elapsed = st.lifecycle.last_shown_at.lock().unwrap().elapsed();
            if elapsed > Duration::from_millis(180)
                && st.lifecycle.is_visible.load(Ordering::SeqCst)
            {
                hide_window_and_schedule_suspend(&app_handle);
            }
        }
        WindowEvent::Moved(pos) => {
            let st = app_handle.state::<AppState>();
            if !st.lifecycle.is_visible.load(Ordering::SeqCst) {
                return;
            }
            let (same_monitor, offset_opt) =
                update_backdrop_offset_if_same_monitor(&st, pos.x, pos.y);
            if let Some(offset) = offset_opt {
                let _ = win_for_events.emit("miru:backdrop-offset", offset);
            }
            if same_monitor {
                return;
            }

            // Crossed onto a different monitor: keep current backdrop/frosting until mouse release,
            // then capture the new monitor once settled.
            let mgen = st.lifecycle.move_generation.fetch_add(1, Ordering::SeqCst) + 1;
            let app_bg = app_handle.clone();
            let win_bg = win_for_events.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    let st = app_bg.state::<AppState>();
                    if !st.lifecycle.is_visible.load(Ordering::SeqCst)
                        || st.lifecycle.move_generation.load(Ordering::SeqCst) != mgen
                    {
                        return;
                    }
                    if !is_left_mouse_button_down() {
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
                let st = app_bg.state::<AppState>();
                if !st.lifecycle.is_visible.load(Ordering::SeqCst)
                    || st.lifecycle.move_generation.load(Ordering::SeqCst) != mgen
                {
                    return;
                }
                if let Some(payload) =
                    recapture_backdrop_at_current_pos(&app_bg, &win_bg, &st, mgen).await
                {
                    let _ = win_bg.emit("miru:backdrop-updated", payload);
                }
            });
        }
        _ => {}
    });

    Ok(win)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hotkey::HotkeyStatus;
    use crate::state::BackdropPayload;

    #[test]
    fn initial_height_matches_frontend_layout_formula() {
        let mut cfg = AppConfig {
            show_mascot: true,
            show_recent_apps: true,
            ..Default::default()
        };

        assert_eq!(compute_initial_window_height(&cfg, 7, false), 310.0);
        assert_eq!(compute_initial_window_height(&cfg, 0, false), 162.0);
        assert_eq!(compute_initial_window_height(&cfg, 7, true), 490.0);

        cfg.show_mascot = false;
        assert_eq!(compute_initial_window_height(&cfg, 7, false), 244.0);
        assert_eq!(compute_initial_window_height(&cfg, 0, false), 96.0);
        assert_eq!(compute_initial_window_height(&cfg, 7, true), 424.0);

        cfg.show_recent_apps = false;
        assert_eq!(compute_initial_window_height(&cfg, 7, false), 96.0);
    }

    #[test]
    fn cold_start_init_script_embeds_bootstrap_and_preload() {
        let info = BootstrapInfo {
            config: AppConfig::default(),
            hotkey_status: HotkeyStatus {
                hotkey: "Alt+Space".into(),
                active: true,
                error: None,
            },
            everything_status: crate::everything::ipc_v14::EverythingAvailability::Ready,
            everything_exe_path: None,
            recent_apps: Vec::new(),
            total_apps: 12,
            backdrop: BackdropPayload {
                ver: 42,
                offset_x: 10.0,
                offset_y: 20.0,
                mon_w: 1920.0,
                mon_h: 1080.0,
            },
            open_settings: false,
        };
        let script = build_cold_start_init_script(&info, 162.0);
        assert!(script.contains("window.__MIRU_BOOTSTRAP__"));
        assert!(script.contains("\"ver\":42"));
        assert!(script.contains("window.__MIRU_INITIAL_HEIGHT__ = 162;"));
        assert!(script.contains("__backdrop.png?v="));
        assert!(!script.contains("</script"));
    }
}
