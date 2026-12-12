use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;

// GUI 配置：与守护进程共用 ~/.config/halolite/config.json（camelCase 全量字段）。
// 保存时保留文件里不认识的字段，与守护进程 config.rs 行为一致。

#[derive(Debug, Clone)]
pub struct Config {
    pub text_color: String,
    pub ambient_color: String,
    pub preferred_player: Option<String>,
    pub offset_ms: i32,
    pub sync_ambient_with_album_color: bool,
    pub sync_screen_with_album_color: bool,
    pub show_title_when_no_lyrics: bool,
    pub push_enabled: bool,
    pub lyric_layout: String,
    pub restore_scene: String,
    pub restore_delay_sec: Option<f64>,
    pub album_ambient_effect: String,
    pub album_ambient_brightness: String,
    pub album_ambient_speed: i32,
    pub ambient_effect: String,
    pub ambient_brightness: String,
    pub ambient_speed: i32,
    pub ambient_enabled: bool,
    raw: Map<String, Value>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            text_color: "#66AFFF".into(),
            ambient_color: "#66AFFF".into(),
            preferred_player: None,
            offset_ms: 0,
            sync_ambient_with_album_color: true,
            sync_screen_with_album_color: false,
            show_title_when_no_lyrics: true,
            push_enabled: true,
            lyric_layout: "Center".into(),
            restore_scene: "Clock".into(),
            restore_delay_sec: Some(5.0),
            album_ambient_effect: "Breathing".into(),
            album_ambient_brightness: "Medium".into(),
            album_ambient_speed: 5,
            ambient_effect: "Breathing".into(),
            ambient_brightness: "Medium".into(),
            ambient_speed: 5,
            ambient_enabled: true,
            raw: Map::new(),
        }
    }
}

fn xdg_dir(env_key: &str, fallback: &str) -> PathBuf {
    if let Some(v) = std::env::var_os(env_key).filter(|v| !v.is_empty()) {
        return PathBuf::from(v);
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(fallback)
}

impl Config {
    pub fn config_path() -> PathBuf {
        xdg_dir("XDG_CONFIG_HOME", ".config").join("halolite").join("config.json")
    }

    pub fn cache_dir() -> PathBuf {
        xdg_dir("XDG_CACHE_HOME", ".cache").join("halolite").join("lyrics")
    }

    pub fn load() -> Self {
        let mut c = Self::default();
        let Ok(text) = fs::read_to_string(Self::config_path()) else { return c };
        let clean = text.trim_start_matches('\u{FEFF}');
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(clean) else { return c };
        c.raw = map;
        let r = &c.raw;
        let s = |k: &str| r.get(k).and_then(|v| v.as_str()).map(|v| v.to_string());
        let b = |k: &str| r.get(k).and_then(|v| v.as_bool());
        let i = |k: &str| r.get(k).and_then(|v| v.as_i64()).map(|v| v as i32);
        if let Some(v) = s("textColor").filter(|v| parse_hex(v).is_some()) { c.text_color = v; }
        if let Some(v) = s("ambientColor").filter(|v| parse_hex(v).is_some()) { c.ambient_color = v; }
        if let Some(v) = r.get("preferredPlayer") { c.preferred_player = v.as_str().map(|v| v.to_string()); }
        if let Some(v) = i("offsetMs") { c.offset_ms = v; }
        if let Some(v) = b("syncAmbientWithAlbumColor") { c.sync_ambient_with_album_color = v; }
        if let Some(v) = b("syncScreenWithAlbumColor") { c.sync_screen_with_album_color = v; }
        if let Some(v) = b("showTitleWhenNoLyrics") { c.show_title_when_no_lyrics = v; }
        if let Some(v) = b("pushEnabled") { c.push_enabled = v; }
        if let Some(v) = s("lyricLayout") { c.lyric_layout = v; }
        if let Some(v) = s("restoreScene") { c.restore_scene = v; }
        if let Some(v) = r.get("restoreDelaySec") {
            c.restore_delay_sec = v.as_f64().filter(|v| *v > 0.0);
        }
        if let Some(v) = s("albumAmbientEffect") { c.album_ambient_effect = v; }
        if let Some(v) = s("albumAmbientBrightness") { c.album_ambient_brightness = v; }
        if let Some(v) = i("albumAmbientSpeed") { c.album_ambient_speed = v; }
        if let Some(v) = s("ambientEffect") { c.ambient_effect = v; }
        if let Some(v) = s("ambientBrightness") { c.ambient_brightness = v; }
        if let Some(v) = i("ambientSpeed") { c.ambient_speed = v; }
        if let Some(v) = b("ambientEnabled") { c.ambient_enabled = v; }
        c
    }

    pub fn save(&mut self) {
        let mut map = self.raw.clone();
        let mut set = |k: &str, v: Value| { map.insert(k.to_string(), v); };
        set("textColor", Value::String(self.text_color.clone()));
        set("ambientColor", Value::String(self.ambient_color.clone()));
        set("preferredPlayer", self.preferred_player.clone().map(Value::String).unwrap_or(Value::Null));
        set("offsetMs", Value::from(self.offset_ms));
        set("syncAmbientWithAlbumColor", Value::Bool(self.sync_ambient_with_album_color));
        set("syncScreenWithAlbumColor", Value::Bool(self.sync_screen_with_album_color));
        set("showTitleWhenNoLyrics", Value::Bool(self.show_title_when_no_lyrics));
        set("pushEnabled", Value::Bool(self.push_enabled));
        set("lyricLayout", Value::String(self.lyric_layout.clone()));
        set("restoreScene", Value::String(self.restore_scene.clone()));
        set("restoreDelaySec", self.restore_delay_sec.map(Value::from).unwrap_or(Value::Null));
        set("albumAmbientEffect", Value::String(self.album_ambient_effect.clone()));
        set("albumAmbientBrightness", Value::String(self.album_ambient_brightness.clone()));
        set("albumAmbientSpeed", Value::from(self.album_ambient_speed));
        set("ambientEffect", Value::String(self.ambient_effect.clone()));
        set("ambientBrightness", Value::String(self.ambient_brightness.clone()));
        set("ambientSpeed", Value::from(self.ambient_speed));
        set("ambientEnabled", Value::Bool(self.ambient_enabled));
        if let Some(dir) = Self::config_path().parent() {
            let _ = fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(&Value::Object(map.clone())) {
            if fs::write(Self::config_path(), json).is_ok() {
                self.raw = map;
            }
        }
    }
}

/// 解析 #RRGGBB（可省略 #），返回 (r, g, b) 0-255。
pub fn parse_hex(s: &str) -> Option<(u8, u8, u8)> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some((
        u8::from_str_radix(&h[0..2], 16).ok()?,
        u8::from_str_radix(&h[2..4], 16).ok()?,
        u8::from_str_radix(&h[4..6], 16).ok()?,
    ))
}

pub fn to_hex(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}
