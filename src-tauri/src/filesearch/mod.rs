pub mod arena;
pub mod query;

use crate::config::{data_dir, FileSearchBackend};
use crate::everything;
use crate::everything::ipc_v14::{EverythingAvailability, EverythingQueryOutcome};
use crate::filesearch::arena::{load_snapshot, save_snapshot, NtfsIndex, VolumeIndex};
use crate::filesearch::query::search_ntfs_index;
use crate::ntfs_service::protocol::DeltaResponse;
use crate::ntfs_service::{
    query_service_state, request_elevated_service_action, start_installed_service_if_possible,
    ServiceClient, ServiceState,
};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub fn ntfs_snapshot_path() -> PathBuf {
    data_dir().join("ntfs_index.bin")
}

#[derive(Debug, Clone, Serialize)]
pub struct NtfsStatusInfo {
    pub service_state: ServiceState,
    pub index_state: String, // "unloaded" | "indexing" | "ready" | "service_not_installed"
    pub total_files: usize,
    pub volumes: Vec<char>,
    pub scanned_so_far: u64,
    pub has_snapshot: bool,
    pub estimated_mb: f64,
    pub last_error: Option<String>,
}

enum EngineSlot {
    Unloaded,
    Indexing,
    Ready(NtfsIndex),
}

pub struct FileSearchManager {
    slot: RwLock<EngineSlot>,
    build_lock: Mutex<()>,
    scanned_so_far: AtomicU64,
    last_sync_at: Mutex<Instant>,
    last_error: RwLock<Option<String>>,
    file_frecency: Mutex<HashMap<String, u32>>,
    shutting_down: AtomicBool,
}

impl FileSearchManager {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            slot: RwLock::new(EngineSlot::Unloaded),
            build_lock: Mutex::new(()),
            scanned_so_far: AtomicU64::new(0),
            last_sync_at: Mutex::new(Instant::now() - Duration::from_secs(60)),
            last_error: RwLock::new(None),
            file_frecency: Mutex::new(HashMap::new()),
            shutting_down: AtomicBool::new(false),
        })
    }

    pub fn record_file_open(&self, full_path: &str) {
        let mut guard = self.file_frecency.lock().unwrap();
        let cnt = guard.entry(full_path.to_lowercase()).or_default();
        *cnt = cnt.saturating_add(1);
    }

    pub fn probe_availability(&self) -> EverythingAvailability {
        {
            let guard = self.slot.read().unwrap();
            match &*guard {
                EngineSlot::Ready(_) => return EverythingAvailability::Ready,
                EngineSlot::Indexing => return EverythingAvailability::Indexing,
                EngineSlot::Unloaded => {}
            }
        }
        match query_service_state() {
            ServiceState::Running => EverythingAvailability::Ready,
            ServiceState::Stopped => {
                // Attempt quick auto-start if installed; otherwise report Ready once pipe answers or NotRunning
                EverythingAvailability::Ready
            }
            ServiceState::NotInstalled => EverythingAvailability::ServiceNotInstalled,
        }
    }

    pub fn status_info(&self) -> NtfsStatusInfo {
        let service_state = query_service_state();
        let has_snapshot = ntfs_snapshot_path().is_file();
        let scanned_so_far = self.scanned_so_far.load(Ordering::Relaxed);
        let last_error = self.last_error.read().unwrap().clone();

        let guard = self.slot.read().unwrap();
        let (index_state, total_files, volumes, estimated_mb) = match &*guard {
            EngineSlot::Ready(idx) => (
                "ready".to_string(),
                idx.total_active,
                idx.volumes.iter().map(|v| v.drive_letter).collect(),
                idx.estimated_bytes() as f64 / (1024.0 * 1024.0),
            ),
            EngineSlot::Indexing => ("indexing".to_string(), 0, Vec::new(), 0.0),
            EngineSlot::Unloaded => (
                if service_state == ServiceState::NotInstalled {
                    "service_not_installed".to_string()
                } else {
                    "unloaded".to_string()
                },
                0,
                Vec::new(),
                0.0,
            ),
        };

        NtfsStatusInfo {
            service_state,
            index_state,
            total_files,
            volumes,
            scanned_so_far,
            has_snapshot,
            estimated_mb,
            last_error,
        }
    }

    /// Idle memory eviction (User selection A2): saves dirty index to snapshot and frees RAM back to ~2 MB.
    pub fn evict_to_disk(&self) {
        let guard_opt = self.build_lock.try_lock();
        if guard_opt.is_err() {
            return;
        }
        let mut slot = self.slot.write().unwrap();
        if let EngineSlot::Ready(ref mut idx) = *slot {
            if (idx.dirty || !ntfs_snapshot_path().is_file())
                && save_snapshot(&ntfs_snapshot_path(), idx).is_ok()
            {
                idx.dirty = false;
            }
            *slot = EngineSlot::Unloaded;
        }
    }

    pub fn shutdown(&self) {
        self.shutting_down.store(true, Ordering::SeqCst);
        self.evict_to_disk();
    }

    pub fn ensure_hydrated_background(self: &Arc<Self>) {
        if matches!(
            *self.slot.read().unwrap(),
            EngineSlot::Ready(_) | EngineSlot::Indexing
        ) {
            return;
        }
        if query_service_state() == ServiceState::NotInstalled {
            return;
        }
        let mgr = self.clone();
        std::thread::spawn(move || {
            let _ = mgr.ensure_ready(false);
        });
    }

    pub fn rebuild_index(&self) -> Result<NtfsStatusInfo, String> {
        let _lock = self.build_lock.lock().unwrap();
        self.build_full_from_service()?;
        Ok(self.status_info())
    }

    pub fn install_service_and_build(self: &Arc<Self>) -> Result<NtfsStatusInfo, String> {
        request_elevated_service_action("--install-service")?;
        if query_service_state() != ServiceState::Running {
            let _ = start_installed_service_if_possible();
        }
        if query_service_state() != ServiceState::Running {
            return Err("索引服务尚未进入运行状态".to_string());
        }
        self.ensure_hydrated_background();
        Ok(self.status_info())
    }

    pub fn uninstall_service_and_clear(&self) -> Result<NtfsStatusInfo, String> {
        request_elevated_service_action("--uninstall-service")?;
        {
            let mut slot = self.slot.write().unwrap();
            *slot = EngineSlot::Unloaded;
        }
        let _ = std::fs::remove_file(ntfs_snapshot_path());
        Ok(self.status_info())
    }

    pub fn ensure_ready(&self, force_sync_deltas: bool) -> EverythingAvailability {
        let is_ready = matches!(*self.slot.read().unwrap(), EngineSlot::Ready(_));
        if is_ready {
            if force_sync_deltas {
                let stale =
                    self.last_sync_at.lock().unwrap().elapsed() > Duration::from_millis(650);
                if stale {
                    self.sync_deltas_best_effort();
                }
            }
            return EverythingAvailability::Ready;
        }

        let _build = self.build_lock.lock().unwrap();
        // Re-check inside lock
        if matches!(*self.slot.read().unwrap(), EngineSlot::Ready(_)) {
            return EverythingAvailability::Ready;
        }

        match query_service_state() {
            ServiceState::NotInstalled => {
                *self.last_error.write().unwrap() = None;
                return EverythingAvailability::ServiceNotInstalled;
            }
            ServiceState::Stopped => {
                if let Err(e) = start_installed_service_if_possible() {
                    *self.last_error.write().unwrap() = Some(e);
                    return EverythingAvailability::NotRunning;
                }
            }
            ServiceState::Running => {}
        }

        // Fast path: load snapshot + apply incremental USN catch-up (~50-120 ms!)
        let snap_path = ntfs_snapshot_path();
        if snap_path.is_file() {
            if let Ok(mut idx) = load_snapshot(&snap_path) {
                match self.catchup_or_rescan_volumes(&mut idx) {
                    Ok(_) => {
                        *self.slot.write().unwrap() = EngineSlot::Ready(idx);
                        *self.last_sync_at.lock().unwrap() = Instant::now();
                        *self.last_error.write().unwrap() = None;
                        return EverythingAvailability::Ready;
                    }
                    Err(e) => {
                        *self.last_error.write().unwrap() = Some(e);
                    }
                }
            }
        }

        // Cold path: stream full NTFS volumes from local service (~1-3s)
        *self.slot.write().unwrap() = EngineSlot::Indexing;
        match self.build_full_from_service() {
            Ok(_) => EverythingAvailability::Ready,
            Err(e) => {
                *self.last_error.write().unwrap() = Some(e);
                *self.slot.write().unwrap() = EngineSlot::Unloaded;
                if query_service_state() == ServiceState::NotInstalled {
                    EverythingAvailability::ServiceNotInstalled
                } else {
                    EverythingAvailability::NotRunning
                }
            }
        }
    }

    fn catchup_or_rescan_volumes(&self, idx: &mut NtfsIndex) -> Result<(), String> {
        let mut client = ServiceClient::connect()?;
        let live_drives = client.list_volumes()?;

        // Remove volumes no longer mounted
        idx.volumes
            .retain(|v| live_drives.contains(&v.drive_letter));

        for drive in live_drives {
            if let Some(pos) = idx.volumes.iter().position(|v| v.drive_letter == drive) {
                let journal_id = idx.volumes[pos].journal_id;
                let start_usn = idx.volumes[pos].next_usn;
                match client.read_delta(drive, journal_id, start_usn)? {
                    DeltaResponse::Ok { next_usn, records } => {
                        if !records.is_empty() {
                            idx.volumes[pos].apply_deltas(next_usn, records);
                            idx.dirty = true;
                        } else {
                            idx.volumes[pos].next_usn = next_usn;
                        }
                    }
                    DeltaResponse::JournalInvalidated => {
                        let new_vol =
                            stream_build_volume(&mut client, drive, &self.scanned_so_far)?;
                        idx.volumes[pos] = new_vol;
                        idx.dirty = true;
                    }
                }
            } else {
                let new_vol = stream_build_volume(&mut client, drive, &self.scanned_so_far)?;
                idx.volumes.push(new_vol);
                idx.dirty = true;
            }
        }
        idx.recompute_total_active();
        Ok(())
    }

    fn build_full_from_service(&self) -> Result<(), String> {
        self.scanned_so_far.store(0, Ordering::Relaxed);
        *self.slot.write().unwrap() = EngineSlot::Indexing;

        let mut client = ServiceClient::connect()?;
        let drives = client.list_volumes()?;
        let mut volumes = Vec::with_capacity(drives.len());

        for drive in drives {
            if self.shutting_down.load(Ordering::SeqCst) {
                return Err("正在退出".to_string());
            }
            volumes.push(stream_build_volume(
                &mut client,
                drive,
                &self.scanned_so_far,
            )?);
        }

        let built_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut idx = NtfsIndex {
            volumes,
            total_active: 0,
            dirty: true,
            built_epoch_ms: built_ms,
        };
        idx.recompute_total_active();

        if save_snapshot(&ntfs_snapshot_path(), &idx).is_ok() {
            idx.dirty = false;
        }

        *self.slot.write().unwrap() = EngineSlot::Ready(idx);
        *self.last_sync_at.lock().unwrap() = Instant::now();
        *self.last_error.write().unwrap() = None;
        Ok(())
    }

    fn sync_deltas_best_effort(&self) {
        if self.build_lock.try_lock().is_err() {
            return;
        }
        let Ok(mut client) = ServiceClient::connect() else {
            return;
        };
        let mut guard = self.slot.write().unwrap();
        let EngineSlot::Ready(ref mut idx) = *guard else {
            return;
        };
        let mut changed = false;
        for vol in &mut idx.volumes {
            if let Ok(DeltaResponse::Ok { next_usn, records }) =
                client.read_delta(vol.drive_letter, vol.journal_id, vol.next_usn)
            {
                if !records.is_empty() {
                    vol.apply_deltas(next_usn, records);
                    changed = true;
                } else {
                    vol.next_usn = next_usn;
                }
            }
        }
        if changed {
            idx.recompute_total_active();
            idx.dirty = true;
        }
        *self.last_sync_at.lock().unwrap() = Instant::now();
    }

    pub fn search(
        &self,
        query: &str,
        max_results: u32,
        gen_id: u64,
        backend: FileSearchBackend,
        demote_noise: bool,
        enable_pinyin: bool,
    ) -> Option<EverythingQueryOutcome> {
        if backend == FileSearchBackend::Everything {
            return everything::search_files(query, max_results, gen_id);
        }

        let trimmed = query.trim();
        let avail = self.ensure_ready(true);
        if avail != EverythingAvailability::Ready {
            return Some(EverythingQueryOutcome {
                status: avail,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: 0,
                instance_kind: "Miru NTFS".into(),
                error_detail: self.last_error.read().unwrap().clone(),
            });
        }
        if trimmed.is_empty() {
            return Some(EverythingQueryOutcome {
                status: EverythingAvailability::Ready,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: 0,
                instance_kind: "Miru NTFS".into(),
                error_detail: None,
            });
        }

        let frec = self.file_frecency.lock().unwrap().clone();
        let guard = self.slot.read().unwrap();
        let EngineSlot::Ready(ref idx) = *guard else {
            return None;
        };
        search_ntfs_index(
            idx,
            trimmed,
            max_results,
            gen_id,
            demote_noise,
            enable_pinyin,
            &frec,
        )
    }
}

fn stream_build_volume(
    client: &mut ServiceClient,
    drive: char,
    counter: &AtomicU64,
) -> Result<VolumeIndex, String> {
    let mut records = Vec::with_capacity(65_536);
    let hdr = client.enum_volume(drive, |mut batch| {
        counter.fetch_add(batch.len() as u64, Ordering::Relaxed);
        records.append(&mut batch);
    })?;
    Ok(VolumeIndex::build_from_raw(
        hdr.drive,
        hdr.journal_id,
        hdr.next_usn,
        hdr.root_frn,
        records,
    ))
}

pub fn run_ntfs_benchmark(output_path: Option<&str>) -> i32 {
    use crate::ntfs_service::protocol::RawRecord;
    use std::fmt::Write as FmtWrite;

    let mut rep = String::new();
    let _ = writeln!(rep, "=== Miru Built-in NTFS Benchmark ===");

    let svc_state = query_service_state();
    let _ = writeln!(rep, "Service state (non-intrusive): {:?}", svc_state);
    let _ = writeln!(rep, "Snapshot exists: {}", ntfs_snapshot_path().is_file());

    // Build realistic 500,000-entry synthetic NTFS volume across 50 folders + CJK & noise dirs
    let t_gen = Instant::now();
    let mut raw = Vec::with_capacity(500_005);
    raw.push(RawRecord {
        frn: 10,
        parent_frn: 5,
        attrs: 0x10,
        name: "Desktop".into(),
    });
    raw.push(RawRecord {
        frn: 11,
        parent_frn: 5,
        attrs: 0x10,
        name: "WinSxS".into(),
    });
    for d in 100..150u64 {
        raw.push(RawRecord {
            frn: d,
            parent_frn: if d < 120 { 10 } else { 11 },
            attrs: 0x10,
            name: format!("proj_folder_{d}"),
        });
    }
    raw.push(RawRecord {
        frn: 200,
        parent_frn: 100,
        attrs: 0x20,
        name: "挑战杯2026策划书.docx".into(),
    });
    for i in 1000..501_000u64 {
        let p = 100 + (i % 50);
        let name = if i % 25 == 0 {
            format!("工作汇报_文档_{i}.pdf")
        } else if i % 10 == 0 {
            format!("report_analysis_{i}.md")
        } else {
            format!("asset_module_chunk_{i}.dat")
        };
        raw.push(RawRecord {
            frn: i,
            parent_frn: p,
            attrs: 0x20,
            name,
        });
    }
    let gen_ms = t_gen.elapsed().as_millis();

    let t_build = Instant::now();
    let vol = VolumeIndex::build_from_raw('D', 888, 999_999, 5, raw);
    let build_ms = t_build.elapsed().as_millis();
    let active = vol.active_count();
    let mem_mb = vol.estimated_bytes() as f64 / (1024.0 * 1024.0);
    let idx = NtfsIndex {
        volumes: vec![vol],
        total_active: active,
        dirty: false,
        built_epoch_ms: 0,
    };
    let _ = writeln!(
        rep,
        "Synthetic 500k build: prep={}ms, build={}ms, active={}, arena_ram={:.2} MB",
        gen_ms, build_ms, idx.total_active, mem_mb
    );

    let tmp_snap = std::env::temp_dir().join("miru_bench_500k.bin");
    let t_save = Instant::now();
    let save_ok = save_snapshot(&tmp_snap, &idx).is_ok();
    let save_ms = t_save.elapsed().as_millis();
    let snap_mb = std::fs::metadata(&tmp_snap)
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0);

    let t_load = Instant::now();
    let loaded = load_snapshot(&tmp_snap).expect("load bench snapshot");
    let load_ms = t_load.elapsed().as_millis();
    let _ = std::fs::remove_file(&tmp_snap);
    let _ = writeln!(
        rep,
        "Snapshot 500k: save_ok={}, save={}ms ({:.2} MB), cold_load={}ms",
        save_ok, save_ms, snap_mb, load_ms
    );

    let frec = HashMap::new();
    for q in [
        "tzb",
        "*.pdf !WinSxS",
        "report_analysis_42",
        "ext:docx | tzb",
    ] {
        let gen = everything::next_generation();
        let t_q = Instant::now();
        let out = search_ntfs_index(&loaded, q, 20, gen, true, true, &frec).unwrap();
        let q_us = t_q.elapsed().as_micros();
        let first = out
            .items
            .first()
            .map(|i| i.full_path.as_str())
            .unwrap_or("");
        let _ = writeln!(
            rep,
            "Query '{q}' ({} us / {} ms) -> total_hits={}, returned={}, top='{first}'",
            q_us,
            out.elapsed_ms,
            out.total_items,
            out.items.len()
        );
    }

    print!("{rep}");
    if let Some(p) = output_path {
        let _ = std::fs::write(p, &rep);
    }
    0
}
