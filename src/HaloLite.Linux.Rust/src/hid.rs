use crate::protocol::{self, AmbientBrightness, AmbientEffect, Rgb, Scene, TextLayout, PACKET_LENGTH};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

// ---- HID 报告描述符解析（支持多顶层 Collection，移植自 .NET 版 ReportDescriptor.cs） ----
// 花再 A160 的控制节点 hidraw 描述符里有两个顶层 Collection：先是 UsagePage 0xFF13 的
// 厂商接口，最后才是协议用的 0xFF14（输出 Report ID 0x2E、63 字节数据 + 1 字节 ID = 64）。
// 必须按 Collection 分别统计输出报告长度；多媒体按键接口是 UsagePage 0x0C，要排除。

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollectionInfo {
    pub usage_page: u16,
    pub usage: u16,
    /// 输出报告总字节数（含报告 ID 前缀）；无输出报告时为 0。
    pub output_report_bytes: usize,
}

pub fn parse_collections(desc: &[u8]) -> Vec<CollectionInfo> {
    let mut result = Vec::new();
    let mut usage_page: u16 = 0;
    let mut pending_usage: u16 = 0;
    let mut has_pending_usage = false;
    let mut report_size: i64 = 0;
    let mut report_count: i64 = 0;
    let mut current_report_id: Option<u8> = None;

    // Collection 栈帧：进入时的 Page/Usage + 各 Report ID 的输出位计数
    struct Frame {
        page: u16,
        usage: u16,
        out_bits: HashMap<u8, i64>,
        first_report_id: u8,
    }
    let mut stack: Vec<Frame> = Vec::new();

    let mut i = 0usize;
    while i < desc.len() {
        let b = desc[i];
        if b == 0xFE {
            // 长条目：FE len tag ...
            if i + 2 >= desc.len() { break; }
            i += 3 + desc[i + 1] as usize;
            continue;
        }
        let size_code = b & 0x03;
        let size = if size_code == 3 { 4 } else { size_code as usize };
        let typ = (b >> 2) & 0x03; // 0=Main 1=Global 2=Local
        let tag = (b >> 4) & 0x0F;
        if i + 1 + size > desc.len() { break; }
        let mut value: i64 = 0;
        for k in 0..size {
            value |= (desc[i + 1 + k] as i64) << (8 * k);
        }

        match typ {
            1 => {
                // Global
                match tag {
                    0x0 => usage_page = value as u16,
                    0x7 => report_size = value,
                    0x8 => current_report_id = Some(value as u8),
                    0x9 => report_count = value,
                    _ => {}
                }
            }
            2 => {
                // Local
                if tag == 0x0 && !has_pending_usage {
                    pending_usage = value as u16;
                    has_pending_usage = true;
                }
            }
            0 => {
                // Main
                match tag {
                    0xA => {
                        // Collection
                        stack.push(Frame {
                            page: usage_page,
                            usage: if has_pending_usage { pending_usage } else { 0 },
                            out_bits: HashMap::new(),
                            first_report_id: current_report_id.unwrap_or(0),
                        });
                    }
                    0xC => {
                        // End Collection
                        if let Some(frame) = stack.pop() {
                            if stack.is_empty() {
                                let bytes = frame
                                    .out_bits
                                    .values()
                                    .map(|bits| (bits / 8 + 1) as usize) // +1 为报告 ID 前缀
                                    .max()
                                    .unwrap_or(0);
                                result.push(CollectionInfo {
                                    usage_page: frame.page,
                                    usage: frame.usage,
                                    output_report_bytes: bytes,
                                });
                            }
                        }
                    }
                    0x9 => {
                        // Output
                        if let Some(frame) = stack.last_mut() {
                            let id = current_report_id.unwrap_or(frame.first_report_id);
                            *frame.out_bits.entry(id).or_insert(0) += report_size * report_count;
                        }
                    }
                    _ => {}
                }
                // Main 条目会消耗 Local 状态
                has_pending_usage = false;
                pending_usage = 0;
            }
            _ => {}
        }
        i += 1 + size;
    }
    result
}

/// 取目标 Usage Page / Usage 的 Collection；没有返回 None。
pub fn parse_target(desc: &[u8], target_page: u16, target_usage: u16) -> Option<CollectionInfo> {
    parse_collections(desc)
        .into_iter()
        .find(|c| c.usage_page == target_page && c.usage == target_usage && c.output_report_bytes > 0)
}

// ---- 设备发现（sysfs） ----

pub struct Candidate {
    pub device_path: PathBuf,
    pub sys_path: PathBuf,
    pub vid: u32,
    pub pid: u32,
    pub collections: Vec<CollectionInfo>,
    pub target: Option<CollectionInfo>,
    pub descriptor_error: Option<String>,
}

fn sysfs_root() -> PathBuf {
    // 测试钩子：允许用伪造 sysfs 验证 probe/解析逻辑（真机不设此变量）。
    std::env::var_os("HALOLITE_SYSFS_HIDRAW_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/sys/class/hidraw"))
}

fn dev_root() -> PathBuf {
    std::env::var_os("HALOLITE_DEV_ROOT").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/dev"))
}

/// 流式读完一个文件（sysfs 属性文件长度不可信，不能按 metadata 长度读）。
fn read_all_robust(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = f.read(&mut chunk)?;
        if n == 0 { break; }
        buf.extend_from_slice(&chunk[..n]);
    }
    Ok(buf)
}

/// 枚举所有花再 HID 接口（诊断用，不过滤 UsagePage），按节点名排序保证输出稳定。
pub fn enumerate() -> Vec<Candidate> {
    let root = sysfs_root();
    let mut entries: Vec<PathBuf> = match std::fs::read_dir(&root) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(_) => return Vec::new(),
    };
    entries.sort();

    let mut out = Vec::new();
    for sys_path in entries {
        let uevent_path = sys_path.join("device").join("uevent");
        let Ok(uevent) = std::fs::read_to_string(&uevent_path) else { continue; };
        let (mut vid, mut pid) = (0u32, 0u32);
        for line in uevent.lines() {
            // HID_ID=0003:00002D99:0000A160（bus:vid:pid，各 8 位十六进制）
            if let Some(rest) = line.strip_prefix("HID_ID=") {
                let parts: Vec<&str> = rest.split(':').collect();
                if parts.len() == 3 {
                    vid = u32::from_str_radix(parts[1], 16).unwrap_or(0);
                    pid = u32::from_str_radix(parts[2], 16).unwrap_or(0);
                }
            }
        }
        if vid != protocol::VENDOR_ID as u32 || !protocol::PRODUCT_IDS.contains(&(pid as u16)) {
            continue;
        }

        let desc_path = sys_path.join("device").join("report_descriptor");
        let (collections, target, descriptor_error) = match read_all_robust(&desc_path) {
            Ok(bytes) => {
                let collections = parse_collections(&bytes);
                let target = parse_target(&bytes, protocol::USAGE_PAGE, protocol::USAGE);
                let err = if collections.is_empty() {
                    Some("描述符为空或无法解析".to_string())
                } else {
                    None
                };
                (collections, target, err)
            }
            Err(e) => (Vec::new(), None, Some(format!("{}: {e}", e.kind()))),
        };

        let name = sys_path.file_name().unwrap_or_default().to_os_string();
        out.push(Candidate {
            device_path: dev_root().join(name),
            sys_path,
            vid,
            pid,
            collections,
            target,
            descriptor_error,
        });
    }
    out
}

/// 诊断输出，与 .NET 版 probe 逐字一致。
pub fn probe_lines() -> Vec<String> {
    enumerate()
        .iter()
        .map(|c| {
            let path = c.device_path.display();
            if let Some(t) = c.target {
                format!("{path}  VID={:04X} PID={:04X}  UsagePage=0x{:04X} Usage=0x{:02X} Out={}",
                    c.vid, c.pid, t.usage_page, t.usage, t.output_report_bytes)
            } else if !c.collections.is_empty() {
                let pages: Vec<String> = c.collections.iter().map(|x| format!("0x{:04X}", x.usage_page)).collect();
                format!("{path}  VID={:04X} PID={:04X}  无 0xFF14 控制接口（Collection: {}）",
                    c.vid, c.pid, pages.join(", "))
            } else {
                format!("{path}  VID={:04X} PID={:04X}  描述符不可读（{}）",
                    c.vid, c.pid, c.descriptor_error.as_deref().unwrap_or("未知原因"))
            }
        })
        .collect()
}

fn read_product_name(sys_path: &Path) -> String {
    // 从 hidraw 的 sysfs 路径逐级向上找 USB 设备的 product 文件。
    let mut dir = sys_path.join("device");
    for _ in 0..8 {
        let f = dir.join("product");
        if let Ok(text) = std::fs::read_to_string(&f) {
            let name = text.trim().to_string();
            if !name.is_empty() {
                return name;
            }
        }
        if !dir.pop() { break; }
    }
    "Halo PixelBar".to_string()
}

// ---- 设备 IO ----

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    NotFound,
    PermissionDenied,
}

pub struct HaloDevice {
    file: File,
    pub path: String,
    pub product: String,
    out_len: usize,
    in_len: usize,
    /// 氛围灯区段 ID（A160=0x20，A106=0x13），首次设置氛围灯时由 0x6A 查询自动探测。
    pub ambient_zone_id: Option<u8>,
}

impl HaloDevice {
    /// 打开第一个匹配 UsagePage/Usage 的 Halo 控制接口。
    pub fn try_open() -> Result<Self, OpenError> {
        let candidates = enumerate();
        // 首选：描述符明确含 0xFF14/0x01 控制 Collection 的节点，用其真实输出报告长度。
        for c in &candidates {
            if let Some(d) = c.target {
                if d.output_report_bytes == 0 { continue; }
                match Self::open_candidate(c, d.output_report_bytes) {
                    Ok(dev) => return Ok(dev),
                    Err(OpenError::PermissionDenied) => return Err(OpenError::PermissionDenied),
                    Err(OpenError::NotFound) => continue,
                }
            }
        }
        // 兜底：描述符读不到/解析不出时，按协议固定 64 字节报告逐个试开
        //（控制 Collection 与厂商 Collection 共用同一 hidraw 节点，靠 Report ID 0x2E 区分）。
        for c in &candidates {
            if c.target.is_some() { continue; }
            match Self::open_candidate(c, PACKET_LENGTH) {
                Ok(dev) => return Ok(dev),
                Err(OpenError::PermissionDenied) => return Err(OpenError::PermissionDenied),
                Err(OpenError::NotFound) => continue,
            }
        }
        Err(OpenError::NotFound)
    }

    fn open_candidate(c: &Candidate, output_length: usize) -> Result<Self, OpenError> {
        let product = read_product_name(&c.sys_path);
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&c.device_path)
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::PermissionDenied {
                    // 权限不足（udev 规则未装）不吞掉，交给上层给出明确提示。
                    OpenError::PermissionDenied
                } else {
                    OpenError::NotFound
                }
            })?;
        Ok(Self {
            file,
            path: c.device_path.display().to_string(),
            product,
            out_len: output_length,
            in_len: output_length.max(PACKET_LENGTH),
            ambient_zone_id: None,
        })
    }

    fn write_raw(&self, packet: &[u8]) -> Result<(), String> {
        let mut buf = vec![0u8; self.out_len];
        let copy_len = packet.len().min(self.out_len);
        buf[..copy_len].copy_from_slice(&packet[..copy_len]);
        (&self.file).write_all(&buf).map_err(|e| format!("HID 写入失败: {e}"))
    }

    fn read_raw(&self, timeout_ms: u32) -> Result<Option<Vec<u8>>, String> {
        let fd = self.file.as_raw_fd();
        let mut pfd = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let ret = unsafe { libc::poll(&mut pfd, 1, timeout_ms as i32) };
        if ret < 0 {
            let e = std::io::Error::last_os_error();
            if e.kind() == std::io::ErrorKind::Interrupted {
                return Ok(None);
            }
            return Err(format!("HID 读取失败: {e}"));
        }
        if ret == 0 {
            return Ok(None);
        }
        if pfd.revents & (libc::POLLERR | libc::POLLHUP) != 0 && pfd.revents & libc::POLLIN == 0 {
            return Err("HID 读取失败: 设备已断开".to_string());
        }
        let mut buf = vec![0u8; self.in_len];
        let n = (&self.file).read(&mut buf).map_err(|e| format!("HID 读取失败: {e}"))?;
        buf.truncate(n);
        Ok(Some(buf))
    }

    /// 依次写入报文；氛围灯命令按协议自动连发 3 次、间隔 30ms。
    pub fn send(&self, packets: &[[u8; PACKET_LENGTH]]) -> Result<(), String> {
        for pkt in packets {
            let reps = if protocol::is_ambient_set(pkt) { protocol::AMBIENT_REPETITIONS } else { 1 };
            for i in 0..reps {
                self.write_raw(pkt)?;
                if i + 1 < reps {
                    thread::sleep(Duration::from_millis(protocol::AMBIENT_REPEAT_DELAY_MS));
                }
            }
        }
        Ok(())
    }

    /// 发送查询并等待对应命令字的响应帧；超时返回 None。
    pub fn query(&self, packet: &[u8; PACKET_LENGTH], timeout_ms: u32) -> Result<Option<Vec<u8>>, String> {
        let cmd = packet[3];
        self.write_raw(packet)?;
        let deadline = Instant::now() + Duration::from_millis(timeout_ms as u64);
        for _ in 0..64 {
            let rem = deadline.saturating_duration_since(Instant::now()).as_millis() as u32;
            if rem == 0 { break; }
            let Some(resp) = self.read_raw(rem)? else { return Ok(None); };
            if protocol::parse_response(&resp, cmd).is_some() {
                return Ok(Some(resp));
            }
            // 其它无关的输入报告，继续读
        }
        Ok(None)
    }

    pub fn get_volume(&self) -> Result<Option<(i32, i32)>, String> {
        let Some(resp) = self.query(&protocol::volume_query_packet(), 1000)? else { return Ok(None); };
        Ok(protocol::parse_volume(&resp))
    }

    pub fn set_volume(&self, vol: i32) -> Result<bool, String> {
        self.send(&[protocol::volume_set_packet(vol)])?;
        Ok(self.get_volume()?.map(|(_, cur)| cur == vol).unwrap_or(false))
    }

    pub fn get_ambient_info(&mut self) -> Result<Option<(u8, Rgb)>, String> {
        let Some(resp) = self.query(&protocol::ambient_query_packet(), 1000)? else { return Ok(None); };
        let info = protocol::parse_ambient_info(&resp);
        if let Some((zone, _)) = info {
            self.ambient_zone_id = Some(zone);
        }
        Ok(info)
    }

    pub fn set_ambient(&mut self, effect: AmbientEffect, color: Rgb, brightness: AmbientBrightness, speed: u8) -> Result<(), String> {
        let zone = match self.ambient_zone_id {
            Some(z) => z,
            None => self.get_ambient_info()?.map(|(z, _)| z).unwrap_or(0x20),
        };
        self.send(&[protocol::ambient_packet(effect, color, brightness, speed, zone)])
    }

    pub fn set_ambient_power(&self, on: bool) -> Result<(), String> {
        self.send(&[protocol::ambient_power_packet(on)])
    }

    pub fn set_scene(&self, scene: Scene, color: Rgb) -> Result<(), String> {
        self.send(&[protocol::scene_packet(scene, color)])
    }

    pub fn set_screen_color(&self, color: Rgb) -> Result<(), String> {
        self.send(&[protocol::screen_color_packet(color)])
    }

    pub fn show_text(&self, text: &str, layout: TextLayout, color: Rgb) -> Result<(), String> {
        // ScreenColor 先行（v1.0.2 协议修正）：文字颜色由它单独控制，只发布局包不变色。
        self.send(&[
            protocol::screen_color_packet(color),
            protocol::text_layout_packet(layout, color),
            protocol::text_packet(text),
        ])
    }

    /// 读取氛围灯当前 RGB（sync 命令用）。
    pub fn get_ambient_color(&mut self) -> Result<Option<Rgb>, String> {
        Ok(self.get_ambient_info()?.map(|(_, rgb)| rgb))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 用户 A160 真机描述符（2026-12-10 虚拟机实测抓取）
    const HIDRAW1: &[u8] = &[
        0x05, 0x0C, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x25, 0x01, 0x09, 0xE9, 0x09, 0xEA, 0x09, 0xE2,
        0x09, 0xCD, 0x09, 0xB5, 0x09, 0xB6, 0x09, 0xB3, 0x09, 0xB7, 0x75, 0x01, 0x95, 0x08, 0x81, 0x42,
        0xC0,
    ];
    const HIDRAW2: &[u8] = &[
        0x06, 0x13, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x85, 0x06, 0x09, 0x00,
        0x75, 0x08, 0x95, 0x3D, 0x91, 0x02, 0x85, 0x07, 0x09, 0x00, 0x75, 0x08, 0x95, 0x3D, 0x81, 0x02,
        0xC0, 0x06, 0x14, 0xFF, 0x09, 0x01, 0xA1, 0x01, 0x15, 0x00, 0x26, 0xFF, 0x00, 0x85, 0x2E, 0x09,
        0x00, 0x75, 0x08, 0x95, 0x3F, 0x91, 0x02, 0x85, 0x2F, 0x09, 0x00, 0x75, 0x08, 0x95, 0x3F, 0x81,
        0x02, 0xC0,
    ];

    #[test]
    fn consumer_interface_has_no_control_collection() {
        let cols = parse_collections(HIDRAW1);
        assert_eq!(cols.len(), 1);
        assert_eq!(cols[0].usage_page, 0x000C);
        assert_eq!(cols[0].output_report_bytes, 0);
        assert!(parse_target(HIDRAW1, 0xFF14, 0x01).is_none());
    }

    #[test]
    fn dual_collection_picks_ff14_with_64_byte_output() {
        let cols = parse_collections(HIDRAW2);
        assert_eq!(cols.len(), 2);
        assert_eq!(cols[0].usage_page, 0xFF13);
        assert_eq!(cols[0].output_report_bytes, 62);
        assert_eq!(cols[1].usage_page, 0xFF14);
        assert_eq!(cols[1].usage, 0x01);
        assert_eq!(cols[1].output_report_bytes, 64);
        let target = parse_target(HIDRAW2, 0xFF14, 0x01).unwrap();
        assert_eq!(target.output_report_bytes, 64);
    }
}
