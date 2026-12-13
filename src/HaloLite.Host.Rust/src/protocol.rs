use serde::{Deserialize, Serialize};
use std::fmt;

pub const VENDOR_ID: u16 = 0x2D99;
pub const PRODUCT_IDS: [u16; 2] = [0xA160, 0xA106];
pub const INTERFACE_NUMBER: u32 = 4;
pub const USAGE_PAGE: u16 = 0xFF14;
pub const USAGE: u16 = 0x01;
pub const PACKET_LENGTH: usize = 64;
pub const DEVICE_TYPE: u8 = 0xED;
pub const MAX_HARDWARE_VOLUME: i32 = 16;
pub const MAX_TEXT_CHARS: usize = 16;
pub const MAX_TEXT_BYTES: usize = 48;

pub const CMD_VOLUME_QUERY: u8 = 0x66;
pub const CMD_VOLUME_SET: u8 = 0x67;
pub const CMD_AMBIENT_QUERY: u8 = 0x6A;
pub const CMD_AMBIENT_SET: u8 = 0x6B;
pub const CMD_TIME_SYNC: u8 = 0x77;
pub const CMD_TEXT_SET: u8 = 0xE8;
pub const CMD_PIXEL_SET: u8 = 0xEF;

pub const AMBIENT_REPETITIONS: usize = 3;
pub const AMBIENT_REPEAT_DELAY_MS: u64 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const DEFAULT_BLUE: Rgb = Rgb { r: 0x66, g: 0xAF, b: 0xFF };

    pub fn parse(hex: &str) -> Option<Self> {
        let s = hex.trim().trim_start_matches('#');
        if s.len() != 6 {
            return None;
        }
        let v = u32::from_str_radix(s, 16).ok()?;
        Some(Rgb {
            r: ((v >> 16) & 0xFF) as u8,
            g: ((v >> 8) & 0xFF) as u8,
            b: (v & 0xFF) as u8,
        })
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TextLayout {
    Left,
    Center,
    Right,
    Stretch,
    ScrollLeftToRight,
    ScrollRightToLeft,
}

impl TextLayout {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "Left" => Some(Self::Left),
            "Center" => Some(Self::Center),
            "Right" => Some(Self::Right),
            "Stretch" => Some(Self::Stretch),
            "ScrollLeftToRight" => Some(Self::ScrollLeftToRight),
            "ScrollRightToLeft" => Some(Self::ScrollRightToLeft),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Scene {
    Clock = 0,
    Game = 1,
    Work = 2,
    Read = 3,
    Cats = 4,
    Dogs = 5,
    Memes = 6,
    Cyber = 7,
    Waves = 8,
}

impl Scene {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "Clock" => Some(Self::Clock),
            "Game" => Some(Self::Game),
            "Work" => Some(Self::Work),
            "Read" => Some(Self::Read),
            "Cats" => Some(Self::Cats),
            "Dogs" => Some(Self::Dogs),
            "Memes" => Some(Self::Memes),
            "Cyber" => Some(Self::Cyber),
            "Waves" => Some(Self::Waves),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AmbientEffect {
    Breathing = 1,
    ColorTide = 2,
    Static = 3,
    Ripple = 4,
    Flow = 5,
    Dynamic = 6,
}

impl AmbientEffect {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "Breathing" => Some(Self::Breathing),
            "ColorTide" => Some(Self::ColorTide),
            "Static" => Some(Self::Static),
            "Ripple" => Some(Self::Ripple),
            "Flow" => Some(Self::Flow),
            "Dynamic" => Some(Self::Dynamic),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AmbientBrightness {
    Low = 0x14,
    Medium = 0x3C,
    High = 0x64,
}

impl AmbientBrightness {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "Low" => Some(Self::Low),
            "Medium" => Some(Self::Medium),
            "High" => Some(Self::High),
            _ => None,
        }
    }
}

pub fn build_packet(command: u8, payload: &[u8]) -> [u8; PACKET_LENGTH] {
    assert!(payload.len() + 7 <= PACKET_LENGTH);
    let mut pkt = [0u8; PACKET_LENGTH];
    pkt[0] = 0x2E;
    pkt[1] = 0xAA;
    pkt[2] = DEVICE_TYPE;
    pkt[3] = command;
    pkt[4] = (payload.len() >> 8) as u8;
    pkt[5] = (payload.len() & 0xFF) as u8;
    pkt[6..6 + payload.len()].copy_from_slice(payload);

    let end = 6 + payload.len();
    let sum: u32 = pkt[1..end].iter().map(|&b| b as u32).sum();
    pkt[end] = (sum & 0xFF) as u8;
    pkt
}

pub fn fits_screen(text: &str) -> bool {
    let mut chars = 0usize;
    let mut bytes = 0usize;
    for ch in text.trim().chars() {
        chars += 1;
        bytes += ch.len_utf8();
        if chars > MAX_TEXT_CHARS || bytes > MAX_TEXT_BYTES {
            return false;
        }
    }
    true
}

pub fn truncate_utf8(text: &str) -> Vec<u8> {
    let mut out = String::new();
    let mut chars = 0usize;
    let mut bytes = 0usize;
    for ch in text.trim().chars() {
        let n = ch.len_utf8();
        if chars + 1 > MAX_TEXT_CHARS || bytes + n > MAX_TEXT_BYTES {
            break;
        }
        out.push(ch);
        chars += 1;
        bytes += n;
    }
    out.into_bytes()
}

pub fn text_packet(text: &str) -> [u8; PACKET_LENGTH] {
    let utf8 = truncate_utf8(text);
    let mut payload = Vec::with_capacity(2 + utf8.len());
    payload.push(0x00);
    payload.push(utf8.len() as u8);
    payload.extend_from_slice(&utf8);
    build_packet(CMD_TEXT_SET, &payload)
}

pub fn text_layout_packet(layout: TextLayout, color: Rgb) -> [u8; PACKET_LENGTH] {
    let (scroll, mode) = match layout {
        TextLayout::Left => (0, 0),
        TextLayout::Center => (0, 1),
        TextLayout::Right => (0, 2),
        TextLayout::Stretch => (0, 3),
        TextLayout::ScrollLeftToRight => (1, 0),
        TextLayout::ScrollRightToLeft => (1, 1),
    };
    build_packet(CMD_PIXEL_SET, &[0x01, color.r, color.g, color.b, 0x00, 0x02, scroll, mode, 0xFF])
}

pub fn scene_packet(scene: Scene, color: Rgb) -> [u8; PACKET_LENGTH] {
    build_packet(CMD_PIXEL_SET, &[0x02, color.r, color.g, color.b, 0x00, 0x01, scene as u8, 0xFF, 0xFF])
}

pub fn screen_color_packet(color: Rgb) -> [u8; PACKET_LENGTH] {
    build_packet(CMD_PIXEL_SET, &[0x03, color.r, color.g, color.b, 0x00, 0x00, 0xFF, 0xFF, 0xFF])
}

pub fn ambient_packet(effect: AmbientEffect, color: Rgb, brightness: AmbientBrightness, speed: u8, zone_id: u8) -> [u8; PACKET_LENGTH] {
    let sp = speed.clamp(1, 10);
    build_packet(CMD_AMBIENT_SET, &[zone_id, effect as u8, color.r, color.g, color.b, brightness as u8, sp])
}

pub fn ambient_power_packet(on: bool) -> [u8; PACKET_LENGTH] {
    build_packet(CMD_AMBIENT_SET, &[0x00, 0x00, 0x00, 0x00, if on { 1 } else { 0 }, 0xFF, 0xFF])
}

pub fn ambient_query_packet() -> [u8; PACKET_LENGTH] {
    build_packet(CMD_AMBIENT_QUERY, &[])
}

pub fn volume_query_packet() -> [u8; PACKET_LENGTH] {
    build_packet(CMD_VOLUME_QUERY, &[])
}

pub fn volume_set_packet(vol: i32) -> [u8; PACKET_LENGTH] {
    build_packet(CMD_VOLUME_SET, &[vol.clamp(0, MAX_HARDWARE_VOLUME) as u8])
}

pub fn time_sync_packet(year: u16, month: u8, day: u8, hour: u8, minute: u8, second: u8) -> [u8; PACKET_LENGTH] {
    build_packet(
        CMD_TIME_SYNC,
        &[
            (year >> 8) as u8,
            (year & 0xFF) as u8,
            month,
            day,
            hour,
            minute,
            second,
            0x00,
            0x01,
        ],
    )
}

pub fn parse_time_sync_ack(report: &[u8]) -> bool {
    parse_response(report, CMD_TIME_SYNC).and_then(|p| p.first().copied()) == Some(0x01)
}

pub fn is_ambient_set(packet: &[u8]) -> bool {
    packet.len() > 3 && packet[0] == 0x2E && packet[1] == 0xAA && packet[2] == DEVICE_TYPE && packet[3] == CMD_AMBIENT_SET
}

pub fn parse_response(report: &[u8], command: u8) -> Option<&[u8]> {
    if report.len() < 7 || report[0] != 0x2F || report[1] != 0xBB || report[2] != 0xEC || report[3] != command {
        return None;
    }
    let len = ((report[4] as usize) << 8) | (report[5] as usize);
    if report.len() < 7 + len {
        return None;
    }
    Some(&report[6..6 + len])
}

pub fn parse_volume(report: &[u8]) -> Option<(i32, i32)> {
    let p = parse_response(report, CMD_VOLUME_QUERY)?;
    if p.len() < 2 {
        return None;
    }
    Some((p[0] as i32, p[1] as i32))
}

pub fn parse_ambient_info(report: &[u8]) -> Option<(u8, Rgb)> {
    let p = parse_response(report, CMD_AMBIENT_QUERY)?;
    if p.len() < 5 {
        return None;
    }
    let zone_id = p[0];
    if p.len() >= 8 {
        let active = p[1];
        let mut fallback = None;
        let mut i = 2;
        while i + 5 < p.len() {
            let eff = p[i];
            let rgb = Rgb { r: p[i + 1], g: p[i + 2], b: p[i + 3] };
            let nonzero = rgb.r != 0 || rgb.g != 0 || rgb.b != 0;
            if eff == active && nonzero {
                return Some((zone_id, rgb));
            }
            if (eff == 1 || eff == 3) && fallback.is_none() && nonzero {
                fallback = Some(rgb);
            }
            i += 6;
        }
        if let Some(fb) = fallback {
            return Some((zone_id, fb));
        }
    }
    Some((zone_id, Rgb { r: p[2], g: p[3], b: p[4] }))
}
