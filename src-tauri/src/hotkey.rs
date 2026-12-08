use serde::Serialize;
use std::sync::{mpsc, Arc, Mutex};

#[derive(Debug, Clone, Serialize)]
pub struct HotkeyStatus {
    pub hotkey: String,
    pub active: bool,
    pub error: Option<String>,
}

#[cfg(target_os = "windows")]
mod imp {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    use windows::Win32::Foundation::{GetLastError, ERROR_HOTKEY_ALREADY_REGISTERED};
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
        MOD_SHIFT, MOD_WIN, VK_BACK, VK_DELETE, VK_DOWN, VK_ESCAPE, VK_F1, VK_F10, VK_F11, VK_F12,
        VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_LEFT, VK_RETURN, VK_RIGHT,
        VK_SPACE, VK_TAB, VK_UP,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetMessageW, PostThreadMessageW, MSG, WM_HOTKEY, WM_USER,
    };

    const HOTKEY_ID: i32 = 1;
    const WM_REBIND_HOTKEY: u32 = WM_USER + 201;

    pub struct HotkeyController {
        thread_id: AtomicU32,
        pending_hotkey: Arc<Mutex<String>>,
        status_tx: Arc<Mutex<Option<mpsc::Sender<HotkeyStatus>>>>,
    }

    impl HotkeyController {
        pub fn noop() -> Arc<Self> {
            Arc::new(Self {
                thread_id: AtomicU32::new(0),
                pending_hotkey: Arc::new(Mutex::new(String::new())),
                status_tx: Arc::new(Mutex::new(None)),
            })
        }

        pub fn start<F>(initial_hotkey: String, on_trigger: F) -> (Arc<Self>, HotkeyStatus)
        where
            F: Fn() + Send + Sync + 'static,
        {
            let (init_tx, init_rx) = mpsc::channel::<(u32, HotkeyStatus)>();
            let pending_hotkey = Arc::new(Mutex::new(initial_hotkey.clone()));
            let pending_clone = pending_hotkey.clone();
            let status_tx_slot: Arc<Mutex<Option<mpsc::Sender<HotkeyStatus>>>> =
                Arc::new(Mutex::new(None));
            let status_tx_clone = status_tx_slot.clone();

            std::thread::Builder::new()
                .name("miru-hotkey".to_string())
                .spawn(move || unsafe {
                    let tid = windows::Win32::System::Threading::GetCurrentThreadId();
                    let initial_status = apply_hotkey(&initial_hotkey);
                    let _ = init_tx.send((tid, initial_status));

                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                        if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == HOTKEY_ID {
                            on_trigger();
                        } else if msg.message == WM_REBIND_HOTKEY {
                            let hk = pending_clone.lock().unwrap().clone();
                            let _ = UnregisterHotKey(None, HOTKEY_ID);
                            let st = apply_hotkey(&hk);
                            if let Some(tx) = status_tx_clone.lock().unwrap().take() {
                                let _ = tx.send(st);
                            }
                        }
                    }
                })
                .expect("spawn hotkey thread");

            let (tid, status) = init_rx.recv().unwrap_or((
                0,
                HotkeyStatus {
                    hotkey: String::new(),
                    active: false,
                    error: Some("热键监听线程初始化失败".into()),
                },
            ));

            let ctrl = Arc::new(Self {
                thread_id: AtomicU32::new(tid),
                pending_hotkey,
                status_tx: status_tx_slot,
            });
            (ctrl, status)
        }

        pub fn rebind(&self, new_hotkey: &str) -> HotkeyStatus {
            let tid = self.thread_id.load(Ordering::SeqCst);
            if tid == 0 {
                return HotkeyStatus {
                    hotkey: new_hotkey.to_string(),
                    active: false,
                    error: Some("热键线程未运行".into()),
                };
            }
            let (tx, rx) = mpsc::channel();
            {
                *self.pending_hotkey.lock().unwrap() = new_hotkey.to_string();
                *self.status_tx.lock().unwrap() = Some(tx);
            }
            unsafe {
                let _ = PostThreadMessageW(
                    tid,
                    WM_REBIND_HOTKEY,
                    windows::Win32::Foundation::WPARAM(0),
                    windows::Win32::Foundation::LPARAM(0),
                );
            }
            rx.recv_timeout(std::time::Duration::from_millis(1000))
                .unwrap_or_else(|_| HotkeyStatus {
                    hotkey: new_hotkey.to_string(),
                    active: false,
                    error: Some("重新绑定热键超时".into()),
                })
        }
    }

    unsafe fn apply_hotkey(spec: &str) -> HotkeyStatus {
        let Some((mods, vk)) = parse_hotkey_spec(spec) else {
            return HotkeyStatus {
                hotkey: spec.to_string(),
                active: false,
                error: Some(format!("不支持的快捷键格式: {spec}")),
            };
        };

        if RegisterHotKey(None, HOTKEY_ID, mods | MOD_NOREPEAT, vk).is_ok() {
            HotkeyStatus {
                hotkey: spec.to_string(),
                active: true,
                error: None,
            }
        } else {
            let err = GetLastError();
            let detail = if err == ERROR_HOTKEY_ALREADY_REGISTERED {
                format!(
                    "快捷键 {spec} 已被其他程序占用（如 uTools），请更换快捷键或关闭冲突程序后重试"
                )
            } else {
                format!("注册快捷键 {spec} 失败 (Win32 {:?})", err)
            };
            HotkeyStatus {
                hotkey: spec.to_string(),
                active: false,
                error: Some(detail),
            }
        }
    }

    fn parse_hotkey_spec(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
        let mut mods = HOT_KEY_MODIFIERS(0);
        let mut vk: Option<u32> = None;

        for raw in spec.split('+') {
            let tok = raw.trim().to_ascii_lowercase();
            match tok.as_str() {
                "alt" | "option" => mods |= MOD_ALT,
                "ctrl" | "control" => mods |= MOD_CONTROL,
                "shift" => mods |= MOD_SHIFT,
                "win" | "super" | "meta" | "cmd" => mods |= MOD_WIN,
                "space" => vk = Some(VK_SPACE.0 as u32),
                "enter" | "return" => vk = Some(VK_RETURN.0 as u32),
                "tab" => vk = Some(VK_TAB.0 as u32),
                "esc" | "escape" => vk = Some(VK_ESCAPE.0 as u32),
                "backspace" => vk = Some(VK_BACK.0 as u32),
                "delete" | "del" => vk = Some(VK_DELETE.0 as u32),
                "up" => vk = Some(VK_UP.0 as u32),
                "down" => vk = Some(VK_DOWN.0 as u32),
                "left" => vk = Some(VK_LEFT.0 as u32),
                "right" => vk = Some(VK_RIGHT.0 as u32),
                "f1" => vk = Some(VK_F1.0 as u32),
                "f2" => vk = Some(VK_F2.0 as u32),
                "f3" => vk = Some(VK_F3.0 as u32),
                "f4" => vk = Some(VK_F4.0 as u32),
                "f5" => vk = Some(VK_F5.0 as u32),
                "f6" => vk = Some(VK_F6.0 as u32),
                "f7" => vk = Some(VK_F7.0 as u32),
                "f8" => vk = Some(VK_F8.0 as u32),
                "f9" => vk = Some(VK_F9.0 as u32),
                "f10" => vk = Some(VK_F10.0 as u32),
                "f11" => vk = Some(VK_F11.0 as u32),
                "f12" => vk = Some(VK_F12.0 as u32),
                "`" | "backquote" | "tilde" => vk = Some(0xC0),
                other if other.len() == 1 => {
                    let b = other.as_bytes()[0];
                    if b.is_ascii_alphabetic() {
                        vk = Some(b.to_ascii_uppercase() as u32);
                    } else if b.is_ascii_digit() {
                        vk = Some(b as u32);
                    }
                }
                _ => return None,
            }
        }

        let key = vk?;
        if mods.0 == 0 && !(VK_F1.0 as u32..=VK_F12.0 as u32).contains(&key) {
            return None;
        }
        Some((mods, key))
    }
}

#[cfg(not(target_os = "windows"))]
mod imp {
    use super::*;
    pub struct HotkeyController;
    impl HotkeyController {
        pub fn noop() -> Arc<Self> {
            Arc::new(Self)
        }

        pub fn start<F>(initial_hotkey: String, _on_trigger: F) -> (Arc<Self>, HotkeyStatus)
        where
            F: Fn() + Send + Sync + 'static,
        {
            (
                Arc::new(Self),
                HotkeyStatus {
                    hotkey: initial_hotkey,
                    active: false,
                    error: Some("Only supported on Windows".into()),
                },
            )
        }
        pub fn rebind(&self, new_hotkey: &str) -> HotkeyStatus {
            HotkeyStatus {
                hotkey: new_hotkey.to_string(),
                active: false,
                error: None,
            }
        }
    }
}

pub use imp::HotkeyController;
