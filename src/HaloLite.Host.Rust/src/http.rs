use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Networking::WinHttp::{
    WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest, WinHttpQueryDataAvailable,
    WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetTimeouts,
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
};

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

/// 零依赖 WinHTTP GET 请求：复用系统 TLS 与系统代理，请求完即释放句柄，零常驻内存。
pub fn get_text(https: bool, host: &str, path: &str, extra_headers: &str, timeout_ms: i32) -> Option<String> {
    unsafe {
        let ua = to_wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) HaloLite/1.1");
        let h_session = WinHttpOpen(
            PCWSTR(ua.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h_session.is_null() {
            return None;
        }
        let _ = WinHttpSetTimeouts(h_session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

        let w_host = to_wide(host);
        let port: u16 = if https { 443 } else { 80 };
        let h_conn = WinHttpConnect(h_session, PCWSTR(w_host.as_ptr()), port, 0);
        if h_conn.is_null() {
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let w_verb = to_wide("GET");
        let w_path = to_wide(path);
        let flags = if https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let h_req = WinHttpOpenRequest(
            h_conn,
            PCWSTR(w_verb.as_ptr()),
            PCWSTR(w_path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        );
        if h_req.is_null() {
            let _ = WinHttpCloseHandle(h_conn);
            let _ = WinHttpCloseHandle(h_session);
            return None;
        }

        let headers_wide = if extra_headers.is_empty() { None } else { Some(to_wide(extra_headers)) };
        let hdr_slice = headers_wide.as_ref().map(|v| &v[..v.len() - 1]);
        let ok = WinHttpSendRequest(h_req, hdr_slice, None, 0, 0, 0).is_ok()
            && WinHttpReceiveResponse(h_req, std::ptr::null_mut()).is_ok();

        let mut body = Vec::new();
        if ok {
            loop {
                let mut avail: u32 = 0;
                if WinHttpQueryDataAvailable(h_req, &mut avail).is_err() || avail == 0 {
                    break;
                }
                let start = body.len();
                let to_read = (avail as usize).min(65536);
                body.resize(start + to_read, 0);
                let mut read: u32 = 0;
                if WinHttpReadData(h_req, body[start..].as_mut_ptr() as *mut _, to_read as u32, &mut read).is_err() || read == 0 {
                    body.truncate(start);
                    break;
                }
                body.truncate(start + read as usize);
                if body.len() > 2 * 1024 * 1024 {
                    break;
                }
            }
        }

        let _ = WinHttpCloseHandle(h_req);
        let _ = WinHttpCloseHandle(h_conn);
        let _ = WinHttpCloseHandle(h_session);

        if body.is_empty() { None } else { Some(String::from_utf8_lossy(&body).into_owned()) }
    }
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}
