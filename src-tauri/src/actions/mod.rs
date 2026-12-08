use crate::apps::LaunchTarget;

#[cfg(target_os = "windows")]
fn shell_exec(
    verb: Option<&str>,
    file: &str,
    args: Option<&str>,
    work_dir: Option<&str>,
) -> Result<(), (isize, u32)> {
    use std::path::Path;
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let clean_dir = work_dir
        .map(|d| d.trim())
        .filter(|d| !d.is_empty() && Path::new(d).is_dir())
        .map(ToString::to_string)
        .or_else(|| {
            Path::new(file)
                .parent()
                .filter(|p| p.is_dir())
                .map(|p| p.to_string_lossy().to_string())
        })
        .unwrap_or_default();

    unsafe {
        let h_verb = verb.map(HSTRING::from);
        let h_file = HSTRING::from(file);
        let h_args = args
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(HSTRING::from);
        let h_dir = (!clean_dir.is_empty()).then(|| HSTRING::from(&clean_dir));

        let ret = ShellExecuteW(
            None,
            h_verb
                .as_ref()
                .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
            PCWSTR(h_file.as_ptr()),
            h_args
                .as_ref()
                .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
            h_dir
                .as_ref()
                .map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
            SW_SHOWNORMAL,
        );
        let code = ret.0 as isize;
        if code <= 32 {
            let gle = GetLastError().0;
            Err((code, gle))
        } else {
            Ok(())
        }
    }
}

#[cfg(target_os = "windows")]
pub fn launch_app(target: &LaunchTarget, as_admin: bool) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, IApplicationActivationManager, ShellExecuteW, AO_NONE,
    };
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    unsafe {
        match target {
            LaunchTarget::Win32 {
                exe,
                args,
                work_dir,
                shortcut,
            } => {
                if !as_admin {
                    // Prefer launching the original Start Menu / Desktop .lnk via ShellExecuteW so MSI shortcuts,
                    // custom arguments, RunAs flags, and special shell targets resolve identically to Start Menu.
                    if let Some(lnk) = shortcut.as_deref() {
                        if std::path::Path::new(lnk).is_file()
                            && shell_exec(None, lnk, None, None).is_ok()
                        {
                            return Ok(());
                        }
                    }

                    match shell_exec(None, exe, Some(args), Some(work_dir)) {
                        Ok(()) => Ok(()),
                        Err((code, gle)) if code == 5 || gle == 740 => {
                            // Automatic UAC elevation fallback for apps requiring admin privileges
                            if shell_exec(Some("runas"), exe, Some(args), Some(work_dir)).is_ok() {
                                return Ok(());
                            }
                            Err(format!(
                                "启动应用需要管理员权限或被系统拒绝 (code={code}, err={gle}): {exe}"
                            ))
                        }
                        Err((code, gle)) => {
                            Err(format!("启动应用失败 (code={code}, err={gle}): {exe}"))
                        }
                    }
                } else {
                    match shell_exec(Some("runas"), exe, Some(args), Some(work_dir)) {
                        Ok(()) => Ok(()),
                        Err((code, gle)) => {
                            if let Some(lnk) = shortcut.as_deref() {
                                if std::path::Path::new(lnk).is_file()
                                    && shell_exec(Some("runas"), lnk, None, None).is_ok()
                                {
                                    return Ok(());
                                }
                            }
                            Err(format!(
                                "以管理员身份启动应用失败 (code={code}, err={gle}): {exe}"
                            ))
                        }
                    }
                }
            }
            LaunchTarget::Uwp { aumid } => {
                let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                let did_init = hr.is_ok();
                let res = (|| -> Result<(), String> {
                    let mgr: IApplicationActivationManager =
                        CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)
                            .map_err(|e| format!("初始化 UWP 启动器失败: {e}"))?;
                    let h_aumid = HSTRING::from(aumid);
                    mgr.ActivateApplication(PCWSTR(h_aumid.as_ptr()), None, AO_NONE)
                        .map_err(|e| format!("激活 UWP 应用失败: {e}"))?;
                    Ok(())
                })();
                if did_init {
                    CoUninitialize();
                }
                if res.is_ok() {
                    return Ok(());
                }
                // Fallback via explorer shell:AppsFolder\AUMID
                let h_op = HSTRING::from("open");
                let h_exp = HSTRING::from("explorer.exe");
                let h_arg = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
                let ret = ShellExecuteW(
                    None,
                    PCWSTR(h_op.as_ptr()),
                    PCWSTR(h_exp.as_ptr()),
                    PCWSTR(h_arg.as_ptr()),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                );
                if (ret.0 as isize) <= 32 {
                    res
                } else {
                    Ok(())
                }
            }
            LaunchTarget::ShellUri(uri) => open_path_or_uri(uri, as_admin),
        }
    }
}

#[cfg(target_os = "windows")]
pub fn open_path_or_uri(path: &str, as_admin: bool) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    unsafe {
        let verb = if as_admin { "runas" } else { "open" };
        let h_verb = HSTRING::from(verb);
        let h_file = HSTRING::from(path);
        let dir = std::path::Path::new(path)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let h_dir = HSTRING::from(&dir);

        let ret = ShellExecuteW(
            None,
            PCWSTR(h_verb.as_ptr()),
            PCWSTR(h_file.as_ptr()),
            PCWSTR::null(),
            if dir.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(h_dir.as_ptr())
            },
            SW_SHOWNORMAL,
        );
        if (ret.0 as isize) <= 32 {
            return Err(format!("打开目标失败 (code={}): {path}", ret.0 as isize));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn reveal_in_explorer(path: &str) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let clean = path.trim().trim_matches('"');
    let arg = format!("/select,\"{clean}\"");
    unsafe {
        let h_op = HSTRING::from("open");
        let h_exp = HSTRING::from("explorer.exe");
        let h_arg = HSTRING::from(arg);
        let ret = ShellExecuteW(
            None,
            PCWSTR(h_op.as_ptr()),
            PCWSTR(h_exp.as_ptr()),
            PCWSTR(h_arg.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if (ret.0 as isize) <= 32 {
            return Err(format!("定位目录失败 (code={})", ret.0 as isize));
        }
        Ok(())
    }
}

#[cfg(target_os = "windows")]
pub fn copy_text_to_clipboard(text: &str) -> Result<(), String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_UNICODETEXT;

    let mut units: Vec<u16> = text.encode_utf16().collect();
    units.push(0);
    let bytes_len = units.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(None).map_err(|e| format!("打开剪贴板失败: {e}"))?;
        let res = (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| format!("清空剪贴板失败: {e}"))?;
            let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes_len)
                .map_err(|e| format!("分配剪贴板内存失败: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u16;
            if ptr.is_null() {
                return Err("锁定剪贴板内存失败".into());
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(hmem.0)))
                .map_err(|e| format!("写入剪贴板失败: {e}"))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(target_os = "windows")]
pub fn copy_file_to_clipboard(path: &str) -> Result<(), String> {
    use windows::Win32::Foundation::{HANDLE, POINT};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{
        GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE, GMEM_ZEROINIT,
    };
    use windows::Win32::System::Ole::CF_HDROP;
    use windows::Win32::UI::Shell::DROPFILES;

    let mut wide_path: Vec<u16> = path.encode_utf16().collect();
    wide_path.push(0); // file null terminator
    wide_path.push(0); // double null terminator for file list

    let header_size = std::mem::size_of::<DROPFILES>();
    let total_bytes = header_size + wide_path.len() * std::mem::size_of::<u16>();

    unsafe {
        OpenClipboard(None).map_err(|e| format!("打开剪贴板失败: {e}"))?;
        let res = (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| format!("清空剪贴板失败: {e}"))?;
            let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes)
                .map_err(|e| format!("分配剪贴板文件内存失败: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                return Err("锁定剪贴板文件内存失败".into());
            }
            let drop_files = DROPFILES {
                pFiles: header_size as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: false.into(),
                fWide: true.into(),
            };
            std::ptr::write_unaligned(ptr as *mut DROPFILES, drop_files);
            std::ptr::copy_nonoverlapping(
                wide_path.as_ptr() as *const u8,
                ptr.add(header_size),
                wide_path.len() * std::mem::size_of::<u16>(),
            );
            let _ = GlobalUnlock(hmem);
            SetClipboardData(CF_HDROP.0 as u32, Some(HANDLE(hmem.0)))
                .map_err(|e| format!("写入文件实体到剪贴板失败: {e}"))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        res
    }
}

#[cfg(not(target_os = "windows"))]
pub fn launch_app(_target: &LaunchTarget, _as_admin: bool) -> Result<(), String> {
    Ok(())
}
#[cfg(not(target_os = "windows"))]
pub fn open_path_or_uri(_path: &str, _as_admin: bool) -> Result<(), String> {
    Ok(())
}
#[cfg(not(target_os = "windows"))]
pub fn reveal_in_explorer(_path: &str) -> Result<(), String> {
    Ok(())
}
#[cfg(not(target_os = "windows"))]
pub fn copy_text_to_clipboard(_text: &str) -> Result<(), String> {
    Ok(())
}
#[cfg(not(target_os = "windows"))]
pub fn copy_file_to_clipboard(_path: &str) -> Result<(), String> {
    Ok(())
}
