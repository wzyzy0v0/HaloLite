use crate::protocol::{AmbientBrightness, AmbientEffect, Rgb, Scene, TextLayout};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// 与 C# WinUI 3 前端的 settings.json 100% 兼容（PascalCase 字段名与枚举名）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct AppSettings {
    pub text_color_hex: String,
    pub lyric_layout: TextLayout,
    pub offset_ms: i32,
    pub show_title_when_no_lyrics: bool,
    pub sync_ambient_with_album_color: bool,
    pub album_ambient_effect: AmbientEffect,
    pub album_ambient_brightness: AmbientBrightness,
    pub album_ambient_speed: i32,
    pub sync_screen_with_album_color: bool,
    pub auto_restore_scene: bool,
    pub restore_delay_seconds: i32,
    pub restore_scene: Scene,
    pub preferred_app_id: Option<String>,
    pub ambient_effect: AmbientEffect,
    pub ambient_color_hex: String,
    pub ambient_brightness: AmbientBrightness,
    pub ambient_speed: i32,
    pub ambient_enabled: bool,
    pub auto_sync_time: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            text_color_hex: "#66AFFF".to_string(),
            lyric_layout: TextLayout::Center,
            offset_ms: 0,
            show_title_when_no_lyrics: true,
            sync_ambient_with_album_color: true,
            album_ambient_effect: AmbientEffect::Breathing,
            album_ambient_brightness: AmbientBrightness::Medium,
            album_ambient_speed: 5,
            sync_screen_with_album_color: false,
            auto_restore_scene: true,
            restore_delay_seconds: 5,
            restore_scene: Scene::Clock,
            preferred_app_id: None,
            ambient_effect: AmbientEffect::Breathing,
            ambient_color_hex: "#66AFFF".to_string(),
            ambient_brightness: AmbientBrightness::Medium,
            ambient_speed: 5,
            ambient_enabled: true,
            auto_sync_time: true,
        }
    }
}

impl AppSettings {
    pub fn settings_dir() -> PathBuf {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("HaloLite")
    }

    pub fn settings_path() -> PathBuf {
        Self::settings_dir().join("settings.json")
    }

    pub fn cache_dir() -> PathBuf {
        Self::settings_dir().join("lyrics")
    }

    pub fn load() -> Self {
        let path = Self::settings_path();
        if let Ok(text) = fs::read_to_string(&path) {
            let clean = text.trim_start_matches('\u{FEFF}');
            if let Ok(s) = serde_json::from_str::<Self>(clean) {
                return s;
            }
        }
        Self::default()
    }

    pub fn save(&self) {
        let dir = Self::settings_dir();
        let _ = fs::create_dir_all(&dir);
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::settings_path(), json);
        }
    }

    pub fn text_color(&self) -> Rgb {
        Rgb::parse(&self.text_color_hex).unwrap_or(Rgb::DEFAULT_BLUE)
    }
}
