use crate::engine::EngineMsg;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};
use windows::core::{GUID, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, LoadImageW, PostMessageW,
    RegisterClassExW, RegisterDeviceNotificationW, RegisterWindowMessageW, SetForegroundWindow,
    TrackPopupMenuEx, TranslateMessage, UnregisterDeviceNotification, HDEVNOTIFY, HICON,
    IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTSIZE, MF_CHECKED, MF_SEPARATOR, MF_STRING, MSG,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_CONTEXTMENU, WM_DEVICECHANGE, WM_LBUTTONDBLCLK,
    WM_LBUTTONUP, WM_QUIT, WM_RBUTTONUP, WM_USER, WNDCLASSEXW,
};

const WM_TRAY: u32 = WM_USER + 1;
const WM_UPDATE_TIP: u32 = WM_USER + 2;
const DBT_DEVTYP_DEVICEINTERFACE: u32 = 0x00000005;
const DBT_DEVICEARRIVAL: usize = 0x8000;
const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;

const CMD_OPEN: usize = 1001;
const CMD_TOGGLE_PUSH: usize = 1002;
const CMD_CLOCK: usize = 1003;
const CMD_SYNC_TIME: usize = 1005;
const CMD_EXIT: usize = 1004;

const HID_GUID: GUID = GUID::from_u128(0x4D1E55B2_F16F_11CF_88CB_001111000030);

#[repr(C)]
struct DevBroadcastDeviceInterface {
    dbcc_size: u32,
    dbcc_devicetype: u32,
    dbcc_reserved: u32,
    dbcc_classguid: GUID,
    dbcc_name: u16,
}

struct TrayShared {
    hwnd: isize,
    hicon: isize,
    wm_taskbar_created: u32,
    tooltip: Mutex<String>,
    push_enabled: Arc<AtomicBool>,
    engine_tx: Sender<EngineMsg>,
}

static TRAY_SHARED: OnceLock<TrayShared> = OnceLock::new();

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

pub struct TrayWindow {
    hwnd: HWND,
    dev_notify: HDEVNOTIFY,
}

impl TrayWindow {
    pub fn create(engine_tx: Sender<EngineMsg>, push_enabled: Arc<AtomicBool>) -> Self {
        unsafe {
            let hinst = GetModuleHandleW(PCWSTR::null()).unwrap_or_default();
            let class_name = to_wide("HaloLite_RustTrayWindow");
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            RegisterClassExW(&wc);
            let hwnd = CreateWindowExW(
                Default::default(),
                PCWSTR(class_name.as_ptr()),
                PCWSTR::null(),
                Default::default(),
                0, 0, 0, 0,
                HWND::default(),
                None,
                hinst,
                None,
            ).unwrap_or_default();

            // 优先加载 winres 嵌入的应用图标（ID=1），失败回退默认应用图标
            let hicon: HICON = LoadImageW(hinst, PCWSTR(1 as *const u16), IMAGE_ICON, 0, 0, LR_DEFAULTSIZE)
                .map(|h| HICON(h.0))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))
                .unwrap_or_default();

            let wm_tb = RegisterWindowMessageW(PCWSTR(to_wide("TaskbarCreated").as_ptr()));
            let _ = TRAY_SHARED.set(TrayShared {
                hwnd: hwnd.0 as isize,
                hicon: hicon.0 as isize,
                wm_taskbar_created: wm_tb,
                tooltip: Mutex::new("HaloLite".to_string()),
                push_enabled,
                engine_tx,
            });

            add_or_modify_icon(NIM_ADD);

            let filter = DevBroadcastDeviceInterface {
                dbcc_size: std::mem::size_of::<DevBroadcastDeviceInterface>() as u32,
                dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE,
                dbcc_reserved: 0,
                dbcc_classguid: HID_GUID,
                dbcc_name: 0,
            };
            let dev_notify = RegisterDeviceNotificationW(
                windows::Win32::Foundation::HANDLE(hwnd.0),
                &filter as *const _ as *const _,
                windows::Win32::UI::WindowsAndMessaging::DEVICE_NOTIFY_WINDOW_HANDLE,
            ).unwrap_or_default();

            Self { hwnd, dev_notify }
        }
    }

    pub fn update_tooltip(tip: String) {
        if let Some(sh) = TRAY_SHARED.get() {
            if let Ok(mut guard) = sh.tooltip.lock() {
                *guard = tip;
            }
            unsafe {
                let _ = PostMessageW(HWND(sh.hwnd as *mut _), WM_UPDATE_TIP, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn request_quit() {
        if let Some(sh) = TRAY_SHARED.get() {
            unsafe {
                let _ = PostMessageW(HWND(sh.hwnd as *mut _), WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }

    pub fn run_message_loop(&self) {
        unsafe {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for TrayWindow {
    fn drop(&mut self) {
        unsafe {
            if !self.dev_notify.is_invalid() {
                let _ = UnregisterDeviceNotification(self.dev_notify);
            }
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.hwnd.is_invalid() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

fn add_or_modify_icon(action: windows::Win32::UI::Shell::NOTIFY_ICON_MESSAGE) {
    let Some(sh) = TRAY_SHARED.get() else { return; };
    let tip = sh.tooltip.lock().map(|g| g.clone()).unwrap_or_else(|_| "HaloLite".to_string());
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(sh.hwnd as *mut _),
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: HICON(sh.hicon as *mut _),
        ..Default::default()
    };
    for (i, ch) in tip.encode_utf16().take(127).enumerate() {
        nid.szTip[i] = ch;
    }
    unsafe { let _ = Shell_NotifyIconW(action, &nid); }
}

fn launch_ui() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let ui = dir.join("HaloLite.exe");
            if ui.exists() {
                let _ = Command::new(ui).spawn();
            }
        }
    }
}

fn show_context_menu() {
    let Some(sh) = TRAY_SHARED.get() else { return; };
    unsafe {
        let Ok(menu) = CreatePopupMenu() else { return; };
        let push_on = sh.push_enabled.load(Ordering::Relaxed);
        let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN, PCWSTR(to_wide("打开 HaloLite").as_ptr()));
        let push_flags = if push_on { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, push_flags, CMD_TOGGLE_PUSH, PCWSTR(to_wide("启用歌词推送").as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_CLOCK, PCWSTR(to_wide("切回时钟场景").as_ptr()));
        let _ = AppendMenuW(menu, MF_STRING, CMD_SYNC_TIME, PCWSTR(to_wide("同步音响时间").as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, CMD_EXIT, PCWSTR(to_wide("退出").as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let hwnd = HWND(sh.hwnd as *mut _);
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(menu, (TPM_RIGHTBUTTON | TPM_RETURNCMD).0, pt.x, pt.y, hwnd, None);
        let _ = PostMessageW(hwnd, 0, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);

        match cmd.0 as usize {
            CMD_OPEN => launch_ui(),
            CMD_TOGGLE_PUSH => { let _ = sh.engine_tx.send(EngineMsg::TogglePush); }
            CMD_CLOCK => { let _ = sh.engine_tx.send(EngineMsg::RestoreClock); }
            CMD_SYNC_TIME => { let _ = sh.engine_tx.send(EngineMsg::SyncTime); }
            CMD_EXIT => {
                let _ = sh.engine_tx.send(EngineMsg::Shutdown);
                TrayWindow::request_quit();
            }
            _ => {}
        }
    }
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if let Some(sh) = TRAY_SHARED.get() {
        if msg == WM_TRAY {
            let ev = (lparam.0 & 0xFFFF) as u32;
            if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                launch_ui();
            } else if ev == WM_RBUTTONUP || ev == WM_CONTEXTMENU {
                show_context_menu();
            }
            return LRESULT(0);
        }
        if msg == WM_UPDATE_TIP {
            add_or_modify_icon(NIM_MODIFY);
            return LRESULT(0);
        }
        if msg == WM_DEVICECHANGE && (wparam.0 == DBT_DEVICEARRIVAL || wparam.0 == DBT_DEVICEREMOVECOMPLETE) {
            let _ = sh.engine_tx.send(EngineMsg::DeviceChanged);
        }
        if sh.wm_taskbar_created != 0 && msg == sh.wm_taskbar_created {
            add_or_modify_icon(NIM_ADD);
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
