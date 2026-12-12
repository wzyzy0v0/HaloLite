use std::io::Read;
use std::time::Duration;

/// 同步 HTTP GET（ureq + 系统 OpenSSL），接口与 Windows 版 http.rs 对齐，
/// lyrics.rs 可原样复用。代理走环境变量（与 .NET HttpClient 在 Linux 上的行为一致）。

fn host_bypasses_proxy(host: &str) -> bool {
    let host = host.split(':').next().unwrap_or(host).to_lowercase();
    for key in ["NO_PROXY", "no_proxy"] {
        if let Ok(list) = std::env::var(key) {
            for entry in list.split(',') {
                let entry = entry.trim().to_lowercase();
                if entry.is_empty() {
                    continue;
                }
                if entry == "*" || host == entry || host.ends_with(&format!(".{}", entry.trim_start_matches('.'))) {
                    return true;
                }
            }
        }
    }
    false
}

fn agent(https: bool, timeout_ms: i32, host: &str) -> ureq::Agent {
    let timeout = Duration::from_millis(timeout_ms.max(1) as u64);
    let mut builder = ureq::AgentBuilder::new()
        .timeout_connect(timeout)
        .timeout_read(timeout)
        .timeout_write(timeout)
        .user_agent("Mozilla/5.0 (X11; Linux x86_64) HaloLite/1.1");
    // ureq 关掉默认 feature 后不会自动选 TLS 后端，必须显式给 native-tls 连接器；
    // rustls 构建（ARM64 交叉编译用，免 arm64 OpenSSL）走 ureq 内置默认配置。
    #[cfg(feature = "native-tls")]
    if https {
        if let Ok(connector) = ureq::native_tls::TlsConnector::new() {
            builder = builder.tls_connector(std::sync::Arc::new(connector));
        }
    }
    let proxy_env = if https {
        ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
    } else {
        ["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
    };
    for key in proxy_env {
        if host_bypasses_proxy(host) {
            break;
        }
        if let Ok(url) = std::env::var(key) {
            if !url.is_empty() {
                if let Ok(proxy) = ureq::Proxy::new(&url) {
                    builder = builder.proxy(proxy);
                }
                break;
            }
        }
    }
    builder.build()
}

pub fn get_text(https: bool, host: &str, path: &str, extra_headers: &str, timeout_ms: i32) -> Option<String> {
    let scheme = if https { "https" } else { "http" };
    let url = format!("{scheme}://{host}{path}");
    let mut req = agent(https, timeout_ms, host).get(&url);
    for line in extra_headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            req = req.set(k.trim(), v.trim());
        }
    }
    let resp = req.call().ok()?;
    let mut body = String::new();
    resp.into_reader().take(2 * 1024 * 1024).read_to_string(&mut body).ok()?;
    if body.is_empty() { None } else { Some(body) }
}

/// 专辑封面下载（http/https 完整 URL）。
pub fn get_bytes(url: &str, timeout_ms: i32) -> Option<Vec<u8>> {
    let https = url.starts_with("https://");
    let host = url.split("://").nth(1).unwrap_or("").split('/').next().unwrap_or("");
    let resp = agent(https, timeout_ms, host).get(url).call().ok()?;
    let mut body = Vec::new();
    resp.into_reader().take(8 * 1024 * 1024).read_to_end(&mut body).ok()?;
    if body.is_empty() { None } else { Some(body) }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要外网，手动验证 TLS 链路时运行（本机 VM 的带认证出口代理与 ureq CONNECT 不兼容，此处会失败；直连/Clash 环境正常）"]
    fn https_get_works() {
        let body = get_text(true, "example.com", "/", "", 8000).expect("https GET 失败");
        assert!(body.contains("Example Domain"));
    }

    #[test]
    #[ignore = "本地 HTTPS 服务验证：设 HALOLITE_TEST_HTTPS_ADDR=127.0.0.1:端口 且 SSL_CERT_FILE 指向测试 CA"]
    fn https_local_server() {
        let addr = std::env::var("HALOLITE_TEST_HTTPS_ADDR").expect("未设 HALOLITE_TEST_HTTPS_ADDR");
        let body = get_text(true, &addr, "/", "", 8000).expect("本地 https GET 失败");
        assert!(body.contains("halolite-test"));
    }
}
