use crate::protocol::{self, AmbientBrightness, AmbientEffect, Rgb, Scene, TextLayout, PACKET_LENGTH};
use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::thread;
use std::time::Duration;
use windows::core::{GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CR_SUCCESS,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HidD_FreePreparsedData, HidD_GetHidGuid, HidD_GetPreparsedData, HidD_GetProductString,
    HidP_GetCaps, HIDP_CAPS, HIDP_STATUS_SUCCESS, PHIDP_PREPARSED_DATA,
};
use windows::Win32::Foundation::{CloseHandle, ERROR_IO_PENDING, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

pub struct HaloDevice {
    handle: HANDLE,
    pub product: String,
    out_len: usize,
    in_len: usize,
    pub ambient_zone_id: Option<u8>,
}

unsafe impl Send for HaloDevice {}

impl Drop for HaloDevice {
    fn drop(&mut self) {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_invalid() {
            unsafe { let _ = CloseHandle(self.handle); }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

fn list_hid_paths() -> Vec<String> {
    unsafe {
        let guid: GUID = HidD_GetHidGuid();
        for _ in 0..3 {
            let mut len: u32 = 0;
            if CM_Get_Device_Interface_List_SizeW(&mut len, &guid, PCWSTR::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS || len <= 1 {
                return Vec::new();
            }
            let mut buf = vec![0u16; len as usize];
            if CM_Get_Device_Interface_ListW(&guid, PCWSTR::null(), &mut buf, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != CR_SUCCESS {
                continue;
            }
            let s = String::from_utf16_lossy(&buf);
            return s.split('\0').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect();
        }
        Vec::new()
    }
}

fn is_halo_path(lower: &str) -> bool {
    let mi = format!("&mi_{:02}", protocol::INTERFACE_NUMBER);
    if !lower.contains(&mi) {
        return false;
    }
    protocol::PRODUCT_IDS.iter().any(|pid| {
        lower.contains(&format!("vid_{:04x}&pid_{:04x}", protocol::VENDOR_ID, pid))
    })
}

impl HaloDevice {
    pub fn try_open() -> Option<Self> {
        for path in list_hid_paths() {
            let lower = path.to_ascii_lowercase();
            if !is_halo_path(&lower) {
                continue;
            }
            let wide = to_wide(&path);
            let handle = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    (FILE_GENERIC_READ | FILE_GENERIC_WRITE).0,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    None,
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    HANDLE::default(),
                )
            };
            let Ok(handle) = handle else { continue; };
            if handle == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut preparsed = PHIDP_PREPARSED_DATA::default();
            let ok = unsafe { HidD_GetPreparsedData(handle, &mut preparsed) };
            if !ok.as_bool() {
                unsafe { let _ = CloseHandle(handle); }
                continue;
            }
            let mut caps = HIDP_CAPS::default();
            let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
            unsafe { let _ = HidD_FreePreparsedData(preparsed); }

            if status != HIDP_STATUS_SUCCESS
                || caps.UsagePage != protocol::USAGE_PAGE
                || caps.Usage != protocol::USAGE
                || caps.OutputReportByteLength == 0
            {
                unsafe { let _ = CloseHandle(handle); }
                continue;
            }

            let mut pbuf = [0u16; 128];
            let product = unsafe {
                if HidD_GetProductString(handle, pbuf.as_mut_ptr() as *mut _, 256).as_bool() {
                    let nul = pbuf.iter().position(|&c| c == 0).unwrap_or(pbuf.len());
                    String::from_utf16_lossy(&pbuf[..nul])
                } else {
                    "花再 Halo PixelBar".to_string()
                }
            };

            return Some(Self {
                handle,
                product,
                out_len: caps.OutputReportByteLength as usize,
                in_len: (caps.InputReportByteLength as usize).max(PACKET_LENGTH),
                ambient_zone_id: None,
            });
        }
        None
    }

    fn write_raw(&self, packet: &[u8]) -> Result<(), String> {
        let mut buf = vec![0u8; self.out_len];
        let copy_len = packet.len().min(self.out_len);
        buf[..copy_len].copy_from_slice(&packet[..copy_len]);

        unsafe {
            let ev = CreateEventW(None, true, false, PCWSTR::null()).map_err(|e| e.to_string())?;
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let mut written = 0u32;
            let res = WriteFile(self.handle, Some(&buf), Some(&mut written), Some(&mut ov));
            let final_res = match res {
                Ok(()) => Ok(()),
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    if WaitForSingleObject(ev, 1000) == WAIT_OBJECT_0 {
                        GetOverlappedResult(self.handle, &ov, &mut written, false).map_err(|e| e.to_string())
                    } else {
                        let _ = CancelIoEx(self.handle, Some(&ov));
                        Err("HID write timeout".to_string())
                    }
                }
                Err(e) => Err(format!("HID write failed: {e}")),
            };
            let _ = CloseHandle(ev);
            final_res
        }
    }

    fn read_raw(&self, timeout_ms: u32) -> Result<Option<Vec<u8>>, String> {
        let mut buf = vec![0u8; self.in_len];
        unsafe {
            let ev = CreateEventW(None, true, false, PCWSTR::null()).map_err(|e| e.to_string())?;
            let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
            let mut read = 0u32;
            let res = ReadFile(self.handle, Some(&mut buf), Some(&mut read), Some(&mut ov));
            let final_res = match res {
                Ok(()) => {
                    buf.truncate(read as usize);
                    Ok(Some(buf))
                }
                Err(e) if e.code() == ERROR_IO_PENDING.to_hresult() => {
                    if WaitForSingleObject(ev, timeout_ms) == WAIT_OBJECT_0 {
                        GetOverlappedResult(self.handle, &ov, &mut read, false).map_err(|e| e.to_string())?;
                        buf.truncate(read as usize);
                        Ok(Some(buf))
                    } else {
                        let _ = CancelIoEx(self.handle, Some(&ov));
                        Ok(None)
                    }
                }
                Err(e) => Err(format!("HID read failed: {e}")),
            };
            let _ = CloseHandle(ev);
            final_res
        }
    }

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

    pub fn query(&self, packet: &[u8; PACKET_LENGTH], timeout_ms: u32) -> Result<Option<Vec<u8>>, String> {
        let cmd = packet[3];
        self.write_raw(packet)?;
        let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms as u64);
        for _ in 0..64 {
            let rem = deadline.saturating_duration_since(std::time::Instant::now()).as_millis() as u32;
            if rem == 0 {
                break;
            }
            let Some(resp) = self.read_raw(rem)? else { return Ok(None); };
            if protocol::parse_response(&resp, cmd).is_some() {
                return Ok(Some(resp));
            }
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
        self.send(&[
            protocol::screen_color_packet(color),
            protocol::text_layout_packet(layout, color),
            protocol::text_packet(text),
        ])
    }

    pub fn sync_time(&self) -> Result<(bool, String), String> {
        let st = unsafe { GetLocalTime() };
        let pkt = protocol::time_sync_packet(
            st.wYear,
            st.wMonth as u8,
            st.wDay as u8,
            st.wHour as u8,
            st.wMinute as u8,
            st.wSecond as u8,
        );
        let time_str = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond
        );
        let ack = self.query(&pkt, 1000)?.map(|r| protocol::parse_time_sync_ack(&r)).unwrap_or(false);
        Ok((ack, time_str))
    }
}
