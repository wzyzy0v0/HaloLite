#![windows_subsystem = "windows"]

mod config;
mod engine;
mod hid;
mod http;
mod ipc;
mod lyrics;
mod media;
mod protocol;
mod tray;

use engine::EngineMsg;
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use tray::TrayWindow;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;

fn main() {
    // 全局单实例保护（与原 C# 版保持同一互斥体名）
    let mutex_name: Vec<u16> = OsStr::new("Global\\HaloLite_Host_SingleInstance")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mutex = unsafe { CreateMutexW(None, true, PCWSTR(mutex_name.as_ptr())) };
    let Ok(mutex) = mutex else { return; };
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        unsafe { let _ = CloseHandle(mutex); }
        return;
    }

    unsafe { let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED); }

    let handle = engine::spawn_engine(
        |tip| TrayWindow::update_tooltip(tip),
        || TrayWindow::request_quit(),
    );

    ipc::spawn_ipc_server(handle.tx.clone());

    // 在当前 STA 主线程同步创建托盘窗口并阻塞在 Win32 消息循环（0% CPU）
    let tray = TrayWindow::create(handle.tx.clone(), handle.push_enabled.clone());
    tray.run_message_loop();

    let _ = handle.tx.send(EngineMsg::Shutdown);
    unsafe { let _ = CloseHandle(mutex); }
}
