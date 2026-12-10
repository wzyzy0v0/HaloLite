use crate::engine::{EngineMsg, IpcRequest, IpcResponse};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{FlushFileBuffers, ReadFile, WriteFile, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};

const PIPE_PATH: &str = r"\\.\pipe\HaloLite_IPC_v1";

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// 极简阻塞式命名管道服务端（与 C# WinUI 3 前端 100% 协议互通，无 BOM UTF-8 按行 JSON）。
pub fn spawn_ipc_server(engine_tx: Sender<EngineMsg>) {
    thread::spawn(move || {
        let wide = to_wide(PIPE_PATH);
        loop {
            let pipe = unsafe {
                CreateNamedPipeW(
                    PCWSTR(wide.as_ptr()),
                    PIPE_ACCESS_DUPLEX,
                    PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                    PIPE_UNLIMITED_INSTANCES,
                    8192,
                    8192,
                    0,
                    None,
                )
            };
            if pipe == INVALID_HANDLE_VALUE || pipe.is_invalid() {
                thread::sleep(Duration::from_millis(200));
                continue;
            }

            let connected = unsafe {
                ConnectNamedPipe(pipe, None).is_ok() || GetLastError() == ERROR_PIPE_CONNECTED
            };
            if !connected {
                unsafe { let _ = CloseHandle(pipe); }
                continue;
            }

            // 读取一行请求（最多 8KB）
            let mut req_buf = Vec::with_capacity(512);
            let mut chunk = [0u8; 512];
            loop {
                let mut read = 0u32;
                let ok = unsafe { ReadFile(pipe, Some(&mut chunk), Some(&mut read), None).is_ok() };
                if !ok || read == 0 {
                    break;
                }
                req_buf.extend_from_slice(&chunk[..read as usize]);
                if req_buf.contains(&b'\n') || req_buf.len() >= 8192 {
                    break;
                }
            }

            let line = String::from_utf8_lossy(&req_buf);
            let clean = line.trim().trim_start_matches('\u{FEFF}');
            let resp = if clean.is_empty() {
                IpcResponse::err("空请求")
            } else {
                match serde_json::from_str::<IpcRequest>(clean) {
                    Ok(req) => {
                        let (rtx, rrx) = mpsc::channel();
                        if engine_tx.send(EngineMsg::Ipc { req, reply: rtx }).is_ok() {
                            rrx.recv_timeout(Duration::from_secs(3))
                                .unwrap_or_else(|_| IpcResponse::err("处理超时"))
                        } else {
                            IpcResponse::err("引擎已停止")
                        }
                    }
                    Err(e) => IpcResponse::err(format!("JSON 解析失败: {e}")),
                }
            };

            if let Ok(mut json) = serde_json::to_string(&resp) {
                json.push('\n');
                let mut written = 0u32;
                unsafe {
                    let _ = WriteFile(pipe, Some(json.as_bytes()), Some(&mut written), None);
                    let _ = FlushFileBuffers(pipe);
                }
            }

            unsafe {
                let _ = DisconnectNamedPipe(pipe);
                let _ = CloseHandle(pipe);
            }
        }
    });
}
