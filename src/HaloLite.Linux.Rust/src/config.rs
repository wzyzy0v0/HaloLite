use crate::protocol::{AmbientBrightness, AmbientEffect, Rgb, Scene, TextLayout};
use serde_json::{Map, Value};
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

/// Linux 版配置：与 .NET 版 GUI/CLI 共用 ~/.config/halolite/config.json（camelCase 字段）。
/// GUI 读写全量字段、旧 CLI 只读子集；本实现读写全量，且保存时保留文件里不认识的字段，
/// 避免守护进程回写（改偏移/同步颜色）时把 GUI 的设置冲掉。
#[derive(Debug, Clone)]
pub struct AppSettings {
    pub text_color_hex: String,
    pub ambient_color_hex: String,
    pub preferred_app_id: Option<String>,
    pub offset_ms: i32,
    pub sync_ambient_with_album_color: bool,
    pub sync_screen_with_album_color: bool,
    pub show_title_when_no_lyrics: bool,
    pub push_enabled: bool,
    pub lyric_layout: TextLayout,
    pub restore_scene: Scene,
    /// 暂停后切回场景的延迟；None 表示不切回（config 里 restoreDelaySec 为 null）。
    pub restore_delay: Option<Duration>,
    pub album_ambient_effect: AmbientEffect,
    pub album_ambient_brightness: AmbientBrightness,
    pub album_ambient_speed: i32,
    pub ambient_effect: AmbientEffect,
    pub ambient_brightness: AmbientBrightness,
    pub ambient_speed: i32,
    pub ambient_enabled: bool,
    /// 原始 JSON 对象，保存时在此基础上合并已知字段，保留未知字段。
    raw: Map<String, Value>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            text_color_hex: "#66AFFF".to_string(),
            ambient_color_hex: "#66AFFF".to_string(),
            preferred_app_id: None,
            offset_ms: 0,
            sync_ambient_with_album_color: true,
            sync_screen_with_album_color: false,
            show_title_when_no_lyrics: true,
            push_enabled: true,
            lyric_layout: TextLayout::Center,
            restore_scene: Scene::Clock,
            restore_delay: Some(Duration::from_secs(5)),
            album_ambient_effect: AmbientEffect::Breathing,
            album_ambient_brightness: AmbientBrightness::Medium,
            album_ambient_speed: 5,
            ambient_effect: AmbientEffect::Breathing,
            ambient_brightness: AmbientBrightness::Medium,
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

impl AppSettings {
    pub fn config_dir() -> PathBuf {
        xdg_dir("XDG_CONFIG_HOME", ".config").join("halolite")
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    /// 歌词缓存目录，与 .NET 版一致：$XDG_CACHE_HOME/halolite/lyrics。
    pub fn cache_dir() -> PathBuf {
        xdg_dir("XDG_CACHE_HOME", ".cache").join("halolite").join("lyrics")
    }

    /// IPC socket 路径：$XDG_RUNTIME_DIR/halolite/ipc.sock，无运行时目录时退到 /tmp。
    pub fn ipc_socket_path() -> PathBuf {
        if let Some(rt) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
            return PathBuf::from(rt).join("halolite").join("ipc.sock");
        }
        let uid = unsafe { libc::getuid() };
        std::env::temp_dir().join(format!("halolite-{uid}")).join("ipc.sock")
    }

    pub fn load() -> Self {
        let mut s = Self::default();
        let Ok(text) = fs::read_to_string(Self::config_path()) else { return s; };
        let clean = text.trim_start_matches('\u{FEFF}');
        let Ok(Value::Object(map)) = serde_json::from_str::<Value>(clean) else { return s; };
        s.raw = map;
        s.apply_raw();
        s
    }

    fn apply_raw(&mut self) {
        let r = &self.raw;
        let get_str = |k: &str| r.get(k).and_then(|v| v.as_str());
        let get_bool = |k: &str| r.get(k).and_then(|v| v.as_bool());
        let get_i32 = |k: &str| r.get(k).and_then(|v| v.as_i64()).map(|v| v as i32);

        if let Some(v) = get_str("textColor").filter(|v| Rgb::parse(v).is_some()) {
            self.text_color_hex = v.to_string();
        }
        if let Some(v) = get_str("ambientColor").filter(|v| Rgb::parse(v).is_some()) {
            self.ambient_color_hex = v.to_string();
        }
        if let Some(v) = r.get("preferredPlayer") {
            self.preferred_app_id = v.as_str().map(|s| s.to_string());
        }
        if let Some(v) = get_i32("offsetMs") { self.offset_ms = v; }
        if let Some(v) = get_bool("syncAmbientWithAlbumColor") { self.sync_ambient_with_album_color = v; }
        if let Some(v) = get_bool("syncScreenWithAlbumColor") { self.sync_screen_with_album_color = v; }
        if let Some(v) = get_bool("showTitleWhenNoLyrics") { self.show_title_when_no_lyrics = v; }
        if let Some(v) = get_bool("pushEnabled") { self.push_enabled = v; }
        if let Some(v) = get_str("lyricLayout").and_then(TextLayout::from_str) { self.lyric_layout = v; }
        if let Some(v) = get_str("restoreScene").and_then(Scene::from_str) { self.restore_scene = v; }
        if let Some(v) = r.get("restoreDelaySec") {
            self.restore_delay = v.as_f64().filter(|s| *s > 0.0).map(Duration::from_secs_f64);
        }
        if let Some(v) = get_str("albumAmbientEffect").and_then(AmbientEffect::from_str) { self.album_ambient_effect = v; }
        if let Some(v) = get_str("albumAmbientBrightness").and_then(AmbientBrightness::from_str) { self.album_ambient_brightness = v; }
        if let Some(v) = get_i32("albumAmbientSpeed") { self.album_ambient_speed = v; }
        if let Some(v) = get_str("ambientEffect").and_then(AmbientEffect::from_str) { self.ambient_effect = v; }
        if let Some(v) = get_str("ambientBrightness").and_then(AmbientBrightness::from_str) { self.ambient_brightness = v; }
        if let Some(v) = get_i32("ambientSpeed") { self.ambient_speed = v; }
        if let Some(v) = get_bool("ambientEnabled") { self.ambient_enabled = v; }
    }

    pub fn save(&mut self) {
        let mut map = self.raw.clone();
        let mut set = |k: &str, v: Value| { map.insert(k.to_string(), v); };
        set("textColor", Value::String(self.text_color_hex.clone()));
        set("ambientColor", Value::String(self.ambient_color_hex.clone()));
        set("preferredPlayer", self.preferred_app_id.clone().map(Value::String).unwrap_or(Value::Null));
        set("offsetMs", Value::from(self.offset_ms));
        set("syncAmbientWithAlbumColor", Value::Bool(self.sync_ambient_with_album_color));
        set("syncScreenWithAlbumColor", Value::Bool(self.sync_screen_with_album_color));
        set("showTitleWhenNoLyrics", Value::Bool(self.show_title_when_no_lyrics));
        set("pushEnabled", Value::Bool(self.push_enabled));
        set("lyricLayout", Value::String(format!("{:?}", self.lyric_layout)));
        set("restoreScene", Value::String(format!("{:?}", self.restore_scene)));
        set("restoreDelaySec", self.restore_delay.map(|d| Value::from(d.as_secs_f64())).unwrap_or(Value::Null));
        set("albumAmbientEffect", Value::String(format!("{:?}", self.album_ambient_effect)));
        set("albumAmbientBrightness", Value::String(format!("{:?}", self.album_ambient_brightness)));
        set("albumAmbientSpeed", Value::from(self.album_ambient_speed));
        set("ambientEffect", Value::String(format!("{:?}", self.ambient_effect)));
        set("ambientBrightness", Value::String(format!("{:?}", self.ambient_brightness)));
        set("ambientSpeed", Value::from(self.ambient_speed));
        set("ambientEnabled", Value::Bool(self.ambient_enabled));

        let dir = Self::config_dir();
        let _ = fs::create_dir_all(&dir);
        if let Ok(json) = serde_json::to_string_pretty(&Value::Object(map.clone())) {
            if fs::write(Self::config_path(), json).is_ok() {
                self.raw = map;
            }
        }
    }

    pub fn text_color(&self) -> Rgb {
        Rgb::parse(&self.text_color_hex).unwrap_or(Rgb::DEFAULT_BLUE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_written_config_round_trips_and_preserves_unknown_fields() {
        // 模拟 GUI 写出的全量 config.json（含守护进程不认识的未来字段）
        let json = r##"{
            "textColor": "#FF8800",
            "ambientColor": "#00FF00",
            "preferredPlayer": "spotify",
            "offsetMs": 250,
            "syncAmbientWithAlbumColor": false,
            "syncScreenWithAlbumColor": true,
            "showTitleWhenNoLyrics": false,
            "pushEnabled": false,
            "lyricLayout": "ScrollRightToLeft",
            "restoreScene": "Waves",
            "restoreDelaySec": null,
            "albumAmbientEffect": "Static",
            "albumAmbientBrightness": "High",
            "albumAmbientSpeed": 8,
            "ambientEffect": "Ripple",
            "ambientBrightness": "Low",
            "ambientSpeed": 3,
            "ambientEnabled": false,
            "futureGuiField": {"nested": [1, 2, 3]}
        }"##;
        let mut s = AppSettings::default();
        s.raw = match serde_json::from_str::<Value>(json).unwrap() {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        s.apply_raw();
        assert_eq!(s.text_color_hex, "#FF8800");
        assert_eq!(s.preferred_app_id.as_deref(), Some("spotify"));
        assert_eq!(s.offset_ms, 250);
        assert!(!s.push_enabled);
        assert_eq!(s.lyric_layout, TextLayout::ScrollRightToLeft);
        assert_eq!(s.restore_scene, Scene::Waves);
        assert_eq!(s.restore_delay, None);
        assert_eq!(s.album_ambient_effect, AmbientEffect::Static);
        assert_eq!(s.ambient_brightness, AmbientBrightness::Low);
        assert!(!s.ambient_enabled);

        // 改偏移后保存（写到临时 XDG 目录），未知字段必须保留
        let tmp = std::env::temp_dir().join(format!("halolite-cfg-test-{}", std::process::id()));
        std::env::set_var("XDG_CONFIG_HOME", &tmp);
        s.offset_ms = -100;
        s.save();
        let written = fs::read_to_string(AppSettings::config_path()).unwrap();
        let v: Value = serde_json::from_str(&written).unwrap();
        assert_eq!(v["offsetMs"], Value::from(-100));
        assert_eq!(v["futureGuiField"]["nested"][2], Value::from(3));
        assert_eq!(v["restoreDelaySec"], Value::Null);
        assert_eq!(v["lyricLayout"], Value::String("ScrollRightToLeft".to_string()));
        std::env::remove_var("XDG_CONFIG_HOME");
        let _ = fs::remove_dir_all(&tmp);
    }
}
