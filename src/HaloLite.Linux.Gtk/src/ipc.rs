use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

// IPC 客户端：与守护进程 Unix socket 按行 JSON 通信（协议见 HaloLite.Linux.Rust/README）。
// 长连接复用，失败时重连一次；调用方应在阻塞线程里调用（GUI 用 gio::spawn_blocking）。

pub fn socket_path() -> PathBuf {
    if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(rt).join("halolite").join("ipc.sock");
    }
    let uid = unsafe { libc::getuid() };
    std::env::temp_dir().join(format!("halolite-{uid}")).join("ipc.sock")
}

struct Conn {
    reader: BufReader<UnixStream>,
    writer: UnixStream,
}

pub struct IpcClient {
    conn: Mutex<Option<Conn>>,
}

impl IpcClient {
    pub fn new() -> Self {
        Self { conn: Mutex::new(None) }
    }

    fn connect() -> Result<Conn, String> {
        let stream = UnixStream::connect(socket_path())
            .map_err(|_| "守护进程未运行".to_string())?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
        let writer = stream.try_clone().map_err(|e| e.to_string())?;
        Ok(Conn { reader: BufReader::new(stream), writer })
    }

    fn call_once(conn: &mut Conn, req: &Value) -> Result<Value, String> {
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        conn.writer.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        let mut resp = String::new();
        let n = conn.reader.read_line(&mut resp).map_err(|e| e.to_string())?;
        if n == 0 {
            return Err("守护进程已断开".into());
        }
        serde_json::from_str(&resp).map_err(|e| format!("响应解析失败: {e}"))
    }

    /// 发送请求，返回完整响应 JSON；Ok=false 时把 Error 作为 Err 返回。
    pub fn call(&self, req: Value) -> Result<Value, String> {
        let mut guard = self.conn.lock().unwrap();
        let mut last_err = String::new();
        for _ in 0..2 {
            if guard.is_none() {
                match Self::connect() {
                    Ok(c) => *guard = Some(c),
                    Err(e) => return Err(e),
                }
            }
            let conn = guard.as_mut().unwrap();
            match Self::call_once(conn, &req) {
                Ok(resp) => {
                    if resp.get("Ok").and_then(|v| v.as_bool()) == Some(true) {
                        return Ok(resp);
                    }
                    let msg = resp
                        .get("Error")
                        .and_then(|v| v.as_str())
                        .unwrap_or("操作失败")
                        .to_string();
                    return Err(msg);
                }
                Err(e) => {
                    last_err = e;
                    *guard = None; // 断开重连再试一次
                }
            }
        }
        Err(last_err)
    }

}

/// 守护进程不在时尝试拉起同目录或 PATH 里的 `halolite watch`（脱离 GUI 进程组，
/// GUI 关闭后守护进程继续运行，与 Windows 版 Host 常驻模型一致）。返回是否发起了启动。
pub fn ensure_daemon() -> bool {
    if UnixStream::connect(socket_path()).is_ok() {
        return false;
    }
    let exe = std::env::current_exe().ok();
    let sibling = exe.as_ref().and_then(|p| p.parent().map(|d| d.join("halolite")));
    let program = match sibling {
        Some(p) if p.exists() => p,
        _ => PathBuf::from("halolite"),
    };
    let mut cmd = std::process::Command::new(program);
    cmd.arg("watch")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    cmd.spawn().is_ok()
}
