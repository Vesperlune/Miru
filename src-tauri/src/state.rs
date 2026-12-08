use crate::apps::watcher::DirWatcherHandle;
use crate::apps::{load_index_snapshot, save_index_snapshot, scan_all_apps, AppEntry};
use crate::config::{icons_dir, AppConfig, FileSearchBackend};
use crate::everything::discover_everything_exe;
use crate::everything::ipc_v14::{win_ipc, EverythingAvailability};
use crate::filesearch::FileSearchManager;
use crate::hotkey::{HotkeyController, HotkeyStatus};
use crate::lifecycle::LifecycleState;
use crate::search::frecency::FrecencyStore;
use crate::search::ranker::{AppRanker, AppSearchResult};
use serde::Serialize;
use std::collections::HashMap;
use std::fs;
use std::sync::{Arc, Mutex, RwLock};
use tauri::{AppHandle, Manager};

const ICON_CACHE_MAX: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct BackdropMeta {
    pub ver: u64,
    pub mon_phys_x: i32,
    pub mon_phys_y: i32,
    pub mon_phys_w: i32,
    pub mon_phys_h: i32,
    pub mon_logical_w: f64,
    pub mon_logical_h: f64,
    pub scale: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

impl BackdropMeta {
    pub fn to_payload(&self) -> BackdropPayload {
        BackdropPayload {
            ver: self.ver,
            offset_x: self.offset_x,
            offset_y: self.offset_y,
            mon_w: self.mon_logical_w,
            mon_h: self.mon_logical_h,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BackdropPayload {
    pub ver: u64,
    pub offset_x: f64,
    pub offset_y: f64,
    pub mon_w: f64,
    pub mon_h: f64,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BackdropOffsetPayload {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BootstrapInfo {
    pub config: AppConfig,
    pub hotkey_status: HotkeyStatus,
    pub everything_status: EverythingAvailability,
    pub everything_exe_path: Option<String>,
    pub recent_apps: Vec<AppSearchResult>,
    pub total_apps: usize,
    pub backdrop: BackdropPayload,
    pub open_settings: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ShownPayload {
    pub backdrop: BackdropPayload,
    pub recent_apps: Vec<AppSearchResult>,
    pub total_apps: usize,
}

/// Shared application state managed by Tauri across IPC commands, hotkeys, and background workers.
pub struct AppState {
    pub config: RwLock<AppConfig>,
    pub apps: Arc<RwLock<Vec<AppEntry>>>,
    pub frecency: Mutex<FrecencyStore>,
    pub ranker: Mutex<AppRanker>,
    pub file_search: Arc<FileSearchManager>,
    pub hotkey_ctrl: Arc<HotkeyController>,
    pub hotkey_status: RwLock<HotkeyStatus>,
    pub lifecycle: Arc<LifecycleState>,
    pub watcher: Mutex<Option<DirWatcherHandle>>,
    pub backdrop: RwLock<(BackdropMeta, Vec<u8>)>,
    pub everything_exe_cache: RwLock<Option<Option<String>>>,
    pub icon_cache: RwLock<HashMap<String, Vec<u8>>>,
}

impl AppState {
    pub fn new(
        cfg: AppConfig,
        initial_apps: Vec<AppEntry>,
        frecency: FrecencyStore,
        hotkey_ctrl: Arc<HotkeyController>,
        hotkey_status: HotkeyStatus,
        lifecycle: Arc<LifecycleState>,
    ) -> Self {
        Self {
            config: RwLock::new(cfg),
            apps: Arc::new(RwLock::new(initial_apps)),
            frecency: Mutex::new(frecency),
            ranker: Mutex::new(AppRanker::new()),
            file_search: FileSearchManager::new(),
            hotkey_ctrl,
            hotkey_status: RwLock::new(hotkey_status),
            lifecycle,
            watcher: Mutex::new(None),
            backdrop: RwLock::new((BackdropMeta::default(), Vec::new())),
            everything_exe_cache: RwLock::new(None),
            icon_cache: RwLock::new(HashMap::new()),
        }
    }

    pub fn cached_everything_exe(&self, configured: Option<&str>) -> Option<String> {
        if let Some(cached) = self.everything_exe_cache.read().unwrap().as_ref() {
            return cached.clone();
        }
        let resolved = discover_everything_exe(configured).map(|p| p.to_string_lossy().to_string());
        *self.everything_exe_cache.write().unwrap() = Some(resolved.clone());
        resolved
    }

    pub fn invalidate_everything_exe_cache(&self) {
        *self.everything_exe_cache.write().unwrap() = None;
    }

    pub fn get_or_load_icon(&self, raw_path: &str) -> Option<Vec<u8>> {
        if let Some(bytes) = self.icon_cache.read().unwrap().get(raw_path) {
            return Some(bytes.clone());
        }
        let bytes = fs::read(icons_dir().join(raw_path)).ok()?;
        self.insert_icon_cache(raw_path, bytes.clone());
        Some(bytes)
    }

    fn insert_icon_cache(&self, key: &str, bytes: Vec<u8>) {
        let mut cache = self.icon_cache.write().unwrap();
        if cache.len() >= ICON_CACHE_MAX && !cache.contains_key(key) {
            if let Some(evict_key) = cache.keys().next().cloned() {
                cache.remove(&evict_key);
            }
        }
        cache.insert(key.to_string(), bytes);
    }

    pub fn warm_recent_icons(&self) {
        let keys: Vec<String> = {
            let cfg = self.config.read().unwrap();
            if !cfg.show_recent_apps {
                return;
            }
            let (recent, _) = self.collect_recent_apps(&cfg);
            recent
                .into_iter()
                .filter(|a| !a.icon_key.is_empty())
                .map(|a| a.icon_key)
                .collect()
        };
        let dir = icons_dir();
        for key in keys {
            let filename = format!("{key}.png");
            if self.icon_cache.read().unwrap().contains_key(&filename) {
                continue;
            }
            if let Ok(bytes) = fs::read(dir.join(&filename)) {
                self.insert_icon_cache(&filename, bytes);
            }
        }
    }

    pub fn clear_icon_cache(&self) {
        let mut cache = self.icon_cache.write().unwrap();
        cache.clear();
        cache.shrink_to_fit();
    }

    pub fn probe_file_search_status(&self) -> (EverythingAvailability, Option<String>) {
        let cfg = self.config.read().unwrap().clone();
        match cfg.file_search_backend {
            FileSearchBackend::Builtin => (
                self.file_search.probe_availability(),
                self.cached_everything_exe(cfg.everything_path.as_deref()),
            ),
            FileSearchBackend::Everything => (
                win_ipc::probe_running(),
                self.cached_everything_exe(cfg.everything_path.as_deref()),
            ),
        }
    }

    fn collect_recent_apps(&self, cfg: &AppConfig) -> (Vec<AppSearchResult>, usize) {
        let apps_guard = self.apps.read().unwrap();
        let total_apps = apps_guard.len();
        let recent_apps = if cfg.show_recent_apps {
            let frec = self.frecency.lock().unwrap();
            let ranker = self.ranker.lock().unwrap();
            ranker.recent_apps(&apps_guard, &frec, 7)
        } else {
            Vec::new()
        };
        (recent_apps, total_apps)
    }

    pub fn snapshot_bootstrap_info(&self, open_settings: bool) -> BootstrapInfo {
        let (everything_status, everything_exe_path) = self.probe_file_search_status();
        let cfg = self.config.read().unwrap().clone();
        let hotkey_status = self.hotkey_status.read().unwrap().clone();
        let (recent_apps, total_apps) = self.collect_recent_apps(&cfg);
        let backdrop = self.backdrop_payload();

        BootstrapInfo {
            config: cfg,
            hotkey_status,
            everything_status,
            everything_exe_path,
            recent_apps,
            total_apps,
            backdrop,
            open_settings,
        }
    }

    pub fn snapshot_shown_payload(&self) -> ShownPayload {
        let cfg = self.config.read().unwrap().clone();
        let (recent_apps, total_apps) = self.collect_recent_apps(&cfg);
        ShownPayload {
            backdrop: self.backdrop_payload(),
            recent_apps,
            total_apps,
        }
    }

    pub fn refresh_apps_index(&self) -> Result<usize, String> {
        let custom_dirs = self.config.read().unwrap().custom_scan_dirs.clone();
        let entries = scan_all_apps(&icons_dir(), &custom_dirs);
        let count = entries.len();
        *self.apps.write().unwrap() = entries.clone();
        save_index_snapshot(&entries)?;
        self.clear_icon_cache();
        self.warm_recent_icons();
        Ok(count)
    }

    pub fn has_apps_snapshot() -> Option<Vec<AppEntry>> {
        load_index_snapshot()
    }

    pub fn backdrop_payload(&self) -> BackdropPayload {
        self.backdrop.read().unwrap().0.to_payload()
    }

    pub fn backdrop_png(&self) -> Vec<u8> {
        self.backdrop.read().unwrap().1.clone()
    }
}

/// Refreshes the in-memory and on-disk application index from Tauri's managed state.
pub fn refresh_apps_index(app: &AppHandle) -> Result<usize, String> {
    app.state::<AppState>().refresh_apps_index()
}
