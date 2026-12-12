use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum AutostartMode {
    #[default]
    Disabled,
    ScheduledTask,
    RegistryRun,
}

pub fn task_name_for_sid(sid: &str) -> String {
    format!("MiruAutostart_{sid}")
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub fn xml_unescape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after = &rest[amp_idx..];
        if let Some(stripped) = after.strip_prefix("&amp;") {
            out.push('&');
            rest = stripped;
        } else if let Some(stripped) = after.strip_prefix("&lt;") {
            out.push('<');
            rest = stripped;
        } else if let Some(stripped) = after.strip_prefix("&gt;") {
            out.push('>');
            rest = stripped;
        } else if let Some(stripped) = after.strip_prefix("&quot;") {
            out.push('"');
            rest = stripped;
        } else if let Some(stripped) = after.strip_prefix("&apos;") {
            out.push('\'');
            rest = stripped;
        } else {
            out.push('&');
            rest = &after[1..];
        }
    }
    out.push_str(rest);
    out
}

pub fn extract_xml_command(xml: &str) -> Option<String> {
    let lower = xml.to_ascii_lowercase();
    let start_tag = lower.find("<command>")?;
    let content_start = start_tag + "<command>".len();
    let rel_end = lower[content_start..].find("</command>")?;
    let raw = xml[content_start..content_start + rel_end].trim();
    Some(xml_unescape(raw))
}

pub fn extract_exe_from_command(cmd: &str) -> String {
    let trimmed = cmd.trim();
    if let Some(after_open) = trimmed.strip_prefix('"') {
        if let Some(close_idx) = after_open.find('"') {
            return after_open[..close_idx].trim().to_string();
        }
        return after_open.trim().to_string();
    }
    let without_args = match trimmed.find(" --") {
        Some(idx) => &trimmed[..idx],
        None => trimmed,
    };
    without_args.trim().trim_matches('"').trim().to_string()
}

pub fn normalize_windows_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim();
    let stripped = trimmed.strip_prefix(r"\\?\").unwrap_or(trimmed);
    stripped.replace('/', r"\").to_lowercase()
}

pub fn windows_paths_equal(a: &str, b: &str) -> bool {
    let na = normalize_windows_path(a);
    let nb = normalize_windows_path(b);
    !na.is_empty() && na == nb
}

pub fn is_startup_approved_bytes(bytes: Option<&[u8]>) -> bool {
    match bytes {
        Some(b) if !b.is_empty() => (b[0] & 1) == 0,
        _ => true,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskInspection {
    EnabledCurrent,
    EnabledStale,
    DisabledInOs,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryRunInspection {
    EnabledCurrent,
    EnabledStale,
    DisabledInOs,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileAction {
    KeepScheduledTask { clean_registry: bool },
    KeepRegistryRun,
    RespectOsDisabled,
    RepairToCurrentExe,
    ReportCurrent(AutostartMode),
}

pub fn decide_startup_reconcile(
    desired_enabled: bool,
    task: TaskInspection,
    reg: RegistryRunInspection,
) -> ReconcileAction {
    if !desired_enabled {
        return if task == TaskInspection::EnabledCurrent {
            ReconcileAction::ReportCurrent(AutostartMode::ScheduledTask)
        } else if reg == RegistryRunInspection::EnabledCurrent {
            ReconcileAction::ReportCurrent(AutostartMode::RegistryRun)
        } else {
            ReconcileAction::ReportCurrent(AutostartMode::Disabled)
        };
    }

    if task == TaskInspection::EnabledCurrent {
        return ReconcileAction::KeepScheduledTask {
            clean_registry: reg != RegistryRunInspection::Missing,
        };
    }
    if task == TaskInspection::DisabledInOs && reg != RegistryRunInspection::EnabledCurrent {
        return ReconcileAction::RespectOsDisabled;
    }
    if task == TaskInspection::Missing && reg == RegistryRunInspection::DisabledInOs {
        return ReconcileAction::RespectOsDisabled;
    }
    if task == TaskInspection::EnabledStale {
        return ReconcileAction::RepairToCurrentExe;
    }
    if reg == RegistryRunInspection::EnabledCurrent {
        return ReconcileAction::KeepRegistryRun;
    }
    ReconcileAction::RepairToCurrentExe
}

pub fn build_autostart_task_xml(
    user_sid: &str,
    exe_path: &str,
    work_dir: &str,
    priority: u8,
) -> String {
    let sid_esc = xml_escape(user_sid);
    let exe_trimmed = exe_path.trim();
    let cmd_quoted = if exe_trimmed.chars().any(char::is_whitespace)
        && !(exe_trimmed.starts_with('"') && exe_trimmed.ends_with('"') && exe_trimmed.len() >= 2)
    {
        format!("\"{exe_trimmed}\"")
    } else {
        exe_trimmed.to_string()
    };
    let exe_esc = xml_escape(&cmd_quoted);
    let dir_esc = xml_escape(work_dir);
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Author>{sid_esc}</Author>
    <Description>Miru zero-delay logon autostart daemon</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{sid_esc}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>false</AllowHardTerminate>
    <StartWhenAvailable>false</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>false</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>{priority}</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe_esc}</Command>
      <Arguments>--autostart</Arguments>
      <WorkingDirectory>{dir_esc}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>"#
    )
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use crate::config::load_config;
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr::null_mut;
    use windows::core::{BSTR, HSTRING, PCWSTR, PWSTR};
    use windows::Win32::Foundation::{
        CloseHandle, LocalFree, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, E_ACCESSDENIED, HANDLE,
        HLOCAL, HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK,
    };
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::System::Registry::{
        RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_BINARY, REG_EXPAND_SZ, REG_SZ, REG_VALUE_TYPE,
    };
    use windows::Win32::System::TaskScheduler::{
        ITaskFolder, ITaskService, TaskScheduler, TASK_CREATE_OR_UPDATE,
        TASK_LOGON_INTERACTIVE_TOKEN,
    };
    use windows::Win32::System::Threading::{
        GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, WaitForSingleObject,
    };
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};
    use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

    const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const STARTUP_APPROVED_RUN_SUBKEY: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
    const VALUE_NAME: &str = "Miru";

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = CloseHandle(self.0);
                }
            }
        }
    }

    struct ComInitGuard {
        should_uninit: bool,
    }

    impl ComInitGuard {
        fn enter() -> Result<Self, windows::core::Error> {
            let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            if hr == S_OK || hr == S_FALSE {
                Ok(Self {
                    should_uninit: true,
                })
            } else if hr == RPC_E_CHANGED_MODE {
                Ok(Self {
                    should_uninit: false,
                })
            } else {
                hr.ok()?;
                Ok(Self {
                    should_uninit: false,
                })
            }
        }
    }

    impl Drop for ComInitGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    pub fn current_user_sid() -> Option<String> {
        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).ok()?;
            let _token_guard = HandleGuard(token);

            let mut needed = 0u32;
            let _ = GetTokenInformation(token, TokenUser, None, 0, &mut needed);
            if needed == 0 {
                return None;
            }
            let mut buf = vec![0u8; needed as usize];
            GetTokenInformation(
                token,
                TokenUser,
                Some(buf.as_mut_ptr() as *mut c_void),
                needed,
                &mut needed,
            )
            .ok()?;

            let token_user = &*(buf.as_ptr() as *const TOKEN_USER);
            let mut sid_pwstr = PWSTR::null();
            ConvertSidToStringSidW(token_user.User.Sid, &mut sid_pwstr).ok()?;
            let sid = sid_pwstr.to_string().ok();
            let _ = LocalFree(Some(HLOCAL(sid_pwstr.0 as *mut c_void)));
            sid
        }
    }

    fn with_root_task_folder<F, R>(f: F) -> Result<R, windows::core::Error>
    where
        F: FnOnce(&ITaskFolder) -> Result<R, windows::core::Error>,
    {
        let _com = ComInitGuard::enter()?;
        unsafe {
            let svc: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            svc.Connect(&empty, &empty, &empty, &empty)?;
            let root_bstr = BSTR::from("\\");
            let folder = svc.GetFolder(&root_bstr)?;
            f(&folder)
        }
    }

    fn register_scheduled_task(
        user_sid: &str,
        exe_path: &Path,
        priority: u8,
    ) -> Result<(), windows::core::Error> {
        let exe_str = exe_path.to_string_lossy();
        let work_dir = exe_path
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let task_name = task_name_for_sid(user_sid);
        let xml = build_autostart_task_xml(user_sid, &exe_str, &work_dir, priority);

        with_root_task_folder(|folder| unsafe {
            let empty = VARIANT::default();
            let name_bstr = BSTR::from(&task_name);
            let xml_bstr = BSTR::from(&xml);
            folder.RegisterTask(
                &name_bstr,
                &xml_bstr,
                TASK_CREATE_OR_UPDATE.0,
                &empty,
                &empty,
                TASK_LOGON_INTERACTIVE_TOKEN,
                &empty,
            )?;
            Ok(())
        })
    }

    fn inspect_scheduled_task(user_sid: &str, expected_exe: &Path) -> TaskInspection {
        let task_name = task_name_for_sid(user_sid);
        with_root_task_folder(|folder| unsafe {
            let task = folder.GetTask(&BSTR::from(&task_name))?;
            let enabled = task.Enabled()?;
            if enabled.0 == 0 {
                return Ok(TaskInspection::DisabledInOs);
            }
            let xml = task.Xml().map(|b| b.to_string()).unwrap_or_default();
            let expected_str = expected_exe.to_string_lossy();
            let matches = extract_xml_command(&xml)
                .map(|cmd| extract_exe_from_command(&cmd))
                .is_some_and(|exe| windows_paths_equal(&exe, &expected_str));
            Ok(if matches {
                TaskInspection::EnabledCurrent
            } else {
                TaskInspection::EnabledStale
            })
        })
        .unwrap_or(TaskInspection::Missing)
    }

    fn delete_scheduled_task(user_sid: &str) -> Result<(), windows::core::Error> {
        let task_name = task_name_for_sid(user_sid);
        let not_found_hr = windows::core::HRESULT::from_win32(ERROR_FILE_NOT_FOUND.0);
        match with_root_task_folder(|folder| unsafe {
            folder.DeleteTask(&BSTR::from(&task_name), 0)
        }) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == not_found_hr => Ok(()),
            Err(e) => Err(e),
        }
    }

    fn read_registry_run_value() -> Option<String> {
        unsafe {
            let subkey = HSTRING::from(RUN_SUBKEY);
            let value_name = HSTRING::from(VALUE_NAME);
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                KEY_READ,
                &mut hkey,
            ) != ERROR_SUCCESS
            {
                return None;
            }
            let mut reg_type = REG_VALUE_TYPE::default();
            let mut byte_len = 0u32;
            let status = RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                Some(&mut reg_type),
                None,
                Some(&mut byte_len),
            );
            if status != ERROR_SUCCESS
                || byte_len == 0
                || (reg_type != REG_SZ && reg_type != REG_EXPAND_SZ)
            {
                let _ = RegCloseKey(hkey);
                return None;
            }
            let wide_len = (byte_len as usize).div_ceil(2);
            let mut wide = vec![0u16; wide_len];
            let mut buf_bytes = (wide.len() * std::mem::size_of::<u16>()) as u32;
            let status2 = RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                Some(&mut reg_type),
                Some(wide.as_mut_ptr() as *mut u8),
                Some(&mut buf_bytes),
            );
            let _ = RegCloseKey(hkey);
            if status2 != ERROR_SUCCESS {
                return None;
            }
            let actual_u16s = (buf_bytes as usize / 2).min(wide.len());
            let slice = &wide[..actual_u16s];
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            String::from_utf16(&slice[..end]).ok()
        }
    }

    fn is_registry_run_approved() -> bool {
        unsafe {
            let subkey = HSTRING::from(STARTUP_APPROVED_RUN_SUBKEY);
            let value_name = HSTRING::from(VALUE_NAME);
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                KEY_READ,
                &mut hkey,
            ) != ERROR_SUCCESS
            {
                return true;
            }
            let mut reg_type = REG_VALUE_TYPE::default();
            let mut buf = [0u8; 32];
            let mut buf_len = buf.len() as u32;
            let status = RegQueryValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                Some(&mut reg_type),
                Some(buf.as_mut_ptr()),
                Some(&mut buf_len),
            );
            let _ = RegCloseKey(hkey);
            if status != ERROR_SUCCESS || reg_type != REG_BINARY || buf_len == 0 {
                return true;
            }
            let len = (buf_len as usize).min(buf.len());
            is_startup_approved_bytes(Some(&buf[..len]))
        }
    }

    fn ensure_registry_run_approved() {
        if is_registry_run_approved() {
            return;
        }
        unsafe {
            let subkey = HSTRING::from(STARTUP_APPROVED_RUN_SUBKEY);
            let value_name = HSTRING::from(VALUE_NAME);
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                KEY_WRITE,
                &mut hkey,
            ) != ERROR_SUCCESS
            {
                return;
            }
            let approved: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            let _ = RegSetValueExW(
                hkey,
                PCWSTR(value_name.as_ptr()),
                None,
                REG_BINARY,
                Some(&approved),
            );
            let _ = RegCloseKey(hkey);
        }
    }

    fn inspect_registry_run(expected_exe: &Path) -> RegistryRunInspection {
        let Some(cmd) = read_registry_run_value() else {
            return RegistryRunInspection::Missing;
        };
        if !is_registry_run_approved() {
            return RegistryRunInspection::DisabledInOs;
        }
        let expected_str = expected_exe.to_string_lossy();
        let exe = extract_exe_from_command(&cmd);
        if windows_paths_equal(&exe, &expected_str) {
            RegistryRunInspection::EnabledCurrent
        } else {
            RegistryRunInspection::EnabledStale
        }
    }

    fn set_registry_run_value(exe_path: &Path) -> Result<(), String> {
        unsafe {
            let subkey = HSTRING::from(RUN_SUBKEY);
            let value_name = HSTRING::from(VALUE_NAME);
            let mut hkey = HKEY::default();
            let open_err = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                KEY_WRITE,
                &mut hkey,
            );
            if open_err != ERROR_SUCCESS {
                return Err(format!("打开开机启动注册表项失败: {:?}", open_err));
            }
            let cmd = format!("\"{}\" --autostart", exe_path.display());
            let mut wide: Vec<u16> = cmd.encode_utf16().collect();
            wide.push(0);
            let bytes = std::slice::from_raw_parts(
                wide.as_ptr() as *const u8,
                wide.len() * std::mem::size_of::<u16>(),
            );
            let err = RegSetValueExW(hkey, PCWSTR(value_name.as_ptr()), None, REG_SZ, Some(bytes));
            let _ = RegCloseKey(hkey);
            if err != ERROR_SUCCESS {
                Err(format!("写入开机启动项失败: {:?}", err))
            } else {
                ensure_registry_run_approved();
                Ok(())
            }
        }
    }

    fn delete_registry_run_value() -> Result<(), String> {
        unsafe {
            let subkey = HSTRING::from(RUN_SUBKEY);
            let value_name = HSTRING::from(VALUE_NAME);
            let mut hkey = HKEY::default();
            let open_err = RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                KEY_WRITE,
                &mut hkey,
            );
            if open_err == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            if open_err != ERROR_SUCCESS {
                return Err(format!("打开开机启动注册表项失败: {:?}", open_err));
            }
            let err = RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr()));
            let _ = RegCloseKey(hkey);
            if err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("移除开机启动项失败: {:?}", err))
            }
        }
    }

    fn request_elevated_autostart_action(exe_path: &Path, params: &str) -> Result<(), String> {
        let verb_w = HSTRING::from("runas");
        let file_w = HSTRING::from(exe_path.as_os_str());
        let params_w = HSTRING::from(params);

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
                let _ = WaitForSingleObject(sei.hProcess, 20_000);
                let mut code = 1u32;
                let _ = GetExitCodeProcess(sei.hProcess, &mut code);
                let _ = CloseHandle(sei.hProcess);
                if code != 0 {
                    return Err("注册极速自启计划任务未能完成".to_string());
                }
            }
        }
        Ok(())
    }

    fn try_register_task_direct(
        user_sid: &str,
        exe_path: &Path,
    ) -> Result<(), windows::core::Error> {
        match register_scheduled_task(user_sid, exe_path, 4) {
            Ok(()) => Ok(()),
            Err(_) => register_scheduled_task(user_sid, exe_path, 5),
        }
    }

    fn enable_autostart_inner(allow_uac: bool) -> Result<AutostartMode, String> {
        let exe =
            std::env::current_exe().map_err(|e| format!("获取当前可执行文件路径失败: {e}"))?;

        if let Some(sid) = current_user_sid() {
            if try_register_task_direct(&sid, &exe).is_ok() {
                let _ = delete_registry_run_value();
                return Ok(AutostartMode::ScheduledTask);
            }

            if allow_uac {
                let params = format!(
                    "--register-autostart-elevated \"{}\" \"{}\"",
                    sid,
                    exe.display()
                );
                if request_elevated_autostart_action(&exe, &params).is_ok() {
                    let _ = delete_registry_run_value();
                    return Ok(AutostartMode::ScheduledTask);
                }
            }
        }

        set_registry_run_value(&exe)?;
        Ok(AutostartMode::RegistryRun)
    }

    pub fn query_autostart_mode() -> AutostartMode {
        let exe = std::env::current_exe().ok();
        if let (Some(sid), Some(exe_path)) = (current_user_sid(), exe.as_deref()) {
            if inspect_scheduled_task(&sid, exe_path) == TaskInspection::EnabledCurrent {
                return AutostartMode::ScheduledTask;
            }
        }
        if let Some(exe_path) = exe.as_deref() {
            if inspect_registry_run(exe_path) == RegistryRunInspection::EnabledCurrent {
                return AutostartMode::RegistryRun;
            }
        }
        AutostartMode::Disabled
    }

    pub fn reconcile_autostart_on_startup(desired_enabled: bool) -> AutostartMode {
        if cfg!(debug_assertions) {
            return query_autostart_mode();
        }
        let Ok(exe) = std::env::current_exe() else {
            return query_autostart_mode();
        };
        let task = current_user_sid()
            .map(|sid| inspect_scheduled_task(&sid, &exe))
            .unwrap_or(TaskInspection::Missing);
        let reg = inspect_registry_run(&exe);

        match decide_startup_reconcile(desired_enabled, task, reg) {
            ReconcileAction::KeepScheduledTask { clean_registry } => {
                if clean_registry {
                    let _ = delete_registry_run_value();
                }
                AutostartMode::ScheduledTask
            }
            ReconcileAction::KeepRegistryRun => AutostartMode::RegistryRun,
            ReconcileAction::RespectOsDisabled => AutostartMode::Disabled,
            ReconcileAction::RepairToCurrentExe => {
                enable_autostart_inner(false).unwrap_or_else(|_| query_autostart_mode())
            }
            ReconcileAction::ReportCurrent(mode) => mode,
        }
    }

    pub fn is_autostart_enabled() -> bool {
        query_autostart_mode() != AutostartMode::Disabled
    }

    pub fn set_autostart_enabled(enabled: bool) -> Result<AutostartMode, String> {
        if enabled {
            enable_autostart_inner(true)
        } else {
            delete_registry_run_value()?;
            if let Some(sid) = current_user_sid() {
                if let Err(err) = delete_scheduled_task(&sid) {
                    if err.code() == E_ACCESSDENIED {
                        if let Ok(exe) = std::env::current_exe() {
                            let params = format!("--unregister-autostart \"{}\"", sid);
                            request_elevated_autostart_action(&exe, &params)?;
                        }
                    } else {
                        return Err(format!("删除开机计划任务失败: {err}"));
                    }
                }
            }
            Ok(AutostartMode::Disabled)
        }
    }

    pub fn cli_register_autostart_elevated(user_sid: &str, exe_path: &str) -> i32 {
        let path = Path::new(exe_path);
        if try_register_task_direct(user_sid, path).is_ok() {
            let _ = delete_registry_run_value();
            0
        } else {
            1
        }
    }

    pub fn cli_unregister_autostart(user_sid_opt: Option<&str>) -> i32 {
        let _ = delete_registry_run_value();
        let sid_owned = user_sid_opt
            .map(ToString::to_string)
            .or_else(current_user_sid);
        if let Some(sid) = sid_owned {
            let _ = delete_scheduled_task(&sid);
        }
        0
    }

    pub fn cli_migrate_autostart_silent() -> i32 {
        let enabled = query_autostart_mode() != AutostartMode::Disabled || load_config().autostart;
        if enabled {
            let _ = enable_autostart_inner(false);
        }
        0
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;

    pub fn query_autostart_mode() -> AutostartMode {
        AutostartMode::Disabled
    }
    pub fn reconcile_autostart_on_startup(_desired_enabled: bool) -> AutostartMode {
        AutostartMode::Disabled
    }
    pub fn is_autostart_enabled() -> bool {
        false
    }
    pub fn set_autostart_enabled(_enabled: bool) -> Result<AutostartMode, String> {
        Ok(AutostartMode::Disabled)
    }
    pub fn cli_register_autostart_elevated(_user_sid: &str, _exe_path: &str) -> i32 {
        1
    }
    pub fn cli_unregister_autostart(_user_sid_opt: Option<&str>) -> i32 {
        0
    }
    pub fn cli_migrate_autostart_silent() -> i32 {
        0
    }
}

pub use imp::{
    cli_migrate_autostart_silent, cli_register_autostart_elevated, cli_unregister_autostart,
    is_autostart_enabled, query_autostart_mode, reconcile_autostart_on_startup,
    set_autostart_enabled,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_zero_delay_task_xml() {
        let xml = build_autostart_task_xml(
            "S-1-5-21-1001",
            r"C:\Program Files\Miru & Tools\miru.exe",
            r"C:\Program Files\Miru & Tools",
            4,
        );
        let triggers_start = xml.find("<Triggers>").unwrap();
        let triggers_end = xml.find("</Triggers>").unwrap();
        let triggers_block = &xml[triggers_start..triggers_end];
        assert!(triggers_block.contains("<LogonTrigger>"));
        assert!(!triggers_block.contains("<UserId>"));

        let principals_start = xml.find("<Principals>").unwrap();
        let principals_end = xml.find("</Principals>").unwrap();
        let principals_block = &xml[principals_start..principals_end];
        assert!(principals_block.contains("<UserId>S-1-5-21-1001</UserId>"));
        assert!(principals_block.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(principals_block.contains("<RunLevel>LeastPrivilege</RunLevel>"));

        assert!(!xml.contains("<Delay>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains(
            "<Command>&quot;C:\\Program Files\\Miru &amp; Tools\\miru.exe&quot;</Command>"
        ));
        assert!(xml.contains("<Arguments>--autostart</Arguments>"));

        let unquoted_xml =
            build_autostart_task_xml("S-1-5-21-1001", r"C:\Miru\miru.exe", r"C:\Miru", 5);
        assert!(unquoted_xml.contains("<Command>C:\\Miru\\miru.exe</Command>"));
    }

    #[test]
    fn extracts_xml_command_exe_and_normalizes_paths() {
        let xml = r#"<Actions><Exec><Command>&quot;C:\Program Files\Miru &amp; Co\miru.exe&quot;</Command></Exec></Actions>"#;
        let cmd = extract_xml_command(xml).unwrap();
        assert_eq!(cmd, r#""C:\Program Files\Miru & Co\miru.exe""#);
        assert_eq!(
            extract_exe_from_command(&cmd),
            r"C:\Program Files\Miru & Co\miru.exe"
        );
        assert_eq!(
            extract_exe_from_command(
                r#""C:\Users\Test\AppData\Local\Programs\Miru\miru.exe" --autostart"#
            ),
            r"C:\Users\Test\AppData\Local\Programs\Miru\miru.exe"
        );
        assert_eq!(
            extract_exe_from_command(r"C:\Miru\miru.exe --autostart"),
            r"C:\Miru\miru.exe"
        );
        assert!(windows_paths_equal(
            r"\\?\C:/Users/YOGA/AppData/Local/Programs/Miru/miru.exe",
            r#""C:\Users\yoga\AppData\Local\Programs\Miru\Miru.exe""#
        ));
        assert!(!windows_paths_equal("", r"C:\Miru\miru.exe"));
        assert!(!windows_paths_equal(
            r"C:\Miru\old\miru.exe",
            r"C:\Miru\miru.exe"
        ));
    }

    #[test]
    fn parses_startup_approved_bytes() {
        assert!(is_startup_approved_bytes(None));
        assert!(is_startup_approved_bytes(Some(&[])));
        assert!(is_startup_approved_bytes(Some(&[
            2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(is_startup_approved_bytes(Some(&[6, 0, 0, 0])));
        assert!(!is_startup_approved_bytes(Some(&[
            3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
        ])));
        assert!(!is_startup_approved_bytes(Some(&[1, 0, 0, 0])));
    }

    #[test]
    fn decides_startup_reconcile_across_all_states() {
        assert_eq!(
            decide_startup_reconcile(
                false,
                TaskInspection::EnabledCurrent,
                RegistryRunInspection::Missing
            ),
            ReconcileAction::ReportCurrent(AutostartMode::ScheduledTask)
        );
        assert_eq!(
            decide_startup_reconcile(
                false,
                TaskInspection::Missing,
                RegistryRunInspection::EnabledCurrent
            ),
            ReconcileAction::ReportCurrent(AutostartMode::RegistryRun)
        );
        assert_eq!(
            decide_startup_reconcile(
                false,
                TaskInspection::EnabledStale,
                RegistryRunInspection::EnabledStale
            ),
            ReconcileAction::ReportCurrent(AutostartMode::Disabled)
        );

        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::EnabledCurrent,
                RegistryRunInspection::Missing
            ),
            ReconcileAction::KeepScheduledTask {
                clean_registry: false
            }
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::EnabledCurrent,
                RegistryRunInspection::EnabledStale
            ),
            ReconcileAction::KeepScheduledTask {
                clean_registry: true
            }
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::DisabledInOs,
                RegistryRunInspection::Missing
            ),
            ReconcileAction::RespectOsDisabled
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::Missing,
                RegistryRunInspection::DisabledInOs
            ),
            ReconcileAction::RespectOsDisabled
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::DisabledInOs,
                RegistryRunInspection::EnabledCurrent
            ),
            ReconcileAction::KeepRegistryRun
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::EnabledStale,
                RegistryRunInspection::EnabledCurrent
            ),
            ReconcileAction::RepairToCurrentExe
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::Missing,
                RegistryRunInspection::EnabledCurrent
            ),
            ReconcileAction::KeepRegistryRun
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::Missing,
                RegistryRunInspection::EnabledStale
            ),
            ReconcileAction::RepairToCurrentExe
        );
        assert_eq!(
            decide_startup_reconcile(
                true,
                TaskInspection::Missing,
                RegistryRunInspection::Missing
            ),
            ReconcileAction::RepairToCurrentExe
        );
    }
}
