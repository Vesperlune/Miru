pub mod actions;
pub mod apps;
pub mod autostart;
pub mod commands;
pub mod config;
pub mod diagnostics;
pub mod everything;
pub mod filesearch;
pub mod hotkey;
pub mod lifecycle;
pub mod ntfs_service;
pub mod protocol;
pub mod search;
pub mod state;
pub mod tray;

pub use diagnostics::{run_self_test, run_startup_benchmark};
pub use state::{refresh_apps_index, AppState};

use crate::apps::index_snapshot_age;
use crate::apps::watcher::start_directory_watcher;
use crate::autostart::{reconcile_autostart_on_startup, AutostartMode};
use crate::config::{load_config, save_config};
use crate::hotkey::HotkeyController;
use crate::lifecycle::{
    compact_process_tree_working_sets, lower_current_thread_io_priority, show_or_create_window,
    toggle_window, LifecycleState,
};
use crate::protocol::handle_miruicon_request;
use crate::search::frecency::FrecencyStore;
use std::sync::{mpsc, Arc, RwLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager};

pub fn run_app(is_autostart: bool) {
    let cfg = load_config();
    let custom_dirs_init = cfg.custom_scan_dirs.clone();

    // Overlap binary index snapshot + frecency disk read with Win32 hotkey thread init
    let (preload_tx, preload_rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("miru-preload".to_string())
        .spawn(move || {
            let frecency = FrecencyStore::load();
            let snapshot = AppState::has_apps_snapshot();
            let _ = preload_tx.send((frecency, snapshot));
        })
        .ok();

    let lifecycle = Arc::new(LifecycleState::new());
    let app_handle_slot: Arc<RwLock<Option<AppHandle>>> = Arc::new(RwLock::new(None));
    let app_slot_hk = app_handle_slot.clone();
    let (hotkey_ctrl, hotkey_status) = HotkeyController::start(cfg.hotkey.clone(), move || {
        if let Some(app) = app_slot_hk.read().unwrap().as_ref() {
            toggle_window(app);
        }
    });

    let (frecency, had_snapshot) = preload_rx
        .recv()
        .unwrap_or_else(|_| (FrecencyStore::load(), AppState::has_apps_snapshot()));
    let has_snapshot = had_snapshot.is_some();
    let initial_apps = had_snapshot.unwrap_or_default();

    let state = AppState::new(
        cfg,
        initial_apps,
        frecency,
        hotkey_ctrl,
        hotkey_status,
        lifecycle,
    );

    let app_slot_setup = app_handle_slot;

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let silent = argv.iter().any(|a| a == "--autostart");
            if !silent {
                show_or_create_window(app);
            }
        }))
        .register_uri_scheme_protocol("miruicon", |ctx, request| {
            let raw_path = request.uri().path().trim_start_matches('/');
            handle_miruicon_request(ctx.app_handle(), raw_path)
        })
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            commands::get_bootstrap_info,
            commands::search_apps,
            commands::search_files,
            commands::launch_app_action,
            commands::reveal_app_location,
            commands::execute_file_action,
            commands::start_everything_bg,
            commands::probe_everything_status,
            commands::get_ntfs_status,
            commands::hydrate_ntfs_index,
            commands::install_ntfs_service,
            commands::uninstall_ntfs_service,
            commands::rebuild_ntfs_index,
            commands::save_settings,
            commands::rebind_hotkey_retry,
            commands::rebuild_app_index,
            commands::resize_main_window,
            commands::hide_main_window,
            commands::notify_window_ready,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            *app_slot_setup.write().unwrap() = Some(handle.clone());

            tray::setup_tray(&handle)?;

            // Only show window immediately if manually launched; --autostart stays pure ~1MB Rust daemon
            if !is_autostart {
                show_or_create_window(&handle);
            } else {
                tray::spawn_early_boot_tray_guard(handle.clone());
                compact_process_tree_working_sets();
            }

            // Reconcile actual COM autostart state, attach lightweight directory watcher, and defer
            // heavy full app rescan well past early desktop logon contention.
            let bg_handle = handle.clone();
            std::thread::Builder::new()
                .name("miru-bg-index".to_string())
                .spawn(move || {
                    let desired_autostart = {
                        let st = bg_handle.state::<AppState>();
                        let val = st.config.read().unwrap().autostart;
                        val
                    };
                    let actual_mode = reconcile_autostart_on_startup(desired_autostart);
                    let effective = actual_mode != AutostartMode::Disabled;
                    let updated_cfg = {
                        let st = bg_handle.state::<AppState>();
                        let mut cfg = st.config.write().unwrap();
                        if cfg.autostart != effective {
                            cfg.autostart = effective;
                            let _ = save_config(&cfg);
                            Some(cfg.clone())
                        } else {
                            None
                        }
                    };
                    tray::sync_autostart_menu_item(effective);
                    if let Some(cfg_snapshot) = updated_cfg {
                        let _ = bg_handle.emit("miru:config-updated", cfg_snapshot);
                    }

                    if is_autostart {
                        std::thread::sleep(Duration::from_millis(1500));
                        lower_current_thread_io_priority();

                        {
                            let st = bg_handle.state::<AppState>();
                            let configured = st.config.read().unwrap().everything_path.clone();
                            let _ = st.cached_everything_exe(configured.as_deref());
                            st.warm_recent_icons();
                        }

                        let watch_handle = bg_handle.clone();
                        let watcher = start_directory_watcher(&custom_dirs_init, move || {
                            let _ = refresh_apps_index(&watch_handle);
                        });
                        *bg_handle.state::<AppState>().watcher.lock().unwrap() = watcher;

                        if has_snapshot {
                            let fresh = index_snapshot_age()
                                .is_some_and(|age| age < Duration::from_secs(6 * 3600));
                            let defer_secs = if fresh { 45 } else { 20 };
                            std::thread::sleep(Duration::from_secs(defer_secs));
                        }
                        let _ = refresh_apps_index(&bg_handle);
                    } else {
                        if has_snapshot {
                            std::thread::sleep(Duration::from_millis(1200));
                        }
                        lower_current_thread_io_priority();
                        {
                            let st = bg_handle.state::<AppState>();
                            let configured = st.config.read().unwrap().everything_path.clone();
                            let _ = st.cached_everything_exe(configured.as_deref());
                            st.warm_recent_icons();
                        }
                        let _ = refresh_apps_index(&bg_handle);

                        let watch_handle = bg_handle.clone();
                        let watcher = start_directory_watcher(&custom_dirs_init, move || {
                            let _ = refresh_apps_index(&watch_handle);
                        });
                        *bg_handle.state::<AppState>().watcher.lock().unwrap() = watcher;
                    }

                    compact_process_tree_working_sets();
                })
                .ok();

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error building Miru")
        .run(|app, event| match event {
            tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } => {
                // Keep daemon running in tray only when last window closes/recycles; allow explicit exit(0)
                api.prevent_exit();
            }
            tauri::RunEvent::Exit => {
                app.state::<AppState>().file_search.shutdown();
            }
            _ => {}
        });
}
