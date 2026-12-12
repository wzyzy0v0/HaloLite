use crate::config::AppSettings;
use crate::engine::{EngineMsg, IpcRequest, IpcResponse};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

// Unix socket IPC 服务端：为后续 GUI 瘦客户端预留。
// 协议与 Windows 版命名管道完全一致：无 BOM UTF-8、按行 JSON，一行请求一行响应，
// 连接可复用（GUI 可长连接轮询 get_state）。协议说明见工程 README。

/// 若已有守护进程在监听（能连上 socket），返回 true（单实例保护）。
pub fn daemon_already_running() -> bool {
    let path = AppSettings::ipc_socket_path();
    UnixStream::connect(&path).is_ok()
}

pub fn spawn_ipc_server(engine_tx: Sender<EngineMsg>) {
    thread::spawn(move || {
        let path = AppSettings::ipc_socket_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // 清理上次异常退出留下的 stale socket（能连上的情况已在启动前排除）
        let _ = std::fs::remove_file(&path);
        let listener = match UnixListener::bind(&path) {
            Ok(l) => l,
            Err(_) => return, // IPC 起不来不拦守护进程本体
        };
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue; };
            let tx = engine_tx.clone();
            thread::spawn(move || handle_client(stream, tx));
        }
    });
}

fn handle_client(stream: UnixStream, engine_tx: Sender<EngineMsg>) {
    let mut writer = match stream.try_clone() {
        Ok(w) => w,
        Err(_) => return,
    };
    let reader = BufReader::new(stream);
    for line in reader.lines() {
        let Ok(line) = line else { break; };
        let clean = line.trim().trim_start_matches('\u{FEFF}');
        if clean.is_empty() {
            continue;
        }
        let resp = match serde_json::from_str::<IpcRequest>(clean) {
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
        };
        if let Ok(mut json) = serde_json::to_string(&resp) {
            json.push('\n');
            if writer.write_all(json.as_bytes()).is_err() {
                break;
            }
        }
    }
}
