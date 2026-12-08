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

pub fn build_autostart_task_xml(
    user_sid: &str,
    exe_path: &str,
    work_dir: &str,
    priority: u8,
) -> String {
    let sid_esc = xml_escape(user_sid);
    let exe_esc = xml_escape(exe_path);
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
      <UserId>{sid_esc}</UserId>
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
        HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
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

    fn is_scheduled_task_enabled(user_sid: &str) -> bool {
        let task_name = task_name_for_sid(user_sid);
        with_root_task_folder(|folder| unsafe {
            let task = folder.GetTask(&BSTR::from(&task_name))?;
            let enabled = task.Enabled()?;
            Ok(enabled.0 != 0)
        })
        .unwrap_or(false)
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

    fn has_registry_run_value() -> bool {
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
                return false;
            }
            let status =
                RegQueryValueExW(hkey, PCWSTR(value_name.as_ptr()), None, None, None, None);
            let _ = RegCloseKey(hkey);
            status == ERROR_SUCCESS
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
        if let Some(sid) = current_user_sid() {
            if is_scheduled_task_enabled(&sid) {
                return AutostartMode::ScheduledTask;
            }
        }
        if has_registry_run_value() {
            AutostartMode::RegistryRun
        } else {
            AutostartMode::Disabled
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
    is_autostart_enabled, query_autostart_mode, set_autostart_enabled,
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
        assert!(xml.contains("<LogonTrigger>"));
        assert!(!xml.contains("<Delay>"));
        assert!(xml.contains("<UserId>S-1-5-21-1001</UserId>"));
        assert!(xml.contains("<LogonType>InteractiveToken</LogonType>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains("<Command>C:\\Program Files\\Miru &amp; Tools\\miru.exe</Command>"));
        assert!(xml.contains("<Arguments>--autostart</Arguments>"));
    }
}
