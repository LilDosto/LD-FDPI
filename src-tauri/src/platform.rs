//! Native Windows platform integration without Tauri:
//!  * Single-instance named mutex (`Local\LD_FDPI_ActiveInstance`) + hidden IPC
//!    window (`LD_FDPI_SingleInstanceWnd`) that forwards `WM_LD_SHOW_WINDOW` to
//!    the running instance when launched a second time.
//!  * `WM_QUERYENDSESSION` / `WM_ENDSESSION` cleanup hooks and
//!    `WM_POWERBROADCAST` wake notifications.
//!  * System tray (`tray-icon` + `muda`) hosted on the dedicated Win32 message
//!    pump thread so menus stay responsive even when the main window is hidden.
//!  * Win32 balloon drop notification (throttled to 60s, only when hidden).
//!  * Friendly `MessageBoxW` fallback if GPUI fails to initialize DirectX/GPU.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlatformEvent {
    ShowWindow,
    Connect,
    Disconnect,
    EmergencyRestore,
    Quit,
}

static ACTIVE_INSTANCE_LOCK: AtomicUsize = AtomicUsize::new(0);
static SHUTDOWN_HWND: AtomicIsize = AtomicIsize::new(0);
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
static WINDOW_VISIBLE: AtomicBool = AtomicBool::new(false);
static UI_LANG_EN: AtomicBool = AtomicBool::new(false);
static LAST_DROP_NOTIFY_SECS: AtomicU64 = AtomicU64::new(0);
static EVENT_TX: OnceLock<mpsc::Sender<PlatformEvent>> = OnceLock::new();
static LAST_TOOLTIP: Mutex<String> = Mutex::new(String::new());

const WM_LD_SHOW_WINDOW: u32 = 0x0400 + 42; // WM_USER + 42
const WM_LD_SET_TOOLTIP: u32 = 0x0400 + 43; // WM_USER + 43
const WM_LD_SET_LANG: u32 = 0x0400 + 44; // WM_USER + 44

static PENDING_TOOLTIP: Mutex<String> = Mutex::new(String::new());

pub fn set_window_visible(visible: bool) {
    WINDOW_VISIBLE.store(visible, Ordering::SeqCst);
}

pub fn is_window_visible() -> bool {
    WINDOW_VISIBLE.load(Ordering::SeqCst)
}

pub fn set_main_hwnd(hwnd: isize) {
    if hwnd != 0 {
        MAIN_HWND.store(hwnd, Ordering::SeqCst);
        apply_window_chrome(hwnd);
    }
}

/// Fuses the native Windows 11/10 titlebar with the `#0B1220` app canvas using
/// `DwmSetWindowAttribute` (`DWMWA_USE_IMMERSIVE_DARK_MODE`, `DWMWA_CAPTION_COLOR`,
/// `DWMWA_TEXT_COLOR`, `DWMWA_BORDER_COLOR`). Non-zero HRESULTs on older Windows
/// builds are safely ignored.
#[cfg(target_os = "windows")]
pub fn apply_window_chrome(hwnd: isize) {
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DwmSetWindowAttribute,
    };

    let h = hwnd as _;
    let dark: u32 = 1;
    // Win32 COLORREF uses 0x00BBGGRR byte order.
    let caption_rgb: u32 = 0x0020_120B; // #0B1220
    let text_rgb: u32 = 0x00F9_F5F1; // #F1F5F9
    let border_rgb: u32 = 0x003B_291E; // #1E293B
    let sz = std::mem::size_of::<u32>() as u32;

    unsafe {
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&dark as *const u32).cast(),
            sz,
        );
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_CAPTION_COLOR as u32,
            (&caption_rgb as *const u32).cast(),
            sz,
        );
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_TEXT_COLOR as u32,
            (&text_rgb as *const u32).cast(),
            sz,
        );
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR as u32,
            (&border_rgb as *const u32).cast(),
            sz,
        );
    }
}

#[cfg(not(target_os = "windows"))]
pub fn apply_window_chrome(_hwnd: isize) {}

pub fn set_ui_lang_en(en: bool) {
    UI_LANG_EN.store(en, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    {
        let hwnd = SHUTDOWN_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                    hwnd as _,
                    WM_LD_SET_LANG,
                    usize::from(en),
                    0,
                );
            }
        }
    }
}

pub fn is_ui_lang_en() -> bool {
    UI_LANG_EN.load(Ordering::SeqCst)
}

pub fn update_tray_tooltip(tip: String) {
    let changed = {
        let mut guard = LAST_TOOLTIP.lock().unwrap_or_else(|p| p.into_inner());
        if *guard == tip {
            false
        } else {
            *guard = tip.clone();
            true
        }
    };
    if !changed {
        return;
    }
    if let Ok(mut pending) = PENDING_TOOLTIP.lock() {
        *pending = tip;
    }
    #[cfg(target_os = "windows")]
    {
        let hwnd = SHUTDOWN_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                let _ = windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(
                    hwnd as _,
                    WM_LD_SET_TOOLTIP,
                    0,
                    0,
                );
            }
        }
    }
}

pub fn show_main_window_native() {
    WINDOW_VISIBLE.store(true, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    {
        let hwnd = MAIN_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{
                    SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
                };
                let h = hwnd as _;
                let _ = ShowWindow(h, SW_SHOW);
                let _ = ShowWindow(h, SW_RESTORE);
                let _ = SetForegroundWindow(h);
            }
        }
    }
}

pub fn hide_main_window_native() {
    WINDOW_VISIBLE.store(false, Ordering::SeqCst);
    #[cfg(target_os = "windows")]
    {
        let hwnd = MAIN_HWND.load(Ordering::SeqCst);
        if hwnd != 0 {
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, ShowWindow};
                let _ = ShowWindow(hwnd as _, SW_HIDE);
            }
        }
    }
}

#[cfg(target_os = "windows")]
pub fn show_fatal_gpu_error(message: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};

    let title: Vec<u16> = std::ffi::OsStr::new("LD FDPI — DirectX / Grafik Hatası")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let body: Vec<u16> = std::ffi::OsStr::new(message)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = MessageBoxW(std::ptr::null_mut(), body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn show_fatal_gpu_error(message: &str) {
    eprintln!("[LD FDPI] Fatal GPU error: {message}");
}

#[cfg(target_os = "windows")]
fn init_app_user_model_id() {
    use std::os::windows::ffi::OsStrExt;
    let wide: Vec<u16> = std::ffi::OsStr::new("com.ldfdpi.desktop")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(wide.as_ptr());
    }
}

/// Acquires `Local\LD_FDPI_ActiveInstance`. Returns `false` if another instance
/// is already running (and asks it to raise its window unless `silent` is true).
#[cfg(target_os = "windows")]
pub fn try_acquire_single_instance(silent: bool) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};

    init_app_user_model_id();
    let name: Vec<u16> = "Local\\LD_FDPI_ActiveInstance\0".encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if handle.is_null() {
            return true;
        }
        let err = GetLastError();
        if err == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            if !silent {
                let class_name: Vec<u16> = std::ffi::OsStr::new("LD_FDPI_SingleInstanceWnd")
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let existing = FindWindowW(class_name.as_ptr(), std::ptr::null());
                if !existing.is_null() {
                    let _ = PostMessageW(existing, WM_LD_SHOW_WINDOW, 0, 0);
                }
            }
            return false;
        }
        ACTIVE_INSTANCE_LOCK.store(handle as usize, Ordering::SeqCst);
    }
    true
}

#[cfg(not(target_os = "windows"))]
pub fn try_acquire_single_instance(_silent: bool) -> bool {
    true
}

#[cfg(target_os = "windows")]
pub fn acquire_active_instance_mutex_for_test() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    if ACTIVE_INSTANCE_LOCK.load(Ordering::SeqCst) != 0 {
        return;
    }
    let name: Vec<u16> = "Local\\LD_FDPI_ActiveInstance\0".encode_utf16().collect();
    unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if !handle.is_null() {
            ACTIVE_INSTANCE_LOCK.store(handle as usize, Ordering::SeqCst);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn acquire_active_instance_mutex_for_test() {}

#[cfg(target_os = "windows")]
pub fn release_active_instance_mutex() {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    let raw = ACTIVE_INSTANCE_LOCK.swap(0, Ordering::SeqCst);
    if raw != 0 {
        unsafe {
            let _ = CloseHandle(raw as HANDLE);
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn release_active_instance_mutex() {}

#[cfg(target_os = "windows")]
pub fn is_active_instance_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ACCESS_DENIED, GetLastError};
    use windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE;
    use windows_sys::Win32::System::Threading::OpenMutexW;
    let name: Vec<u16> = "Local\\LD_FDPI_ActiveInstance\0".encode_utf16().collect();
    unsafe {
        let handle = OpenMutexW(SYNCHRONIZE, 0, name.as_ptr());
        if !handle.is_null() {
            let _ = CloseHandle(handle);
            return true;
        }
        GetLastError() == ERROR_ACCESS_DENIED
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_active_instance_running() -> bool {
    false
}

#[cfg(target_os = "windows")]
fn copy_wide_fixed<const N: usize>(dest: &mut [u16; N], text: &str) {
    let mut idx = 0usize;
    for unit in text.encode_utf16() {
        if idx + 1 >= N {
            break;
        }
        dest[idx] = unit;
        idx += 1;
    }
    dest[idx] = 0;
}

/// Throttled Windows tray balloon shown ONLY when the window is hidden and an
/// unexpected connection drop fails recovery while physical internet is up.
pub fn notify_tray_drop_if_hidden() {
    #[cfg(target_os = "windows")]
    {
        if is_window_visible() {
            return;
        }
        let hwnd = SHUTDOWN_HWND.load(Ordering::SeqCst);
        if hwnd == 0 {
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let prev = LAST_DROP_NOTIFY_SECS.load(Ordering::SeqCst);
        if prev != 0 && now.saturating_sub(prev) < 60 {
            return;
        }
        LAST_DROP_NOTIFY_SECS.store(now, Ordering::SeqCst);

        let en = UI_LANG_EN.load(Ordering::SeqCst);
        let title = "LD FDPI";
        let body = if en {
            "DPI connection dropped in the background; retrying..."
        } else {
            "Arka planda DPI bağlantısı koptu; yeniden deneniyor..."
        };

        std::thread::spawn(move || unsafe {
            use windows_sys::Win32::UI::Shell::{
                NIF_INFO, NIF_STATE, NIIF_WARNING, NIM_ADD, NIM_DELETE, NIS_HIDDEN,
                NOTIFYICONDATAW, Shell_NotifyIconW,
            };

            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = hwnd as _;
            nid.uID = 0x4C44;
            nid.uFlags = NIF_STATE | NIF_INFO;
            nid.dwState = NIS_HIDDEN;
            nid.dwStateMask = NIS_HIDDEN;
            nid.dwInfoFlags = NIIF_WARNING;
            copy_wide_fixed(&mut nid.szInfoTitle, title);
            copy_wide_fixed(&mut nid.szInfo, body);

            if Shell_NotifyIconW(NIM_ADD, &nid) != 0 {
                std::thread::sleep(Duration::from_secs(6));
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        });
    }
}

fn tray_menu_labels(
    en: bool,
) -> (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
) {
    if en {
        (
            "Open LD FDPI",
            "Connect",
            "Disconnect",
            "Repair Internet",
            "Safe Quit (Restore Proxy)",
        )
    } else {
        (
            "LD FDPI Arayüzünü Aç",
            "Bağlan",
            "Bağlantıyı Kes",
            "İnterneti Onar",
            "Güvenli Çıkış (Proxy Geri Yükle)",
        )
    }
}

#[cfg(target_os = "windows")]
struct TrayHandles {
    icon: tray_icon::TrayIcon,
    show: muda::MenuItem,
    connect: muda::MenuItem,
    disconnect: muda::MenuItem,
    restore: muda::MenuItem,
    quit: muda::MenuItem,
}

#[cfg(target_os = "windows")]
std::thread_local! {
    static TRAY_LOCAL: std::cell::RefCell<Option<TrayHandles>> = const { std::cell::RefCell::new(None) };
}

#[cfg(target_os = "windows")]
fn load_tray_icon() -> Option<tray_icon::Icon> {
    let bytes = include_bytes!("../icons/icon.png");
    let img = image::load_from_memory(bytes).ok()?.to_rgba8();
    let (w, h) = img.dimensions();
    tray_icon::Icon::from_rgba(img.into_raw(), w, h).ok()
}

#[cfg(target_os = "windows")]
unsafe extern "system" fn platform_wnd_proc(
    hwnd: windows_sys::Win32::Foundation::HWND,
    msg: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
) -> windows_sys::Win32::Foundation::LRESULT {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DefWindowProcW, WM_ENDSESSION, WM_POWERBROADCAST, WM_QUERYENDSESSION,
    };
    const PBT_APMRESUMESUSPEND: usize = 0x0007;
    const PBT_APMRESUMEAUTOMATIC: usize = 0x0012;

    match msg {
        WM_QUERYENDSESSION => 1,
        WM_ENDSESSION => {
            if wparam != 0 {
                crate::core::emergency_shutdown_cleanup();
            }
            0
        }
        WM_POWERBROADCAST => {
            if matches!(wparam, PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC) {
                crate::engine::invalidate_doh_cache();
                crate::engine::invalidate_lan_ip_cache();
                crate::core::notify_supervisor_wake();
            }
            1
        }
        WM_LD_SHOW_WINDOW => {
            if let Some(tx) = EVENT_TX.get() {
                let _ = tx.send(PlatformEvent::ShowWindow);
            }
            show_main_window_native();
            0
        }
        WM_LD_SET_TOOLTIP => {
            let tip = PENDING_TOOLTIP
                .lock()
                .map(|g| g.clone())
                .unwrap_or_default();
            if !tip.is_empty() {
                TRAY_LOCAL.with(|cell| {
                    if let Some(ref handles) = *cell.borrow() {
                        let _ = handles.icon.set_tooltip(Some(tip.as_str()));
                    }
                });
            }
            0
        }
        WM_LD_SET_LANG => {
            let en = wparam != 0;
            let (show_lbl, connect_lbl, disconnect_lbl, restore_lbl, quit_lbl) =
                tray_menu_labels(en);
            TRAY_LOCAL.with(|cell| {
                if let Some(ref handles) = *cell.borrow() {
                    handles.show.set_text(show_lbl);
                    handles.connect.set_text(connect_lbl);
                    handles.disconnect.set_text(disconnect_lbl);
                    handles.restore.set_text(restore_lbl);
                    handles.quit.set_text(quit_lbl);
                }
            });
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

/// Spawns the dedicated Win32 message pump thread owning the single-instance
/// window, OS shutdown/power listener, and `tray-icon` / `muda` system tray.
pub fn start_platform_services(start_en: bool) -> mpsc::Receiver<PlatformEvent> {
    UI_LANG_EN.store(start_en, Ordering::SeqCst);
    let (tx, rx) = mpsc::channel::<PlatformEvent>();
    let _ = EVENT_TX.set(tx.clone());

    #[cfg(target_os = "windows")]
    {
        use muda::{Menu, MenuEvent, MenuItem};
        use std::os::windows::ffi::OsStrExt;
        use tray_icon::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
        use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows_sys::Win32::System::Threading::SetProcessShutdownParameters;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DispatchMessageW, GetMessageW, MSG, RegisterClassExW,
            TranslateMessage, WNDCLASSEXW, WS_OVERLAPPED,
        };

        unsafe {
            let _ = SetProcessShutdownParameters(0x3FF, 0);
        }

        // Route tray & menu events directly into the platform channel.
        let menu_tx = tx.clone();
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            match event.id.0.as_str() {
                "show" => {
                    show_main_window_native();
                    let _ = menu_tx.send(PlatformEvent::ShowWindow);
                }
                "connect" => {
                    let _ = menu_tx.send(PlatformEvent::Connect);
                }
                "disconnect" => {
                    let _ = menu_tx.send(PlatformEvent::Disconnect);
                }
                "restore" => {
                    let _ = menu_tx.send(PlatformEvent::EmergencyRestore);
                }
                "quit" => {
                    let _ = menu_tx.send(PlatformEvent::Quit);
                }
                _ => {}
            }
        }));

        let tray_tx = tx;
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                }
            ) {
                show_main_window_native();
                let _ = tray_tx.send(PlatformEvent::ShowWindow);
            }
        }));

        std::thread::spawn(move || unsafe {
            let class_name: Vec<u16> = std::ffi::OsStr::new("LD_FDPI_SingleInstanceWnd")
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let hinstance = GetModuleHandleW(std::ptr::null());
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
            wc.lpfnWndProc = Some(platform_wnd_proc);
            wc.hInstance = hinstance;
            wc.lpszClassName = class_name.as_ptr();
            let _ = RegisterClassExW(&wc);

            let hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if !hwnd.is_null() {
                SHUTDOWN_HWND.store(hwnd as isize, Ordering::SeqCst);
            }

            let (show_lbl, connect_lbl, disconnect_lbl, restore_lbl, quit_lbl) =
                tray_menu_labels(start_en);
            let show = MenuItem::with_id("show", show_lbl, true, None);
            let connect = MenuItem::with_id("connect", connect_lbl, true, None);
            let disconnect = MenuItem::with_id("disconnect", disconnect_lbl, true, None);
            let restore = MenuItem::with_id("restore", restore_lbl, true, None);
            let quit = MenuItem::with_id("quit", quit_lbl, true, None);
            let menu = Menu::new();
            let _ = menu.append(&show);
            let _ = menu.append(&connect);
            let _ = menu.append(&disconnect);
            let _ = menu.append(&restore);
            let _ = menu.append(&quit);

            let tip = if start_en {
                "LD FDPI — Local Proxy & DPI Bypass"
            } else {
                "LD FDPI — Yerel Proxy & DPI Bypass"
            };
            let mut builder = TrayIconBuilder::new()
                .with_menu(Box::new(menu))
                .with_tooltip(tip)
                .with_menu_on_left_click(false);
            if let Some(icon) = load_tray_icon() {
                builder = builder.with_icon(icon);
            }
            if let Ok(icon) = builder.build() {
                TRAY_LOCAL.with(|cell| {
                    *cell.borrow_mut() = Some(TrayHandles {
                        icon,
                        show,
                        connect,
                        disconnect,
                        restore,
                        quit,
                    });
                });
            }

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        });
    }

    rx
}
