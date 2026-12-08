use crate::apps::{load_index_snapshot, save_index_snapshot, scan_all_apps};
use crate::config::{icons_dir, load_config};
use crate::everything;
use crate::everything::ipc_v14::EverythingAvailability;
use crate::everything::probe_status;
use crate::search::frecency::FrecencyStore;
use crate::search::ranker::AppRanker;
use std::fs;
use std::time::Instant;

/// Runs headless end-to-end verification of app discovery, icon cache, snapshot load, and search latency.
pub fn run_self_test(output_path: Option<&str>) -> i32 {
    use std::fmt::Write;
    let mut rep = String::new();
    let _ = writeln!(rep, "=== Miru Self-Test ===");
    let cfg = load_config();

    let t0 = Instant::now();
    let entries = scan_all_apps(&icons_dir(), &cfg.custom_scan_dirs);
    let scan_ms = t0.elapsed().as_millis();
    let _ = writeln!(
        rep,
        "Scanned {} unique apps in {} ms",
        entries.len(),
        scan_ms
    );

    let mut by_source = std::collections::BTreeMap::<String, usize>::new();
    for e in &entries {
        *by_source.entry(format!("{:?}", e.source)).or_default() += 1;
    }
    let _ = writeln!(rep, "Source breakdown: {:?}", by_source);

    let mut png_count = 0usize;
    let mut png_bytes = 0u64;
    if let Ok(rd) = fs::read_dir(icons_dir()) {
        for f in rd.flatten() {
            let p = f.path();
            if p.extension().map(|e| e == "png").unwrap_or(false) {
                png_count += 1;
                png_bytes += f.metadata().map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    let _ = writeln!(
        rep,
        "Cached PNG icons: {} files ({:.2} KB)",
        png_count,
        png_bytes as f64 / 1024.0
    );

    let save_res = save_index_snapshot(&entries);
    let _ = writeln!(rep, "Snapshot saved: {:?}", save_res.is_ok());

    let t_snap = Instant::now();
    let snap = load_index_snapshot().unwrap_or_default();
    let _ = writeln!(
        rep,
        "Snapshot cold load ({} apps): {} us",
        snap.len(),
        t_snap.elapsed().as_micros()
    );

    let mut ranker = AppRanker::new();
    let frec = FrecencyStore::load();

    for q in [
        "wx",
        "weix",
        "微信",
        "vsc",
        "everything",
        "jsq",
        "sz",
        "notepad",
    ] {
        let resp = ranker.search(&entries, &frec, q, 6);
        let top_names: Vec<String> = resp
            .items
            .iter()
            .map(|i| format!("{} [{}]", i.name, i.subtitle))
            .collect();
        let _ = writeln!(
            rep,
            "Query '{q}' ({} us) -> {} hits: {:?}",
            resp.elapsed_us,
            resp.items.len(),
            top_names
        );
    }

    let wx_count = entries.iter().filter(|e| e.name == "微信").count();
    let uninstall_wx = entries
        .iter()
        .filter(|e| e.name.contains("卸载微信"))
        .count();
    let _ = writeln!(
        rep,
        "Deduplication check -> '微信' count={wx_count}, '卸载微信' count={uninstall_wx}"
    );

    let (ev_status, ev_exe) = probe_status(cfg.everything_path.as_deref());
    let _ = writeln!(
        rep,
        "Everything probe: status={ev_status:?}, exe={ev_exe:?}"
    );
    if ev_status == EverythingAvailability::Ready {
        let out = everything::ipc_v14::win_ipc::query_sync("*.md", 5, 1);
        let _ = writeln!(
            rep,
            "Everything live IPC '*.md': status={:?}, total={}, returned={}, elapsed={}ms, err={:?}",
            out.status,
            out.total_items,
            out.items.len(),
            out.elapsed_ms,
            out.error_detail
        );
        for item in &out.items {
            let _ = writeln!(
                rep,
                "  - {} | {} ({:?} bytes)",
                item.name, item.path, item.size
            );
        }
    }

    print!("{rep}");
    if let Some(p) = output_path {
        let _ = fs::write(p, &rep);
    }
    0
}

#[cfg(target_os = "windows")]
fn primary_monitor_physical_size() -> (i32, i32) {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN};
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

#[cfg(not(target_os = "windows"))]
fn primary_monitor_physical_size() -> (i32, i32) {
    (1920, 1080)
}

/// Benchmarks cold-start config, frecency, index snapshot, COM autostart query, and backdrop capture.
pub fn run_startup_benchmark(output_path: Option<&str>) -> i32 {
    use crate::apps::load_index_snapshot;
    use crate::autostart::query_autostart_mode;
    use crate::everything::discover_everything_exe;
    use crate::hotkey::{HotkeyController, HotkeyStatus};
    use crate::lifecycle::backdrop::capture_backdrop_png;
    use crate::lifecycle::{
        build_cold_start_init_script, compute_initial_window_height, LifecycleState,
    };
    use crate::state::AppState;
    use std::fmt::Write;
    use std::sync::Arc;

    let mut rep = String::new();
    let _ = writeln!(rep, "=== Miru Startup & Backdrop Benchmark ===");

    let t_cfg = Instant::now();
    let cfg = load_config();
    let _ = writeln!(rep, "load_config: {} us", t_cfg.elapsed().as_micros());

    let t_frec = Instant::now();
    let frec = FrecencyStore::load();
    let _ = writeln!(
        rep,
        "frecency_load ({} apps, {} affinities): {} us",
        frec.apps.len(),
        frec.query_affinity.len(),
        t_frec.elapsed().as_micros()
    );

    let t_snap = Instant::now();
    let snap = load_index_snapshot().unwrap_or_default();
    let _ = writeln!(
        rep,
        "index_snapshot_load ({} apps): {} us",
        snap.len(),
        t_snap.elapsed().as_micros()
    );

    let t_auto = Instant::now();
    let mode = query_autostart_mode();
    let _ = writeln!(
        rep,
        "query_autostart_mode ({:?}): {} us",
        mode,
        t_auto.elapsed().as_micros()
    );

    let t_ev_uncached = Instant::now();
    let ev_uncached = discover_everything_exe(cfg.everything_path.as_deref());
    let ev_uncached_us = t_ev_uncached.elapsed().as_micros();

    let state = AppState::new(
        cfg.clone(),
        snap,
        frec,
        HotkeyController::noop(),
        HotkeyStatus {
            hotkey: cfg.hotkey.clone(),
            active: false,
            error: None,
        },
        Arc::new(LifecycleState::new()),
    );

    let t_ev_prime = Instant::now();
    let _ = state.cached_everything_exe(cfg.everything_path.as_deref());
    let ev_prime_us = t_ev_prime.elapsed().as_micros();
    let t_ev_cached = Instant::now();
    let _ = state.cached_everything_exe(cfg.everything_path.as_deref());
    let ev_cached_us = t_ev_cached.elapsed().as_micros();
    let _ = writeln!(
        rep,
        "discover_everything_exe: uncached={} us (found={}), cache_prime={} us, cached={} us",
        ev_uncached_us,
        ev_uncached.is_some(),
        ev_prime_us,
        ev_cached_us
    );

    let t_script = Instant::now();
    let bootstrap = state.snapshot_bootstrap_info(false);
    let initial_h =
        compute_initial_window_height(&bootstrap.config, bootstrap.recent_apps.len(), false);
    let init_script = build_cold_start_init_script(&bootstrap, initial_h);
    let _ = writeln!(
        rep,
        "cold_init_script: {} us (height={initial_h}, script_bytes={}, recent_apps={})",
        t_script.elapsed().as_micros(),
        init_script.len(),
        bootstrap.recent_apps.len()
    );

    let icon_files: Vec<String> = bootstrap
        .recent_apps
        .iter()
        .filter(|a| !a.icon_key.is_empty())
        .take(7)
        .map(|a| format!("{}.png", a.icon_key))
        .collect();
    state.clear_icon_cache();
    let t_icon_cold = Instant::now();
    let mut icon_bytes = 0usize;
    let mut loaded_icons = 0usize;
    for f in &icon_files {
        if let Some(bytes) = state.get_or_load_icon(f) {
            icon_bytes += bytes.len();
            loaded_icons += 1;
        }
    }
    let icon_cold_us = t_icon_cold.elapsed().as_micros();

    let t_icon_warm = Instant::now();
    let mut warm_hits = 0usize;
    for f in &icon_files {
        if state.get_or_load_icon(f).is_some() {
            warm_hits += 1;
        }
    }
    let icon_warm_us = t_icon_warm.elapsed().as_micros();
    let _ = writeln!(
        rep,
        "recent_icons_fetch ({}/{} icons, {:.1} KB): disk_cold={} us, ram_cached={} us (hits={})",
        loaded_icons,
        icon_files.len(),
        icon_bytes as f64 / 1024.0,
        icon_cold_us,
        icon_warm_us,
        warm_hits
    );

    let (mon_w, mon_h) = primary_monitor_physical_size();
    let mut times_us = Vec::with_capacity(3);
    let mut last_png_len = 0usize;
    let mut non_zero_rgb_samples = 0usize;
    for _ in 0..3 {
        let tb = Instant::now();
        if let Some(png) = capture_backdrop_png(0, 0, mon_w, mon_h) {
            last_png_len = png.len();
            times_us.push(tb.elapsed().as_micros());
            if let Ok(decoded) = image::load_from_memory(&png) {
                let rgb = decoded.to_rgb8();
                non_zero_rgb_samples = rgb
                    .pixels()
                    .step_by(37)
                    .filter(|p| p[0] > 0 || p[1] > 0 || p[2] > 0)
                    .count();
            }
        }
    }
    let avg_ms = if times_us.is_empty() {
        0.0
    } else {
        (times_us.iter().sum::<u128>() as f64 / times_us.len() as f64) / 1000.0
    };
    let min_ms = times_us
        .iter()
        .copied()
        .min()
        .map(|v| v as f64 / 1000.0)
        .unwrap_or(0.0);
    let _ = writeln!(
        rep,
        "capture_backdrop_png ({}x{} -> quarter-res): runs_us={:?}, min={:.2}ms, avg={:.2}ms, png_bytes={} ({:.1} KB), non_black_samples={}",
        mon_w,
        mon_h,
        times_us,
        min_ms,
        avg_ms,
        last_png_len,
        last_png_len as f64 / 1024.0,
        non_zero_rgb_samples
    );

    print!("{rep}");
    if let Some(p) = output_path {
        let _ = fs::write(p, &rep);
    }
    0
}
