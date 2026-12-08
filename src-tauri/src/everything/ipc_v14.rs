use serde::Serialize;

pub const EVERYTHING_IPC_COPYDATA_QUERY2W: usize = 18;
pub const EVERYTHING_IPC_FOLDER: u32 = 0x0000_0001;

pub const REQ_FILE_NAME: u32 = 0x0000_0001;
pub const REQ_PATH: u32 = 0x0000_0002;
pub const REQ_FULL_PATH_AND_FILE_NAME: u32 = 0x0000_0004;
pub const REQ_EXTENSION: u32 = 0x0000_0008;
pub const REQ_SIZE: u32 = 0x0000_0010;
pub const REQ_DATE_CREATED: u32 = 0x0000_0020;
pub const REQ_DATE_MODIFIED: u32 = 0x0000_0040;
pub const REQ_DATE_ACCESSED: u32 = 0x0000_0080;
pub const REQ_ATTRIBUTES: u32 = 0x0000_0100;
pub const REQ_FILE_LIST_FILE_NAME: u32 = 0x0000_0200;
pub const REQ_RUN_COUNT: u32 = 0x0000_0400;
pub const REQ_DATE_RUN: u32 = 0x0000_0800;
pub const REQ_DATE_RECENTLY_CHANGED: u32 = 0x0000_1000;
pub const REQ_HIGHLIGHTED_FILE_NAME: u32 = 0x0000_2000;
pub const REQ_HIGHLIGHTED_PATH: u32 = 0x0000_4000;
pub const REQ_HIGHLIGHTED_FULL_PATH_AND_FILE_NAME: u32 = 0x0000_8000;

pub const SORT_NAME_ASCENDING: u32 = 1;
pub const SORT_RUN_COUNT_DESCENDING: u32 = 20;

#[derive(Debug, Clone, Serialize)]
pub struct FileSearchItem {
    pub name: String,
    pub path: String,
    pub full_path: String,
    pub ext: String,
    pub size: Option<u64>,
    pub modified_ms: Option<i64>,
    pub is_dir: bool,
    pub icon_key: String,
    #[serde(default)]
    pub match_ranges: Vec<(usize, usize)>,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EverythingAvailability {
    Ready,
    NotRunning,
    PermissionDenied,
    ServiceNotInstalled,
    Indexing,
}

#[derive(Debug, Clone, Serialize)]
pub struct EverythingQueryOutcome {
    pub status: EverythingAvailability,
    pub total_items: u32,
    pub items: Vec<FileSearchItem>,
    pub elapsed_ms: u64,
    pub instance_kind: String,
    pub error_detail: Option<String>,
}

pub struct Query2Params<'a> {
    pub reply_hwnd: u32,
    pub reply_msg: u32,
    pub search_flags: u32,
    pub offset: u32,
    pub max_results: u32,
    pub request_flags: u32,
    pub sort_type: u32,
    pub query: &'a str,
}

pub fn build_query2_payload(params: &Query2Params<'_>) -> Vec<u8> {
    let utf16_len = params.query.encode_utf16().count();
    let mut buf = Vec::with_capacity(28 + (utf16_len + 1) * 2);
    buf.extend_from_slice(&params.reply_hwnd.to_le_bytes());
    buf.extend_from_slice(&params.reply_msg.to_le_bytes());
    buf.extend_from_slice(&params.search_flags.to_le_bytes());
    buf.extend_from_slice(&params.offset.to_le_bytes());
    buf.extend_from_slice(&params.max_results.to_le_bytes());
    buf.extend_from_slice(&params.request_flags.to_le_bytes());
    buf.extend_from_slice(&params.sort_type.to_le_bytes());
    for unit in params.query.encode_utf16() {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

#[inline]
fn read_u32_le(data: &[u8], offset: usize) -> Option<u32> {
    let slice = data.get(offset..offset + 4)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

#[inline]
fn read_u64_le(data: &[u8], offset: usize) -> Option<u64> {
    let slice = data.get(offset..offset + 8)?;
    Some(u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ]))
}

fn filetime_to_unix_ms(ft: u64) -> Option<i64> {
    // 0 or u64::MAX in Everything means unknown/unset timestamp
    if ft == 0 || ft == u64::MAX {
        return None;
    }
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ft < EPOCH_DIFF_100NS {
        return None;
    }
    let ms = (ft - EPOCH_DIFF_100NS) / 10_000;
    i64::try_from(ms).ok()
}

/// Strictly parses `EVERYTHING_IPC_LIST2` binary response payload from `WM_COPYDATA`.
pub fn parse_list2_bytes(data: &[u8]) -> Result<(u32, Vec<FileSearchItem>), String> {
    if data.len() < 20 {
        return Err("Everything LIST2 响应头长度不足 20 字节".into());
    }
    let totitems = read_u32_le(data, 0).unwrap();
    let numitems = read_u32_le(data, 4).unwrap() as usize;
    let _offset = read_u32_le(data, 8).unwrap();
    let request_flags = read_u32_le(data, 12).unwrap();
    let _sort_type = read_u32_le(data, 16).unwrap();

    let items_header_end = 20usize
        .checked_add(numitems.saturating_mul(8))
        .ok_or_else(|| "Everything ITEM2 数量溢出".to_string())?;
    if items_header_end > data.len() {
        return Err("Everything ITEM2 头越界".into());
    }

    let mut out = Vec::with_capacity(numitems.min(256));
    const ORDERED_FLAGS: &[u32] = &[
        REQ_FILE_NAME,
        REQ_PATH,
        REQ_FULL_PATH_AND_FILE_NAME,
        REQ_EXTENSION,
        REQ_SIZE,
        REQ_DATE_CREATED,
        REQ_DATE_MODIFIED,
        REQ_DATE_ACCESSED,
        REQ_ATTRIBUTES,
        REQ_FILE_LIST_FILE_NAME,
        REQ_RUN_COUNT,
        REQ_DATE_RUN,
        REQ_DATE_RECENTLY_CHANGED,
        REQ_HIGHLIGHTED_FILE_NAME,
        REQ_HIGHLIGHTED_PATH,
        REQ_HIGHLIGHTED_FULL_PATH_AND_FILE_NAME,
    ];

    for i in 0..numitems {
        let item_base = 20 + i * 8;
        let flags = read_u32_le(data, item_base).unwrap();
        let data_offset = read_u32_le(data, item_base + 4).unwrap() as usize;
        if data_offset >= data.len() {
            continue;
        }

        let mut cursor = data_offset;
        let mut name = String::new();
        let mut path = String::new();
        let mut full_from_flag = String::new();
        let mut size: Option<u64> = None;
        let mut modified_ms: Option<i64> = None;
        let mut attributes: u32 = 0;

        for &flag in ORDERED_FLAGS {
            if (request_flags & flag) == 0 {
                continue;
            }
            match flag {
                REQ_FILE_NAME
                | REQ_PATH
                | REQ_FULL_PATH_AND_FILE_NAME
                | REQ_EXTENSION
                | REQ_FILE_LIST_FILE_NAME
                | REQ_HIGHLIGHTED_FILE_NAME
                | REQ_HIGHLIGHTED_PATH
                | REQ_HIGHLIGHTED_FULL_PATH_AND_FILE_NAME => {
                    let Some(char_len) = read_u32_le(data, cursor) else {
                        break;
                    };
                    cursor += 4;
                    let len = char_len as usize;
                    let byte_len = len.saturating_mul(2);
                    let Some(str_bytes) = data.get(cursor..cursor + byte_len) else {
                        break;
                    };
                    // Everything stores len UTF-16 code units + 1 null terminator
                    cursor += (len + 1).saturating_mul(2);
                    if matches!(flag, REQ_FILE_NAME | REQ_PATH | REQ_FULL_PATH_AND_FILE_NAME) {
                        let mut units = Vec::with_capacity(len);
                        for chunk in str_bytes.as_chunks::<2>().0 {
                            units.push(u16::from_le_bytes([chunk[0], chunk[1]]));
                        }
                        let decoded = String::from_utf16_lossy(&units);
                        match flag {
                            REQ_FILE_NAME => name = decoded,
                            REQ_PATH => path = decoded,
                            REQ_FULL_PATH_AND_FILE_NAME => full_from_flag = decoded,
                            _ => {}
                        }
                    }
                }
                REQ_SIZE => {
                    let Some(v) = read_u64_le(data, cursor) else {
                        break;
                    };
                    cursor += 8;
                    if v != u64::MAX {
                        size = Some(v);
                    }
                }
                REQ_DATE_CREATED
                | REQ_DATE_MODIFIED
                | REQ_DATE_ACCESSED
                | REQ_DATE_RUN
                | REQ_DATE_RECENTLY_CHANGED => {
                    let Some(v) = read_u64_le(data, cursor) else {
                        break;
                    };
                    cursor += 8;
                    if flag == REQ_DATE_MODIFIED {
                        modified_ms = filetime_to_unix_ms(v);
                    }
                }
                REQ_ATTRIBUTES | REQ_RUN_COUNT => {
                    let Some(v) = read_u32_le(data, cursor) else {
                        break;
                    };
                    cursor += 4;
                    if flag == REQ_ATTRIBUTES {
                        attributes = v;
                    }
                }
                _ => {}
            }
        }

        let is_dir = (flags & EVERYTHING_IPC_FOLDER) != 0 || (attributes & 0x10) != 0;
        let full_path = if !full_from_flag.is_empty() {
            full_from_flag
        } else if path.is_empty() {
            name.clone()
        } else if path.ends_with('\\') {
            format!("{path}{name}")
        } else {
            format!("{path}\\{name}")
        };

        let ext = if is_dir {
            "__folder__".to_string()
        } else {
            std::path::Path::new(&name)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default()
        };

        out.push(FileSearchItem {
            name,
            path,
            full_path,
            ext,
            size: if is_dir { None } else { size },
            modified_ms,
            is_dir,
            icon_key: String::new(),
            match_ranges: Vec::new(),
        });
    }

    Ok((totitems, out))
}

#[cfg(target_os = "windows")]
pub mod win_ipc {
    use super::*;
    use std::sync::{mpsc, OnceLock};
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{
        GetLastError, ERROR_ACCESS_DENIED, HWND, LPARAM, LRESULT, WPARAM,
    };
    use windows::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DispatchMessageW,
        FindWindowW, GetMessageW, GetWindowLongPtrW, PostMessageW, SendMessageTimeoutW,
        SetWindowLongPtrW, TranslateMessage, GWLP_USERDATA, MSG, MSGFLT_ALLOW, SMTO_ABORTIFHUNG,
        WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WM_USER,
    };

    const WM_RUN_QUERY: u32 = WM_USER + 101;

    struct QueryJob {
        query: String,
        max_results: u32,
        sort_type: u32,
        reply_tx: mpsc::Sender<EverythingQueryOutcome>,
    }

    struct WorkerState {
        active_seq: u32,
        pending_result: Option<Result<(u32, Vec<FileSearchItem>), String>>,
    }

    static WORKER_TX: OnceLock<mpsc::Sender<QueryJob>> = OnceLock::new();
    static WORKER_HWND: OnceLock<usize> = OnceLock::new();

    fn ensure_worker() -> Option<(&'static mpsc::Sender<QueryJob>, usize)> {
        if let (Some(tx), Some(&hwnd)) = (WORKER_TX.get(), WORKER_HWND.get()) {
            return Some((tx, hwnd));
        }

        let (job_tx, job_rx) = mpsc::channel::<QueryJob>();
        let (init_tx, init_rx) = mpsc::channel::<usize>();

        std::thread::Builder::new()
            .name("miru-everything-ipc".to_string())
            .spawn(move || unsafe {
                let class_name = HSTRING::from("STATIC");
                let title = HSTRING::from("MiruEverythingReply");
                let hwnd = match CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(title.as_ptr()),
                    WINDOW_STYLE(0),
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                ) {
                    Ok(h) => h,
                    Err(_) => {
                        let _ = init_tx.send(0);
                        return;
                    }
                };

                // Allow elevated Everything instances to send WM_COPYDATA replies back if allowed
                let _ = ChangeWindowMessageFilterEx(hwnd, WM_COPYDATA, MSGFLT_ALLOW, None);

                let state = Box::into_raw(Box::new(WorkerState {
                    active_seq: 0,
                    pending_result: None,
                }));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
                SetWindowLongPtrW(
                    hwnd,
                    windows::Win32::UI::WindowsAndMessaging::GWLP_WNDPROC,
                    reply_wndproc as *const () as isize,
                );

                let _ = init_tx.send(hwnd.0 as usize);

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                    if msg.message == WM_RUN_QUERY {
                        while let Ok(job) = job_rx.try_recv() {
                            let outcome = execute_ipc_query(hwnd, state, &job);
                            let _ = job.reply_tx.send(outcome);
                        }
                    } else {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }

                drop(Box::from_raw(state));
            })
            .ok()?;

        let hwnd_val = init_rx.recv().ok()?;
        if hwnd_val == 0 {
            return None;
        }
        let _ = WORKER_HWND.set(hwnd_val);
        let _ = WORKER_TX.set(job_tx);
        Some((WORKER_TX.get()?, *WORKER_HWND.get()?))
    }

    unsafe extern "system" fn reply_wndproc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_COPYDATA {
            let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut WorkerState;
            if !state_ptr.is_null() && lparam.0 != 0 {
                let state = &mut *state_ptr;
                let cds = &*(lparam.0 as *const COPYDATASTRUCT);
                if cds.dwData == state.active_seq as usize && !cds.lpData.is_null() {
                    let slice =
                        std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize);
                    state.pending_result = Some(parse_list2_bytes(slice));
                    return LRESULT(1);
                }
            }
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn find_everything_window() -> Option<(HWND, &'static str)> {
        let candidates = [
            ("EVERYTHING_TASKBAR_NOTIFICATION", "Everything 1.4"),
            ("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)", "Everything 1.5a"),
        ];
        for (cls, label) in candidates {
            let wcls = HSTRING::from(cls);
            if let Ok(h) = FindWindowW(PCWSTR(wcls.as_ptr()), None) {
                if !h.is_invalid() {
                    return Some((h, label));
                }
            }
        }
        None
    }

    unsafe fn execute_ipc_query(
        reply_hwnd: HWND,
        state_ptr: *mut WorkerState,
        job: &QueryJob,
    ) -> EverythingQueryOutcome {
        let start = std::time::Instant::now();
        let Some((ev_hwnd, instance_kind)) = find_everything_window() else {
            return EverythingQueryOutcome {
                status: EverythingAvailability::NotRunning,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: start.elapsed().as_millis() as u64,
                instance_kind: String::new(),
                error_detail: Some("未检测到正在运行的 Everything 进程".into()),
            };
        };

        let state = &mut *state_ptr;
        state.active_seq = state.active_seq.wrapping_add(1).max(1);
        let reply_token = state.active_seq;
        state.pending_result = None;

        let req_flags = REQ_FILE_NAME | REQ_PATH | REQ_SIZE | REQ_DATE_MODIFIED | REQ_ATTRIBUTES;
        let payload = build_query2_payload(&Query2Params {
            reply_hwnd: reply_hwnd.0 as usize as u32,
            reply_msg: reply_token,
            search_flags: 0,
            offset: 0,
            max_results: job.max_results,
            request_flags: req_flags,
            sort_type: job.sort_type,
            query: &job.query,
        });

        let cds = COPYDATASTRUCT {
            dwData: EVERYTHING_IPC_COPYDATA_QUERY2W,
            cbData: payload.len() as u32,
            lpData: payload.as_ptr() as *mut _,
        };

        let mut send_result: usize = 0;
        let ok = SendMessageTimeoutW(
            ev_hwnd,
            WM_COPYDATA,
            WPARAM(reply_hwnd.0 as usize),
            LPARAM(&cds as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            1500,
            Some(&mut send_result),
        );

        if ok.0 == 0 {
            let err = GetLastError();
            let (status, error_detail) = if err == ERROR_ACCESS_DENIED {
                (
                    EverythingAvailability::PermissionDenied,
                    format!(
                        "无法与 {instance_kind} 进行 IPC 通信 (Win32 错误 {:?})，可能因 Everything 以管理员身份运行导致 UIPI 拦截",
                        err
                    ),
                )
            } else {
                (
                    EverythingAvailability::NotRunning,
                    format!(
                        "无法与 {instance_kind} 进行 IPC 通信 (Win32 错误 {:?})，Everything 可能已关闭或未响应",
                        err
                    ),
                )
            };
            return EverythingQueryOutcome {
                status,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: start.elapsed().as_millis() as u64,
                instance_kind: instance_kind.to_string(),
                error_detail: Some(error_detail),
            };
        }

        match state.pending_result.take() {
            Some(Ok((total_items, items))) => EverythingQueryOutcome {
                status: EverythingAvailability::Ready,
                total_items,
                items,
                elapsed_ms: start.elapsed().as_millis() as u64,
                instance_kind: instance_kind.to_string(),
                error_detail: None,
            },
            Some(Err(parse_err)) => EverythingQueryOutcome {
                status: EverythingAvailability::Ready,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: start.elapsed().as_millis() as u64,
                instance_kind: instance_kind.to_string(),
                error_detail: Some(parse_err),
            },
            None => EverythingQueryOutcome {
                status: EverythingAvailability::PermissionDenied,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: start.elapsed().as_millis() as u64,
                instance_kind: instance_kind.to_string(),
                error_detail: Some(
                    "Everything 已收到消息但未返回结果，可能是 UIPI 隔离或索引仍在加载".into(),
                ),
            },
        }
    }

    pub fn probe_running() -> EverythingAvailability {
        unsafe {
            match find_everything_window() {
                Some(_) => EverythingAvailability::Ready,
                None => EverythingAvailability::NotRunning,
            }
        }
    }

    pub fn query_sync(query: &str, max_results: u32, sort_type: u32) -> EverythingQueryOutcome {
        let Some((tx, hwnd_usize)) = ensure_worker() else {
            return EverythingQueryOutcome {
                status: EverythingAvailability::NotRunning,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: 0,
                instance_kind: String::new(),
                error_detail: Some("初始化 Everything IPC 线程失败".into()),
            };
        };

        let (reply_tx, reply_rx) = mpsc::channel();
        if tx
            .send(QueryJob {
                query: query.to_string(),
                max_results,
                sort_type,
                reply_tx,
            })
            .is_err()
        {
            return EverythingQueryOutcome {
                status: EverythingAvailability::NotRunning,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: 0,
                instance_kind: String::new(),
                error_detail: Some("IPC 工作通道已关闭".into()),
            };
        }

        unsafe {
            let _ = PostMessageW(
                Some(HWND(hwnd_usize as *mut _)),
                WM_RUN_QUERY,
                WPARAM(0),
                LPARAM(0),
            );
        }

        reply_rx
            .recv_timeout(std::time::Duration::from_millis(2000))
            .unwrap_or_else(|_| EverythingQueryOutcome {
                status: EverythingAvailability::PermissionDenied,
                total_items: 0,
                items: Vec::new(),
                elapsed_ms: 2000,
                instance_kind: String::new(),
                error_detail: Some("Everything IPC 查询超时".into()),
            })
    }
}

#[cfg(not(target_os = "windows"))]
pub mod win_ipc {
    use super::*;
    pub fn probe_running() -> EverythingAvailability {
        EverythingAvailability::NotRunning
    }
    pub fn query_sync(_query: &str, _max_results: u32, _sort_type: u32) -> EverythingQueryOutcome {
        EverythingQueryOutcome {
            status: EverythingAvailability::NotRunning,
            total_items: 0,
            items: Vec::new(),
            elapsed_ms: 0,
            instance_kind: String::new(),
            error_detail: Some("Not on Windows".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_synthetic_list2_payload() {
        // Construct a synthetic LIST2 packet with 1 file item:
        // flags: FILE_NAME (0x1) | PATH (0x2) | SIZE (0x10) | DATE_MODIFIED (0x40) | ATTRIBUTES (0x100)
        let req_flags = REQ_FILE_NAME | REQ_PATH | REQ_SIZE | REQ_DATE_MODIFIED | REQ_ATTRIBUTES;
        let mut buf = Vec::new();
        // Header (20 bytes)
        buf.extend_from_slice(&42u32.to_le_bytes()); // totitems
        buf.extend_from_slice(&1u32.to_le_bytes()); // numitems
        buf.extend_from_slice(&0u32.to_le_bytes()); // offset
        buf.extend_from_slice(&req_flags.to_le_bytes());
        buf.extend_from_slice(&SORT_NAME_ASCENDING.to_le_bytes());

        // 1 item header (8 bytes) -> data starts at offset 28
        let data_offset = 28u32;
        buf.extend_from_slice(&0u32.to_le_bytes()); // flags = file
        buf.extend_from_slice(&data_offset.to_le_bytes());

        // Data payload:
        // 1. FileName "作业.md" (5 UTF-16 chars)
        let name = "作业.md";
        let name_u16: Vec<u16> = name.encode_utf16().collect();
        buf.extend_from_slice(&(name_u16.len() as u32).to_le_bytes());
        for u in name_u16 {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());

        // 2. Path "C:\Users\Alice\Desktop"
        let path = r"C:\Users\Alice\Desktop";
        let path_u16: Vec<u16> = path.encode_utf16().collect();
        buf.extend_from_slice(&(path_u16.len() as u32).to_le_bytes());
        for u in path_u16 {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf.extend_from_slice(&0u16.to_le_bytes());

        // 3. Size: 2048 bytes
        buf.extend_from_slice(&2048u64.to_le_bytes());

        // 4. DateModified: 2026-01-01T00:00:00Z in FILETIME
        // Unix ms for 2026-01-01T00:00:00Z = 1767225600000
        let ft: u64 = 116_444_736_000_000_000 + 1_767_225_600_000 * 10_000;
        buf.extend_from_slice(&ft.to_le_bytes());

        // 5. Attributes: FILE_ATTRIBUTE_ARCHIVE (0x20)
        buf.extend_from_slice(&0x20u32.to_le_bytes());

        let (tot, items) = parse_list2_bytes(&buf).expect("parse ok");
        assert_eq!(tot, 42);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].name, "作业.md");
        assert_eq!(items[0].path, r"C:\Users\Alice\Desktop");
        assert_eq!(items[0].full_path, r"C:\Users\Alice\Desktop\作业.md");
        assert_eq!(items[0].ext, "md");
        assert_eq!(items[0].size, Some(2048));
        assert_eq!(items[0].modified_ms, Some(1_767_225_600_000));
        assert!(!items[0].is_dir);
    }
}
