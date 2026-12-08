use tauri::WebviewWindow;

#[cfg(target_os = "windows")]
pub fn lower_current_thread_io_priority() {
    use windows::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_PRIORITY_BELOW_NORMAL,
    };
    unsafe {
        let h = GetCurrentThread();
        let _ = SetThreadPriority(h, THREAD_PRIORITY_BELOW_NORMAL);
        let _ = SetThreadPriority(h, THREAD_MODE_BACKGROUND_BEGIN);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn lower_current_thread_io_priority() {}

#[cfg(target_os = "windows")]
pub(crate) fn set_webview_memory_low(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
        };
        use windows_core::Interface;

        let controller = wv.controller();
        if let Ok(core) = controller.CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ = core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL(1));
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn set_webview_memory_low(_win: &WebviewWindow) {}

#[cfg(target_os = "windows")]
pub(crate) fn configure_lean_webview_settings(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2Settings3, ICoreWebView2Settings4, ICoreWebView2Settings5,
            ICoreWebView2Settings6, ICoreWebView2Settings8,
        };
        use windows_core::Interface;

        let Ok(core) = wv.controller().CoreWebView2() else {
            return;
        };
        let Ok(settings) = core.Settings() else {
            return;
        };
        let _ = settings.SetIsStatusBarEnabled(false);
        let _ = settings.SetIsZoomControlEnabled(false);
        let _ = settings.SetIsBuiltInErrorPageEnabled(false);
        let _ = settings.SetAreDefaultContextMenusEnabled(false);
        let _ = settings.SetAreDevToolsEnabled(cfg!(debug_assertions));

        if let Ok(s3) = settings.cast::<ICoreWebView2Settings3>() {
            let _ = s3.SetAreBrowserAcceleratorKeysEnabled(false);
        }
        if let Ok(s4) = settings.cast::<ICoreWebView2Settings4>() {
            let _ = s4.SetIsGeneralAutofillEnabled(false);
            let _ = s4.SetIsPasswordAutosaveEnabled(false);
        }
        if let Ok(s5) = settings.cast::<ICoreWebView2Settings5>() {
            let _ = s5.SetIsPinchZoomEnabled(false);
        }
        if let Ok(s6) = settings.cast::<ICoreWebView2Settings6>() {
            let _ = s6.SetIsSwipeNavigationEnabled(false);
        }
        if let Ok(s8) = settings.cast::<ICoreWebView2Settings8>() {
            let _ = s8.SetIsReputationCheckingRequired(false);
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn configure_lean_webview_settings(_win: &WebviewWindow) {}

#[cfg(target_os = "windows")]
pub(crate) fn suspend_webview(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
        use webview2_com::TrySuspendCompletedHandler;
        use windows_core::Interface;

        let controller = wv.controller();
        let _ = controller.SetIsVisible(false);
        if let Ok(core) = controller.CoreWebView2() {
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let handler =
                    TrySuspendCompletedHandler::create(Box::new(|_hr, _suspended| Ok(())));
                let _ = core3.TrySuspend(&handler);
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn suspend_webview(_win: &WebviewWindow) {}

#[cfg(target_os = "windows")]
pub(crate) fn resume_webview_if_suspended(win: &WebviewWindow) {
    let _ = win.with_webview(|wv| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, ICoreWebView2_3, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
        };
        use windows_core::Interface;

        let controller = wv.controller();
        if let Ok(core) = controller.CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let _ = core19.SetMemoryUsageTargetLevel(COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL(0));
            }
            if let Ok(core3) = core.cast::<ICoreWebView2_3>() {
                let _ = core3.Resume();
            }
        }
        let _ = controller.SetIsVisible(true);
    });
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn resume_webview_if_suspended(_win: &WebviewWindow) {}

#[cfg(target_os = "windows")]
fn collect_process_tree_pids(root_pid: u32) -> Vec<u32> {
    use std::collections::{HashMap, HashSet};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let mut result = vec![root_pid];
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return result;
        };
        let mut children_map: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                children_map
                    .entry(entry.th32ParentProcessID)
                    .or_default()
                    .push(entry.th32ProcessID);
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);

        // BFS descendant PIDs (covers msedgewebview2.exe browser, renderer, and GPU child processes)
        let mut queue = vec![root_pid];
        let mut visited = HashSet::new();
        visited.insert(root_pid);
        while let Some(pid) = queue.pop() {
            if let Some(kids) = children_map.get(&pid) {
                for &kid in kids {
                    if visited.insert(kid) {
                        queue.push(kid);
                        result.push(kid);
                    }
                }
            }
        }
    }
    result
}

#[cfg(target_os = "windows")]
fn empty_working_sets(include_root: bool) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::ProcessStatus::EmptyWorkingSet;
    use windows::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, PROCESS_QUERY_INFORMATION, PROCESS_SET_QUOTA,
    };

    let root_pid = std::process::id();
    let pids = collect_process_tree_pids(root_pid);
    unsafe {
        if include_root {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
        for pid in pids {
            if pid == root_pid {
                continue;
            }
            if let Ok(h) = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_SET_QUOTA, false, pid) {
                let _ = EmptyWorkingSet(h);
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn compact_webview_child_working_sets() {
    empty_working_sets(false);
}

#[cfg(not(target_os = "windows"))]
pub fn compact_webview_child_working_sets() {}

#[cfg(target_os = "windows")]
pub fn compact_process_tree_working_sets() {
    empty_working_sets(true);
}

#[cfg(not(target_os = "windows"))]
pub fn compact_process_tree_working_sets() {}
