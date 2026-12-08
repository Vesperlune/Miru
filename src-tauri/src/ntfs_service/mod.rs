pub mod protocol;
pub mod volume_io;

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Running,
    Stopped,
    NotInstalled,
}

#[cfg(target_os = "windows")]
mod win_svc {
    use super::*;
    use crate::ntfs_service::protocol::*;
    use crate::ntfs_service::volume_io::{
        enum_volume_records, list_fixed_ntfs_drives, query_journal_info, read_usn_delta,
    };
    use std::ffi::c_void;
    use std::io::{self, Read, Write};
    use std::ptr::null_mut;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};
    use windows::core::{HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_MORE_DATA, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, HWND, INVALID_HANDLE_VALUE,
    };
    use windows::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL,
        FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_NONE, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
    };
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, WaitNamedPipeW,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
    };
    use windows::Win32::System::Services::{
        ChangeServiceConfigW, CloseServiceHandle, ControlService, CreateServiceW, DeleteService,
        OpenSCManagerW, OpenServiceW, QueryServiceStatus, RegisterServiceCtrlHandlerExW,
        SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW, SC_HANDLE,
        SC_MANAGER_ALL_ACCESS, SC_MANAGER_CONNECT, SERVICE_ALL_ACCESS, SERVICE_AUTO_START,
        SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP,
        SERVICE_ERROR_NORMAL, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_START,
        SERVICE_START_PENDING, SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOPPED,
        SERVICE_STOP_PENDING, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
    };
    use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    const SDDL_REVISION_1: u32 = 1;
    const SERVICE_ACCEPT_STOP: u32 = 0x0000_0001;
    const SERVICE_ACCEPT_SHUTDOWN: u32 = 0x0000_0004;

    static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);
    static STATUS_HANDLE_BITS: OnceLock<isize> = OnceLock::new();

    struct PipeHandle(HANDLE);
    unsafe impl Send for PipeHandle {}

    impl Drop for PipeHandle {
        fn drop(&mut self) {
            if !self.0.is_invalid() && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    impl Read for PipeHandle {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let mut got = 0u32;
            let res = unsafe { ReadFile(self.0, Some(buf), Some(&mut got), None) };
            match res {
                Ok(_) => Ok(got as usize),
                Err(_) => {
                    let err = unsafe { GetLastError() };
                    if err == ERROR_MORE_DATA {
                        Ok(got as usize)
                    } else if err == ERROR_BROKEN_PIPE {
                        Ok(0)
                    } else {
                        Err(io::Error::from_raw_os_error(err.0 as i32))
                    }
                }
            }
        }
    }

    impl Write for PipeHandle {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            let mut written = 0u32;
            unsafe {
                WriteFile(self.0, Some(buf), Some(&mut written), None)
                    .map_err(|e| io::Error::other(format!("{e}")))?;
            }
            Ok(written as usize)
        }

        fn flush(&mut self) -> io::Result<()> {
            unsafe {
                let _ = FlushFileBuffers(self.0);
            }
            Ok(())
        }
    }

    struct ScHandleGuard(SC_HANDLE);
    impl Drop for ScHandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseServiceHandle(self.0);
                }
            }
        }
    }

    fn update_svc_status(
        state: windows::Win32::System::Services::SERVICE_STATUS_CURRENT_STATE,
        wait_hint: u32,
    ) {
        let Some(&bits) = STATUS_HANDLE_BITS.get() else {
            return;
        };
        let handle = SERVICE_STATUS_HANDLE(bits as *mut c_void);
        let controls = if state == SERVICE_RUNNING {
            SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN
        } else {
            0
        };
        let st = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: controls,
            dwWin32ExitCode: 0,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: wait_hint,
        };
        unsafe {
            let _ = SetServiceStatus(handle, &st);
        }
    }

    unsafe extern "system" fn service_ctrl_handler(
        control: u32,
        _event_type: u32,
        _event_data: *mut c_void,
        _context: *mut c_void,
    ) -> u32 {
        match control {
            SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
                STOP_REQUESTED.store(true, std::sync::atomic::Ordering::SeqCst);
                update_svc_status(SERVICE_STOP_PENDING, 2000);
                // Wake ConnectNamedPipe immediately by touching local pipe
                let pipe_w = HSTRING::from(PIPE_NAME);
                if let Ok(h) = CreateFileW(
                    PCWSTR(pipe_w.as_ptr()),
                    FILE_GENERIC_READ.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                ) {
                    if !h.is_invalid() {
                        let _ = CloseHandle(h);
                    }
                }
                0
            }
            SERVICE_CONTROL_INTERROGATE => 0,
            _ => 120, // ERROR_CALL_NOT_IMPLEMENTED
        }
    }

    fn handle_pipe_op(pipe: &mut PipeHandle, op: u8) -> io::Result<()> {
        match op {
            OP_PING => write_u8(pipe, STATUS_OK).and_then(|_| pipe.flush()),
            OP_LIST_VOLUMES => {
                let vols = list_fixed_ntfs_drives();
                let cnt = vols.len().min(26) as u8;
                write_u8(pipe, STATUS_OK)?;
                write_u8(pipe, cnt)?;
                for ch in vols.into_iter().take(26) {
                    write_u8(pipe, ch as u8)?;
                }
                pipe.flush()
            }
            OP_QUERY_JOURNAL => {
                let drv_b = read_u8(pipe)?;
                let drv = drv_b as char;
                match query_journal_info(drv) {
                    Ok(j) => {
                        write_u8(pipe, STATUS_OK)?;
                        write_u64(pipe, j.journal_id)?;
                        write_i64(pipe, j.first_usn)?;
                        write_i64(pipe, j.next_usn)?;
                        write_u64(pipe, j.root_frn)?;
                        pipe.flush()
                    }
                    Err(e) => write_err_frame(pipe, &e),
                }
            }
            OP_ENUM_VOLUME => {
                let drv_b = read_u8(pipe)?;
                let drv = drv_b as char;
                match query_journal_info(drv) {
                    Ok(hdr) => {
                        write_u8(pipe, STATUS_OK)?;
                        write_u64(pipe, hdr.journal_id)?;
                        write_i64(pipe, hdr.next_usn)?;
                        write_u64(pipe, hdr.root_frn)?;
                        pipe.flush()?;

                        let stream_res = enum_volume_records(drv, |batch| {
                            write_raw_chunk(pipe, batch)
                                .map_err(|e| format!("管道发送 MFT 数据失败: {e}"))
                        });
                        if stream_res.is_ok() {
                            write_raw_stream_end(pipe)
                        } else {
                            Err(io::Error::other("enum stream aborted"))
                        }
                    }
                    Err(e) => write_err_frame(pipe, &e),
                }
            }
            OP_READ_DELTA => {
                let drv_b = read_u8(pipe)?;
                let journal_id = read_u64(pipe)?;
                let start_usn = read_i64(pipe)?;
                let drv = drv_b as char;
                match read_usn_delta(drv, journal_id, start_usn) {
                    Ok(resp) => write_delta_response(pipe, &resp),
                    Err(e) => write_err_frame(pipe, &e),
                }
            }
            _ => write_err_frame(pipe, "不支持的操作码"),
        }
    }

    fn handle_pipe_client(mut pipe: PipeHandle) {
        let mut op_buf = [0u8; 1];
        loop {
            match pipe.read(&mut op_buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            if handle_pipe_op(&mut pipe, op_buf[0]).is_err() {
                break;
            }
        }
        unsafe {
            let _ = DisconnectNamedPipe(pipe.0);
        }
    }

    fn create_secured_pipe_instance() -> Option<PipeHandle> {
        // SDDL: Allow SYSTEM (SY) + Builtin Admins (BA) full control, Authenticated Users (AU) Read/Write
        let sddl = HSTRING::from("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)");
        let mut psd = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                SDDL_REVISION_1,
                &mut psd,
                None,
            )
            .ok()?;
        }

        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: psd.0,
            bInheritHandle: false.into(),
        };

        let pipe_w = HSTRING::from(PIPE_NAME);
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(pipe_w.as_ptr()),
                PIPE_ACCESS_DUPLEX,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                16,
                64 * 1024,
                64 * 1024,
                0,
                Some(&sa),
            )
        };

        unsafe {
            let _ = LocalFree(Some(HLOCAL(psd.0)));
        }

        if handle.is_invalid() || handle == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(PipeHandle(handle))
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut PWSTR) {
        let svc_w = HSTRING::from(SERVICE_NAME);
        let Ok(status_handle) =
            RegisterServiceCtrlHandlerExW(PCWSTR(svc_w.as_ptr()), Some(service_ctrl_handler), None)
        else {
            return;
        };
        let _ = STATUS_HANDLE_BITS.set(status_handle.0 as isize);
        update_svc_status(SERVICE_START_PENDING, 2000);
        STOP_REQUESTED.store(false, Ordering::SeqCst);
        update_svc_status(SERVICE_RUNNING, 0);

        while !STOP_REQUESTED.load(Ordering::SeqCst) {
            let Some(pipe) = create_secured_pipe_instance() else {
                std::thread::sleep(Duration::from_millis(200));
                continue;
            };
            let connected =
                ConnectNamedPipe(pipe.0, None).is_ok() || GetLastError() == ERROR_PIPE_CONNECTED;
            if STOP_REQUESTED.load(Ordering::SeqCst) {
                break;
            }
            if connected {
                std::thread::spawn(move || handle_pipe_client(pipe));
            }
        }

        update_svc_status(SERVICE_STOPPED, 0);
    }

    pub fn run_windows_service() -> i32 {
        let mut name_u16: Vec<u16> = SERVICE_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: PWSTR(name_u16.as_mut_ptr()),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW {
                lpServiceName: PWSTR(null_mut()),
                lpServiceProc: None,
            },
        ];
        unsafe {
            if StartServiceCtrlDispatcherW(table.as_ptr()).is_ok() {
                0
            } else {
                1
            }
        }
    }

    pub fn query_service_state() -> ServiceState {
        let scm = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) };
        let Ok(scm_h) = scm else {
            return ServiceState::NotInstalled;
        };
        let _scm_guard = ScHandleGuard(scm_h);

        let svc_w = HSTRING::from(SERVICE_NAME);
        let svc = unsafe { OpenServiceW(scm_h, PCWSTR(svc_w.as_ptr()), SERVICE_QUERY_STATUS) };
        let Ok(svc_h) = svc else {
            return ServiceState::NotInstalled;
        };
        let _svc_guard = ScHandleGuard(svc_h);

        let mut st = SERVICE_STATUS::default();
        if unsafe { QueryServiceStatus(svc_h, &mut st).is_ok() } {
            if st.dwCurrentState == SERVICE_RUNNING {
                ServiceState::Running
            } else {
                ServiceState::Stopped
            }
        } else {
            ServiceState::Stopped
        }
    }

    pub fn install_and_start_service_elevated() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let bin_path = format!("\"{}\" --service", exe.display());
        let bin_w = HSTRING::from(bin_path);
        let svc_w = HSTRING::from(SERVICE_NAME);
        let disp_w = HSTRING::from(SERVICE_DISPLAY_NAME);

        let scm_h =
            unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
                .map_err(|e| format!("打开服务控制管理器失败（需管理员权限）: {e}"))?;
        let _scm_guard = ScHandleGuard(scm_h);

        let svc_h = match unsafe { OpenServiceW(scm_h, PCWSTR(svc_w.as_ptr()), SERVICE_ALL_ACCESS) }
        {
            Ok(existing) => {
                unsafe {
                    let _ = ChangeServiceConfigW(
                        existing,
                        SERVICE_WIN32_OWN_PROCESS,
                        SERVICE_AUTO_START,
                        SERVICE_ERROR_NORMAL,
                        PCWSTR(bin_w.as_ptr()),
                        PCWSTR::null(),
                        None,
                        PCWSTR::null(),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        PCWSTR(disp_w.as_ptr()),
                    );
                }
                existing
            }
            Err(_) => unsafe {
                CreateServiceW(
                    scm_h,
                    PCWSTR(svc_w.as_ptr()),
                    PCWSTR(disp_w.as_ptr()),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    PCWSTR(bin_w.as_ptr()),
                    PCWSTR::null(),
                    None,
                    PCWSTR::null(),
                    PCWSTR::null(),
                    PCWSTR::null(),
                )
                .map_err(|e| format!("创建索引服务失败: {e}"))?
            },
        };
        let _svc_guard = ScHandleGuard(svc_h);

        let mut st = SERVICE_STATUS::default();
        if unsafe { QueryServiceStatus(svc_h, &mut st).is_ok() }
            && st.dwCurrentState == SERVICE_RUNNING
        {
            return Ok(());
        }

        unsafe {
            let _ = StartServiceW(svc_h, None);
        }

        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(6) {
            if unsafe { QueryServiceStatus(svc_h, &mut st).is_ok() }
                && st.dwCurrentState == SERVICE_RUNNING
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(120));
        }

        Err("服务启动超时".to_string())
    }

    pub fn uninstall_service_elevated() -> Result<(), String> {
        let scm_h =
            unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_ALL_ACCESS) }
                .map_err(|e| format!("打开服务控制管理器失败（需管理员权限）: {e}"))?;
        let _scm_guard = ScHandleGuard(scm_h);

        let svc_w = HSTRING::from(SERVICE_NAME);
        let Ok(svc_h) =
            (unsafe { OpenServiceW(scm_h, PCWSTR(svc_w.as_ptr()), SERVICE_ALL_ACCESS) })
        else {
            return Ok(());
        };
        let _svc_guard = ScHandleGuard(svc_h);

        let mut st = SERVICE_STATUS::default();
        if unsafe { QueryServiceStatus(svc_h, &mut st).is_ok() }
            && st.dwCurrentState != SERVICE_STOPPED
        {
            unsafe {
                let _ = ControlService(svc_h, SERVICE_CONTROL_STOP, &mut st);
            }
            let deadline = Instant::now() + Duration::from_secs(4);
            while Instant::now() < deadline {
                if unsafe { QueryServiceStatus(svc_h, &mut st).is_ok() }
                    && st.dwCurrentState == SERVICE_STOPPED
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }

        unsafe {
            DeleteService(svc_h).map_err(|e| format!("卸载索引服务失败: {e}"))?;
        }
        Ok(())
    }

    pub fn start_installed_service_if_possible() -> Result<(), String> {
        let scm_h = unsafe { OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) }
            .map_err(|e| format!("连接服务控制管理器失败: {e}"))?;
        let _scm_guard = ScHandleGuard(scm_h);
        let svc_w = HSTRING::from(SERVICE_NAME);
        let svc_h = unsafe {
            OpenServiceW(
                scm_h,
                PCWSTR(svc_w.as_ptr()),
                SERVICE_START | SERVICE_QUERY_STATUS,
            )
        }
        .map_err(|e| format!("打开索引服务失败: {e}"))?;
        let _svc_guard = ScHandleGuard(svc_h);
        unsafe {
            StartServiceW(svc_h, None).map_err(|e| format!("启动索引服务失败: {e}"))?;
        }
        let start = Instant::now();
        let mut st = SERVICE_STATUS::default();
        while start.elapsed() < Duration::from_secs(5) {
            if unsafe { QueryServiceStatus(svc_h, &mut st).is_ok() }
                && st.dwCurrentState == SERVICE_RUNNING
            {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    pub fn request_elevated_service_action(arg: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
        let verb_w = HSTRING::from("runas");
        let file_w = HSTRING::from(exe.as_os_str());
        let params_w = HSTRING::from(arg);

        let mut sei = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            hwnd: HWND(null_mut()),
            lpVerb: PCWSTR(verb_w.as_ptr()),
            lpFile: PCWSTR(file_w.as_ptr()),
            lpParameters: PCWSTR(params_w.as_ptr()),
            lpDirectory: PCWSTR::null(),
            nShow: SW_HIDE.0,
            ..Default::default()
        };

        unsafe {
            ShellExecuteExW(&mut sei).map_err(|e| format!("请求管理员授权失败或已取消: {e}"))?;
        }
        if !sei.hProcess.is_invalid() {
            unsafe {
                let _ = WaitForSingleObject(sei.hProcess, 30_000);
                let mut code = 1u32;
                let _ = GetExitCodeProcess(sei.hProcess, &mut code);
                let _ = CloseHandle(sei.hProcess);
                if code != 0 {
                    return Err("服务安装/卸载未能成功完成".to_string());
                }
            }
        }
        Ok(())
    }

    fn connect_pipe() -> Result<PipeHandle, String> {
        let pipe_w = HSTRING::from(PIPE_NAME);
        for attempt in 0..8 {
            let h = unsafe {
                CreateFileW(
                    PCWSTR(pipe_w.as_ptr()),
                    (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            };
            match h {
                Ok(handle) if !handle.is_invalid() => return Ok(PipeHandle(handle)),
                _ => {
                    let err = unsafe { GetLastError() };
                    if err == ERROR_PIPE_BUSY && attempt < 7 {
                        unsafe {
                            let _ = WaitNamedPipeW(PCWSTR(pipe_w.as_ptr()), 500);
                        }
                        continue;
                    }
                    return Err(format!("连接本地索引服务管道失败: err={}", err.0));
                }
            }
        }
        Err("索引服务管道繁忙".to_string())
    }

    pub struct ServiceClient {
        pipe: PipeHandle,
    }

    impl ServiceClient {
        pub fn connect() -> Result<Self, String> {
            Ok(Self {
                pipe: connect_pipe()?,
            })
        }

        pub fn list_volumes(&mut self) -> Result<Vec<char>, String> {
            write_u8(&mut self.pipe, OP_LIST_VOLUMES)
                .and_then(|_| self.pipe.flush())
                .map_err(|e| format!("发送列举卷请求失败: {e}"))?;
            expect_ok_status(&mut self.pipe)?;
            let count =
                read_u8(&mut self.pipe).map_err(|e| format!("读取卷数量失败: {e}"))? as usize;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let b = read_u8(&mut self.pipe).map_err(|e| format!("读取盘符失败: {e}"))?;
                out.push((b as char).to_ascii_uppercase());
            }
            Ok(out)
        }

        pub fn enum_volume<F>(
            &mut self,
            drive: char,
            mut on_chunk: F,
        ) -> Result<JournalInfo, String>
        where
            F: FnMut(Vec<RawRecord>),
        {
            write_u8(&mut self.pipe, OP_ENUM_VOLUME)
                .and_then(|_| write_u8(&mut self.pipe, drive.to_ascii_uppercase() as u8))
                .and_then(|_| self.pipe.flush())
                .map_err(|e| format!("发送枚举卷请求失败: {e}"))?;
            expect_ok_status(&mut self.pipe)?;
            let journal_id =
                read_u64(&mut self.pipe).map_err(|e| format!("读取 JournalId 失败: {e}"))?;
            let next_usn =
                read_i64(&mut self.pipe).map_err(|e| format!("读取 NextUsn 失败: {e}"))?;
            let root_frn =
                read_u64(&mut self.pipe).map_err(|e| format!("读取 RootFRN 失败: {e}"))?;

            while let Some(records) = read_raw_chunk(&mut self.pipe)? {
                on_chunk(records);
            }

            Ok(JournalInfo {
                drive: drive.to_ascii_uppercase(),
                journal_id,
                first_usn: 0,
                next_usn,
                root_frn,
            })
        }

        pub fn read_delta(
            &mut self,
            drive: char,
            journal_id: u64,
            start_usn: i64,
        ) -> Result<DeltaResponse, String> {
            write_u8(&mut self.pipe, OP_READ_DELTA)
                .and_then(|_| write_u8(&mut self.pipe, drive.to_ascii_uppercase() as u8))
                .and_then(|_| write_u64(&mut self.pipe, journal_id))
                .and_then(|_| write_i64(&mut self.pipe, start_usn))
                .and_then(|_| self.pipe.flush())
                .map_err(|e| format!("发送增量请求失败: {e}"))?;
            read_delta_response(&mut self.pipe)
        }
    }

    pub fn cli_install_service() -> i32 {
        match install_and_start_service_elevated() {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }

    pub fn cli_uninstall_service() -> i32 {
        match uninstall_service_elevated() {
            Ok(_) => 0,
            Err(_) => 1,
        }
    }
}

#[cfg(not(target_os = "windows"))]
mod win_svc {
    use super::*;
    use crate::ntfs_service::protocol::{DeltaResponse, JournalInfo, RawRecord};

    pub fn run_windows_service() -> i32 {
        1
    }
    pub fn query_service_state() -> ServiceState {
        ServiceState::NotInstalled
    }
    pub fn start_installed_service_if_possible() -> Result<(), String> {
        Err("Only supported on Windows".to_string())
    }
    pub fn request_elevated_service_action(_arg: &str) -> Result<(), String> {
        Err("Only supported on Windows".to_string())
    }
    pub fn cli_install_service() -> i32 {
        1
    }
    pub fn cli_uninstall_service() -> i32 {
        1
    }
    pub struct ServiceClient;
    impl ServiceClient {
        pub fn connect() -> Result<Self, String> {
            Err("Only supported on Windows".to_string())
        }
        pub fn list_volumes(&mut self) -> Result<Vec<char>, String> {
            Err("Only supported on Windows".to_string())
        }
        pub fn enum_volume<F>(&mut self, _drive: char, _on_chunk: F) -> Result<JournalInfo, String>
        where
            F: FnMut(Vec<RawRecord>),
        {
            Err("Only supported on Windows".to_string())
        }
        pub fn read_delta(
            &mut self,
            _drive: char,
            _journal_id: u64,
            _start_usn: i64,
        ) -> Result<DeltaResponse, String> {
            Err("Only supported on Windows".to_string())
        }
    }
}

pub use win_svc::{
    cli_install_service, cli_uninstall_service, query_service_state,
    request_elevated_service_action, run_windows_service, start_installed_service_if_possible,
    ServiceClient,
};
