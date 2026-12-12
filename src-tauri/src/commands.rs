use crate::actions;
use crate::apps::watcher::start_directory_watcher;
use crate::autostart;
use crate::config::{self, save_config, AppConfig, FileSearchBackend};
use crate::everything;
use crate::everything::ipc_v14::{EverythingAvailability, EverythingQueryOutcome};
use crate::everything::launch_everything_background;
use crate::filesearch::NtfsStatusInfo;
use crate::hotkey::HotkeyStatus;
use crate::lifecycle::{
    hide_window_and_schedule_suspend, notify_window_ready as reveal_cold_window_if_pending,
    set_window_height,
};
use crate::search::ranker::AppSearchResponse;
use crate::state::{refresh_apps_index, AppState, BootstrapInfo};
use std::time::Duration;
use tauri::{AppHandle, Manager, State, WebviewWindow};

// ---------------------------------------------------------------------------
// Bootstrap & Settings
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_bootstrap_info(state: State<'_, AppState>) -> BootstrapInfo {
    state.snapshot_bootstrap_info(false)
}

#[tauri::command]
pub fn save_settings(
    mut new_config: AppConfig,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<BootstrapInfo, String> {
    let old_cfg = state.config.read().unwrap().clone();

    if new_config.autostart != old_cfg.autostart
        || (new_config.autostart && !autostart::is_autostart_enabled())
    {
        let mode = autostart::set_autostart_enabled(new_config.autostart)?;
        let effective = mode != autostart::AutostartMode::Disabled;
        new_config.autostart = effective;
        crate::tray::sync_autostart_menu_item(effective);
    }

    if new_config.hotkey != old_cfg.hotkey {
        let status = state.hotkey_ctrl.rebind(&new_config.hotkey);
        *state.hotkey_status.write().unwrap() = status;
    }

    let dirs_changed = new_config.custom_scan_dirs != old_cfg.custom_scan_dirs;
    let everything_path_changed = new_config.everything_path != old_cfg.everything_path;
    if new_config.file_prefix.is_empty() {
        new_config.file_prefix = "f ".to_string();
    }
    config::sanitize_appearance_colors(&mut new_config);

    save_config(&new_config)?;
    *state.config.write().unwrap() = new_config.clone();
    if everything_path_changed {
        state.invalidate_everything_exe_cache();
    }

    if dirs_changed {
        let app_handle = app.clone();
        let custom = new_config.custom_scan_dirs.clone();
        std::thread::spawn(move || {
            let _ = refresh_apps_index(&app_handle);
            let app_cb = app_handle.clone();
            let new_watcher = start_directory_watcher(&custom, move || {
                let _ = refresh_apps_index(&app_cb);
            });
            *app_handle.state::<AppState>().watcher.lock().unwrap() = new_watcher;
        });
    }

    Ok(state.snapshot_bootstrap_info(false))
}

#[tauri::command]
pub fn rebind_hotkey_retry(hotkey: String, state: State<'_, AppState>) -> HotkeyStatus {
    let st = state.hotkey_ctrl.rebind(&hotkey);
    *state.hotkey_status.write().unwrap() = st.clone();
    st
}

// ---------------------------------------------------------------------------
// App Search & Launch
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn search_apps(
    query: String,
    limit: Option<usize>,
    state: State<'_, AppState>,
) -> AppSearchResponse {
    let apps = state.apps.read().unwrap();
    let frec = state.frecency.lock().unwrap();
    let mut ranker = state.ranker.lock().unwrap();
    ranker.search(&apps, &frec, &query, limit.unwrap_or(36))
}

#[tauri::command]
pub fn launch_app_action(
    app_id: String,
    query: String,
    as_admin: bool,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let target = {
        let apps = state.apps.read().unwrap();
        apps.iter()
            .find(|a| a.id == app_id)
            .map(|a| a.launch_target.clone())
            .ok_or_else(|| "未找到目标应用".to_string())?
    };

    actions::launch_app(&target, as_admin)?;

    {
        let mut frec = state.frecency.lock().unwrap();
        frec.record_launch(&app_id, &query);
        let _ = frec.save();
    }

    hide_window_and_schedule_suspend(&app);
    Ok(())
}

#[tauri::command]
pub fn reveal_app_location(
    app_id: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let path = {
        let apps = state.apps.read().unwrap();
        apps.iter()
            .find(|a| a.id == app_id)
            .and_then(|a| a.launch_target.display_path().map(ToString::to_string))
            .ok_or_else(|| "该应用（如 UWP 应用）没有直接磁盘路径".to_string())?
    };
    actions::reveal_in_explorer(&path)?;
    hide_window_and_schedule_suspend(&app);
    Ok(())
}

#[tauri::command]
pub async fn rebuild_app_index(app: AppHandle) -> Result<usize, String> {
    let app_handle = app.clone();
    tokio::task::spawn_blocking(move || refresh_apps_index(&app_handle))
        .await
        .map_err(|e| format!("重建索引任务异常: {e}"))?
}

// ---------------------------------------------------------------------------
// File Search & Actions
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn search_files(
    query: String,
    max_results: Option<u32>,
    state: State<'_, AppState>,
) -> Result<Option<EverythingQueryOutcome>, String> {
    let gen_id = everything::next_generation();
    let limit = max_results.unwrap_or(50);
    let cfg = state.config.read().unwrap().clone();
    let mgr = state.file_search.clone();
    let res = tokio::task::spawn_blocking(move || {
        mgr.search(
            &query,
            limit,
            gen_id,
            cfg.file_search_backend,
            cfg.demote_system_noise,
            cfg.file_pinyin_search,
        )
    })
    .await
    .map_err(|e| format!("文件搜索线程错误: {e}"))?;
    Ok(res)
}

#[tauri::command]
pub fn execute_file_action(
    action: String,
    full_path: String,
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<(), String> {
    match action.as_str() {
        "open" => {
            actions::open_path_or_uri(&full_path, false)?;
            state.file_search.record_file_open(&full_path);
            hide_window_and_schedule_suspend(&app);
        }
        "open_admin" => {
            actions::open_path_or_uri(&full_path, true)?;
            state.file_search.record_file_open(&full_path);
            hide_window_and_schedule_suspend(&app);
        }
        "reveal" => {
            actions::reveal_in_explorer(&full_path)?;
            hide_window_and_schedule_suspend(&app);
        }
        "copy_path" => {
            actions::copy_text_to_clipboard(&full_path)?;
        }
        "copy_file" => {
            actions::copy_file_to_clipboard(&full_path)?;
        }
        other => return Err(format!("未知文件动作: {other}")),
    }
    Ok(())
}

#[tauri::command]
pub async fn start_everything_bg(
    state: State<'_, AppState>,
) -> Result<EverythingQueryOutcome, String> {
    let configured = state.config.read().unwrap().everything_path.clone();
    tokio::task::spawn_blocking(move || {
        launch_everything_background(configured.as_deref())?;
        // Wait up to ~2.5s for Everything IPC window to come online
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(100));
            if everything::ipc_v14::win_ipc::probe_running() == EverythingAvailability::Ready {
                return Ok(EverythingQueryOutcome {
                    status: EverythingAvailability::Ready,
                    total_items: 0,
                    items: Vec::new(),
                    elapsed_ms: 0,
                    instance_kind: "Everything".into(),
                    error_detail: None,
                });
            }
        }
        Ok(everything::ipc_v14::win_ipc::query_sync("", 1, 1))
    })
    .await
    .map_err(|e| format!("启动 Everything 任务异常: {e}"))?
}

#[tauri::command]
pub fn probe_everything_status(
    state: State<'_, AppState>,
) -> (EverythingAvailability, Option<String>) {
    state.invalidate_everything_exe_cache();
    state.probe_file_search_status()
}

// ---------------------------------------------------------------------------
// Built-in NTFS Service
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_ntfs_status(state: State<'_, AppState>) -> NtfsStatusInfo {
    state.file_search.status_info()
}

#[tauri::command]
pub fn hydrate_ntfs_index(state: State<'_, AppState>) {
    if state.config.read().unwrap().file_search_backend == FileSearchBackend::Builtin {
        state.file_search.ensure_hydrated_background();
    }
}

#[tauri::command]
pub async fn install_ntfs_service(state: State<'_, AppState>) -> Result<NtfsStatusInfo, String> {
    let mgr = state.file_search.clone();
    tokio::task::spawn_blocking(move || mgr.install_service_and_build())
        .await
        .map_err(|e| format!("安装索引服务异常: {e}"))?
}

#[tauri::command]
pub async fn uninstall_ntfs_service(state: State<'_, AppState>) -> Result<NtfsStatusInfo, String> {
    let mgr = state.file_search.clone();
    tokio::task::spawn_blocking(move || mgr.uninstall_service_and_clear())
        .await
        .map_err(|e| format!("卸载索引服务异常: {e}"))?
}

#[tauri::command]
pub async fn rebuild_ntfs_index(state: State<'_, AppState>) -> Result<NtfsStatusInfo, String> {
    let mgr = state.file_search.clone();
    tokio::task::spawn_blocking(move || mgr.rebuild_index())
        .await
        .map_err(|e| format!("重建全盘索引异常: {e}"))?
}

// ---------------------------------------------------------------------------
// Window Control
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn resize_main_window(height: f64, window: WebviewWindow) {
    set_window_height(&window, height);
}

#[tauri::command]
pub fn hide_main_window(app: AppHandle) {
    hide_window_and_schedule_suspend(&app);
}

#[tauri::command]
pub fn notify_window_ready(app: AppHandle) {
    reveal_cold_window_if_pending(&app);
}
