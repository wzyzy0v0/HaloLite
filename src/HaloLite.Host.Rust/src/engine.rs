use crate::config::AppSettings;
use crate::hid::HaloDevice;
use crate::lyrics::{self, LyricSegment, LyricsResult, BLANK_PLACEHOLDER};
use crate::media::{MediaEvent, MediaWatcher, TrackInfo};
use crate::protocol::{self, AmbientBrightness, AmbientEffect, Rgb, Scene, TextLayout};
use serde::{Deserialize, Serialize};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct EngineSnapshot {
    pub status: String,
    pub lyrics_push_enabled: bool,
    pub device_connected: bool,
    pub device_product: Option<String>,
    pub track_title: Option<String>,
    pub track_artist: Option<String>,
    pub track_album: Option<String>,
    pub track_app_id: Option<String>,
    pub current_text: Option<String>,
    pub lyrics_source: Option<String>,
    pub effective_color_hex: String,
    pub album_color_hex: Option<String>,
    pub offset_ms: i32,
    pub cache_directory: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct IpcRequest {
    pub action: String,
    pub bool_val: Option<bool>,
    pub int_val: Option<i32>,
    pub str_val: Option<String>,
    pub str_val2: Option<String>,
    pub str_val3: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct IpcResponse {
    pub ok: bool,
    pub error: Option<String>,
    pub snapshot: Option<EngineSnapshot>,
    pub volume_max: Option<i32>,
    pub volume_current: Option<i32>,
    pub color_hex: Option<String>,
    pub message: Option<String>,
    pub sessions: Option<Vec<String>>,
}

impl IpcResponse {
    pub fn ok() -> Self {
        Self { ok: true, error: None, snapshot: None, volume_max: None, volume_current: None, color_hex: None, message: None, sessions: None }
    }
    pub fn err(msg: impl Into<String>) -> Self {
        Self { ok: false, error: Some(msg.into()), snapshot: None, volume_max: None, volume_current: None, color_hex: None, message: None, sessions: None }
    }
}

pub enum EngineMsg {
    Media(MediaEvent),
    LyricsFetched { gen: u64, track: TrackInfo, result: Option<LyricsResult> },
    DeviceChanged,
    TogglePush,
    RestoreClock,
    SyncTime,
    Ipc { req: IpcRequest, reply: Sender<IpcResponse> },
    Shutdown,
}

pub struct EngineHandle {
    pub tx: Sender<EngineMsg>,
    pub push_enabled: Arc<AtomicBool>,
}

pub fn spawn_engine(on_tooltip: impl Fn(String) + Send + 'static, on_exit: impl Fn() + Send + 'static) -> EngineHandle {
    let (tx, rx) = mpsc::channel::<EngineMsg>();
    let push_enabled = Arc::new(AtomicBool::new(true));
    let push_clone = Arc::clone(&push_enabled);
    let tx_clone = tx.clone();

    thread::spawn(move || {
        run_engine(rx, tx_clone, push_clone, on_tooltip, on_exit);
    });

    EngineHandle { tx, push_enabled }
}

struct EngineState {
    settings: AppSettings,
    media: Option<MediaWatcher>,
    device: Option<HaloDevice>,
    last_open_attempt: Option<Instant>,
    status: &'static str,
    push_enabled: Arc<AtomicBool>,
    text_mode: bool,
    last_screen_color: Option<Rgb>,
    last_text: Option<String>,
    last_album_ambient: Option<Rgb>,

    track: Option<TrackInfo>,
    segments: Option<Vec<LyricSegment>>,
    seg_index: isize,
    lyrics_source: Option<String>,
    paused: bool,
    fetch_gen: u64,

    next_tick: Option<Instant>,
    next_debounce: Option<Instant>,
    next_idle_restore: Option<Instant>,
    next_time_sync: Option<Instant>,
}

impl EngineState {
    fn effective_text_color(&self) -> Rgb {
        if self.settings.sync_screen_with_album_color {
            if let Some(ac) = self.media.as_ref().and_then(|m| m.album_color()) {
                return ac;
            }
        }
        self.settings.text_color()
    }

    fn snapshot(&self) -> EngineSnapshot {
        EngineSnapshot {
            status: self.status.to_string(),
            lyrics_push_enabled: self.push_enabled.load(Ordering::Relaxed),
            device_connected: self.device.is_some(),
            device_product: self.device.as_ref().map(|d| d.product.clone()),
            track_title: self.track.as_ref().map(|t| t.title.clone()),
            track_artist: self.track.as_ref().map(|t| t.artist.clone()),
            track_album: self.track.as_ref().map(|t| t.album.clone()),
            track_app_id: self.track.as_ref().map(|t| t.app_id.clone()),
            current_text: self.last_text.clone(),
            lyrics_source: self.lyrics_source.clone(),
            effective_color_hex: self.effective_text_color().to_string(),
            album_color_hex: self.media.as_ref().and_then(|m| m.album_color()).map(|c| c.to_string()),
            offset_ms: self.settings.offset_ms,
            cache_directory: AppSettings::cache_dir().to_string_lossy().into_owned(),
        }
    }

    fn tooltip(&self) -> String {
        match self.status {
            "NoDevice" => "HaloLite - 未检测到音响".to_string(),
            "Lyrics" => self.track.as_ref().map(|t| format!("HaloLite - {}", t.display_name())).unwrap_or_else(|| "HaloLite".to_string()),
            "NoLyrics" => self.track.as_ref().map(|t| format!("HaloLite - {} (无歌词)", t.display_name())).unwrap_or_else(|| "HaloLite".to_string()),
            "Paused" => "HaloLite - 已暂停".to_string(),
            _ => "HaloLite - 待机中".to_string(),
        }
    }

    fn ensure_device(&mut self, force: bool) -> Option<&mut HaloDevice> {
        if self.device.is_some() {
            return self.device.as_mut();
        }
        if !force {
            if let Some(last) = self.last_open_attempt {
                if last.elapsed() < Duration::from_secs(5) {
                    return None;
                }
            }
        }
        self.last_open_attempt = Some(Instant::now());
        self.device = HaloDevice::try_open();
        self.text_mode = false;
        self.last_screen_color = None;
        self.last_text = None;
        if self.device.is_none() {
            self.status = "NoDevice";
        } else {
            if self.status == "NoDevice" {
                self.status = if self.paused { "Paused" } else { "Lyrics" };
            }
            if self.settings.auto_sync_time {
                if let Some(ref dev) = self.device {
                    let _ = dev.sync_time();
                }
                self.next_time_sync = Some(Instant::now() + Duration::from_secs(3600));
            }
        }
        self.device.as_mut()
    }

    fn sync_time_now(&mut self, force_open: bool) -> Result<(bool, String), String> {
        let Some(dev) = self.ensure_device(force_open) else {
            return Err("设备未连接".to_string());
        };
        match dev.sync_time() {
            Ok((ack, time_str)) => {
                if self.settings.auto_sync_time {
                    self.next_time_sync = Some(Instant::now() + Duration::from_secs(3600));
                }
                Ok((ack, time_str))
            }
            Err(e) => {
                self.device = None;
                self.status = "NoDevice";
                Err(e)
            }
        }
    }

    fn display(&mut self, text: &str, layout: TextLayout) {
        if !self.push_enabled.load(Ordering::Relaxed) {
            return;
        }
        let clean = if text.trim().is_empty() { BLANK_PLACEHOLDER } else { text };
        let color = self.effective_text_color();
        if self.text_mode && self.last_screen_color == Some(color) && self.last_text.as_deref() == Some(clean) {
            return;
        }
        let need_color = self.last_screen_color != Some(color);
        let Some(dev) = self.ensure_device(false) else { return; };

        let res = if need_color {
            dev.send(&[
                protocol::screen_color_packet(color),
                protocol::text_layout_packet(layout, color),
                protocol::text_packet(clean),
            ])
        } else {
            dev.send(&[
                protocol::text_layout_packet(layout, color),
                protocol::text_packet(clean),
            ])
        };

        if res.is_ok() {
            self.text_mode = true;
            self.last_screen_color = Some(color);
            self.last_text = Some(clean.to_string());
        } else {
            self.device = None;
            self.text_mode = false;
            self.status = "NoDevice";
        }
    }

    fn show_title(&mut self) {
        if !self.settings.show_title_when_no_lyrics {
            return;
        }
        let Some(title) = self.track.as_ref().map(|t| t.display_name()) else { return; };
        let layout = if protocol::fits_screen(&title) {
            self.settings.lyric_layout
        } else {
            TextLayout::ScrollRightToLeft
        };
        self.display(&title, layout);
    }

    fn apply_album_ambient(&mut self, color: Rgb) {
        if !self.settings.sync_ambient_with_album_color || !self.settings.ambient_enabled {
            return;
        }
        let eff = match self.settings.album_ambient_effect {
            AmbientEffect::Breathing | AmbientEffect::Static => self.settings.album_ambient_effect,
            _ => AmbientEffect::Breathing,
        };
        let br = self.settings.album_ambient_brightness;
        let sp = self.settings.album_ambient_speed.clamp(1, 10) as u8;
        if let Some(dev) = self.ensure_device(false) {
            if dev.set_ambient(eff, color, br, sp).is_ok() {
                self.last_album_ambient = Some(color);
            } else {
                self.device = None;
                self.status = "NoDevice";
            }
        }
    }

    fn tick(&mut self) {
        self.next_tick = None;
        if self.paused || !self.push_enabled.load(Ordering::Relaxed) {
            return;
        }
        let Some(ref media) = self.media else { return; };
        let pos = media.position_ms() + self.settings.offset_ms;
        let (idx, next_ms) = {
            let Some(ref segs) = self.segments else { return; };
            lyrics::locate(segs, pos)
        };

        let idx_i = idx.map(|i| i as isize).unwrap_or(-1);
        if idx_i != self.seg_index {
            self.seg_index = idx_i;
            if let Some(i) = idx {
                let text = self.segments.as_ref().unwrap()[i].text.clone();
                let layout = self.settings.lyric_layout;
                self.display(&text, layout);
            } else {
                self.show_title();
            }
        }

        if let Some(ms) = next_ms {
            let wait = (ms + 15).max(20) as u64;
            self.next_tick = Some(Instant::now() + Duration::from_millis(wait));
        }
    }

    fn on_track_changed(&mut self) {
        let track = self.media.as_ref().and_then(|m| m.track());
        let same = match (&track, &self.track) {
            (Some(a), Some(b)) => a.same_song(b),
            (None, None) => true,
            _ => false,
        };
        if same {
            self.on_playback_changed();
            return;
        }
        self.fetch_gen = self.fetch_gen.wrapping_add(1);
        self.track = track;
        self.segments = None;
        self.seg_index = -1;
        self.lyrics_source = None;
        self.next_tick = None;

        if self.track.is_none() {
            self.status = "Idle";
            self.next_debounce = None;
        } else {
            self.status = "Searching";
            self.next_debounce = Some(Instant::now() + Duration::from_millis(400));
        }
        self.on_playback_changed();
    }

    fn on_playback_changed(&mut self) {
        let playing = self.media.as_ref().map(|m| m.is_playing()).unwrap_or(false) && self.track.is_some();
        let was_paused = self.paused;
        self.paused = !playing;

        if !playing {
            self.next_tick = None;
            if was_paused != self.paused {
                self.status = if self.track.is_none() { "Idle" } else { "Paused" };
                if self.settings.auto_restore_scene {
                    let secs = self.settings.restore_delay_seconds.clamp(1, 300) as u64;
                    self.next_idle_restore = Some(Instant::now() + Duration::from_secs(secs));
                }
            }
            return;
        }

        self.next_idle_restore = None;
        if self.segments.is_some() {
            self.status = "Lyrics";
            self.tick();
        } else if self.status == "NoLyrics" || was_paused {
            if self.status == "Paused" {
                self.status = "Searching";
            }
            self.show_title();
        }
    }

    fn start_fetch(&mut self, tx: &Sender<EngineMsg>) {
        self.next_debounce = None;
        let current = self.media.as_ref().and_then(|m| m.track()).or_else(|| self.track.clone());
        let Some(track) = current else { return; };
        if self.track.as_ref().map(|t| !t.same_song(&track)).unwrap_or(true) {
            return;
        }
        self.track = Some(track.clone());
        self.fetch_gen = self.fetch_gen.wrapping_add(1);
        let gen = self.fetch_gen;
        let tx_bg = tx.clone();

        thread::spawn(move || {
            let result = lyrics::get_lyrics(&track.title, &track.artist, &track.album, track.duration_ms);
            let _ = tx_bg.send(EngineMsg::LyricsFetched { gen, track, result });
        });
    }

    fn restore_scene(&mut self) {
        self.next_idle_restore = None;
        if !self.paused || !self.text_mode {
            return;
        }
        let scene = self.settings.restore_scene;
        let color = self.effective_text_color();
        if let Some(dev) = self.ensure_device(false) {
            if dev.set_scene(scene, color).is_ok() {
                self.text_mode = false;
                self.last_text = None;
                self.seg_index = isize::MIN;
            }
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        [self.next_tick, self.next_debounce, self.next_idle_restore, self.next_time_sync]
            .into_iter()
            .flatten()
            .min()
    }
}

fn run_engine(
    rx: Receiver<EngineMsg>,
    tx: Sender<EngineMsg>,
    push_enabled: Arc<AtomicBool>,
    on_tooltip: impl Fn(String),
    on_exit: impl Fn(),
) {
    let settings = AppSettings::load();
    let tx_media = tx.clone();
    let media = MediaWatcher::new(settings.preferred_app_id.clone(), move |ev| {
        let _ = tx_media.send(EngineMsg::Media(ev));
    });

    let mut st = EngineState {
        settings,
        media,
        device: None,
        last_open_attempt: None,
        status: "Idle",
        push_enabled,
        text_mode: false,
        last_screen_color: None,
        last_text: None,
        last_album_ambient: None,
        track: None,
        segments: None,
        seg_index: -1,
        lyrics_source: None,
        paused: true,
        fetch_gen: 0,
        next_tick: None,
        next_debounce: None,
        next_idle_restore: None,
        next_time_sync: None,
    };

    if st.settings.auto_sync_time {
        let _ = st.ensure_device(true);
    }
    st.on_track_changed();
    if let Some(ac) = st.media.as_ref().and_then(|m| m.album_color()) {
        st.apply_album_ambient(ac);
    }
    let mut last_tip = st.tooltip();
    on_tooltip(last_tip.clone());

    loop {
        let msg_opt = match st.next_deadline() {
            Some(dl) => {
                let dur = dl.saturating_duration_since(Instant::now());
                match rx.recv_timeout(dur) {
                    Ok(m) => Some(m),
                    Err(mpsc::RecvTimeoutError::Timeout) => None,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => break,
            },
        };

        // 处理到期定时任务
        let now = Instant::now();
        if st.next_debounce.map(|t| now >= t).unwrap_or(false) {
            st.start_fetch(&tx);
        }
        if st.next_tick.map(|t| now >= t).unwrap_or(false) {
            st.tick();
        }
        if st.next_idle_restore.map(|t| now >= t).unwrap_or(false) {
            st.restore_scene();
        }
        if st.next_time_sync.map(|t| now >= t).unwrap_or(false) {
            st.next_time_sync = None;
            if st.settings.auto_sync_time {
                if st.sync_time_now(false).is_err() {
                    st.next_time_sync = Some(Instant::now() + Duration::from_secs(3600));
                }
            }
        }

        if let Some(msg) = msg_opt {
            match msg {
                EngineMsg::Shutdown => break,
                EngineMsg::Media(MediaEvent::TrackChanged) => st.on_track_changed(),
                EngineMsg::Media(MediaEvent::PlaybackChanged) => st.on_playback_changed(),
                EngineMsg::Media(MediaEvent::AlbumColorChanged) => {
                    if let Some(ac) = st.media.as_ref().and_then(|m| m.album_color()) {
                        if st.last_album_ambient != Some(ac) {
                            st.apply_album_ambient(ac);
                        }
                        if st.settings.sync_screen_with_album_color && !st.paused && st.push_enabled.load(Ordering::Relaxed) {
                            st.text_mode = false;
                            st.last_screen_color = None;
                            st.seg_index = isize::MIN;
                            st.tick();
                        }
                    }
                }
                EngineMsg::LyricsFetched { gen, track, result } => {
                    if gen != st.fetch_gen || st.track.as_ref().map(|t| !t.same_song(&track)).unwrap_or(true) {
                        continue;
                    }
                    match result {
                        Some(res) if !res.lines.is_empty() => {
                            st.segments = Some(lyrics::build_segments(&res.lines));
                            st.seg_index = isize::MIN;
                            st.lyrics_source = Some(res.source);
                            st.status = if st.paused { "Paused" } else { "Lyrics" };
                            st.tick();
                        }
                        _ => {
                            st.segments = None;
                            st.lyrics_source = None;
                            st.status = "NoLyrics";
                            if !st.paused {
                                st.show_title();
                            }
                        }
                    }
                }
                EngineMsg::DeviceChanged => {
                    if st.device.is_none() {
                        st.last_open_attempt = None;
                        if st.ensure_device(true).is_some() && !st.paused {
                            st.tick();
                        }
                    }
                }
                EngineMsg::TogglePush => {
                    let next = !st.push_enabled.load(Ordering::Relaxed);
                    st.push_enabled.store(next, Ordering::Relaxed);
                    if !next {
                        st.next_tick = None;
                    } else {
                        st.text_mode = false;
                        st.seg_index = isize::MIN;
                        st.on_playback_changed();
                    }
                }
                EngineMsg::RestoreClock => {
                    let scene = st.settings.restore_scene;
                    let color = st.effective_text_color();
                    if let Some(dev) = st.ensure_device(true) {
                        if dev.set_scene(scene, color).is_ok() {
                            st.text_mode = false;
                            st.last_text = None;
                            st.seg_index = isize::MIN;
                        }
                    }
                }
                EngineMsg::SyncTime => {
                    let _ = st.sync_time_now(true);
                }
                EngineMsg::Ipc { req, reply } => {
                    let resp = handle_ipc(&mut st, &tx, req, &on_exit);
                    let _ = reply.send(resp);
                }
            }
        }

        let tip = st.tooltip();
        if tip != last_tip {
            last_tip = tip.clone();
            on_tooltip(tip);
        }
    }
}

fn handle_ipc(st: &mut EngineState, tx: &Sender<EngineMsg>, req: IpcRequest, on_exit: &impl Fn()) -> IpcResponse {
    match req.action.as_str() {
        "ping" => IpcResponse::ok(),
        "get_state" => IpcResponse { ok: true, snapshot: Some(st.snapshot()), ..IpcResponse::ok() },
        "set_push" => {
            let on = req.bool_val.unwrap_or(true);
            st.push_enabled.store(on, Ordering::Relaxed);
            if !on {
                st.next_tick = None;
            } else {
                st.text_mode = false;
                st.seg_index = isize::MIN;
                st.on_playback_changed();
            }
            IpcResponse { ok: true, snapshot: Some(st.snapshot()), ..IpcResponse::ok() }
        }
        "set_offset" => {
            let off = req.int_val.unwrap_or(0).clamp(-10000, 10000);
            st.settings.offset_ms = off;
            st.settings.save();
            st.tick();
            IpcResponse { ok: true, snapshot: Some(st.snapshot()), ..IpcResponse::ok() }
        }
        "refetch" => {
            if let Some(ref t) = st.track {
                lyrics::invalidate_cache(&t.title, &t.artist);
            }
            st.start_fetch(tx);
            IpcResponse::ok()
        }
        "get_sessions" => {
            let sessions = st.media.as_ref().map(|m| m.get_session_app_ids()).unwrap_or_default();
            IpcResponse { ok: true, sessions: Some(sessions), ..IpcResponse::ok() }
        }
        "reload_settings" => {
            let was_auto_sync = st.settings.auto_sync_time;
            st.settings = AppSettings::load();
            if st.settings.auto_sync_time && !was_auto_sync {
                let _ = st.sync_time_now(false);
            } else if !st.settings.auto_sync_time {
                st.next_time_sync = None;
            }
            if let Some(ref m) = st.media {
                m.set_preferred_app(st.settings.preferred_app_id.clone());
            }
            st.last_album_ambient = None;
            if let Some(ac) = st.media.as_ref().and_then(|m| m.album_color()) {
                st.apply_album_ambient(ac);
            }
            st.text_mode = false;
            st.last_screen_color = None;
            st.seg_index = isize::MIN;
            if !st.paused && st.push_enabled.load(Ordering::Relaxed) {
                st.tick();
            }
            IpcResponse { ok: true, snapshot: Some(st.snapshot()), ..IpcResponse::ok() }
        }
        "get_volume" => {
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.get_volume() {
                Ok(Some((max, cur))) => IpcResponse { ok: true, volume_max: Some(max), volume_current: Some(cur), ..IpcResponse::ok() },
                Ok(None) => IpcResponse::err("设备无响应"),
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "set_volume" => {
            let vol = req.int_val.unwrap_or(8).clamp(0, protocol::MAX_HARDWARE_VOLUME);
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.set_volume(vol) {
                Ok(true) => IpcResponse::ok(),
                Ok(false) => IpcResponse::err("设置失败"),
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "set_scene" => {
            let Some(scene) = req.str_val.as_deref().and_then(Scene::from_str) else { return IpcResponse::err("未知场景"); };
            let color = req.str_val2.as_deref().and_then(Rgb::parse).unwrap_or_else(|| st.effective_text_color());
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.set_scene(scene, color) {
                Ok(()) => { st.text_mode = false; st.last_text = None; IpcResponse::ok() }
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "set_screen_color" => {
            let Some(color) = req.str_val.as_deref().and_then(Rgb::parse) else { return IpcResponse::err("无效颜色"); };
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.set_screen_color(color) {
                Ok(()) => { st.last_screen_color = Some(color); IpcResponse::ok() }
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "sync_screen_ambient" => {
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.get_ambient_info() {
                Ok(Some((_, rgb))) => {
                    let _ = dev.set_screen_color(rgb);
                    let hex = rgb.to_string();
                    st.settings.text_color_hex = hex.clone();
                    st.settings.save();
                    st.last_screen_color = Some(rgb);
                    IpcResponse { ok: true, color_hex: Some(hex), ..IpcResponse::ok() }
                }
                Ok(None) => IpcResponse::err("读取氛围灯颜色失败"),
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "set_ambient_power" => {
            let on = req.bool_val.unwrap_or(true);
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.set_ambient_power(on) {
                Ok(()) => IpcResponse::ok(),
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "set_ambient" => {
            let ef = req.str_val.as_deref().and_then(AmbientEffect::from_str).unwrap_or(AmbientEffect::Breathing);
            let br = req.str_val2.as_deref().and_then(AmbientBrightness::from_str).unwrap_or(AmbientBrightness::Medium);
            let color = req.str_val3.as_deref().and_then(Rgb::parse).unwrap_or(Rgb::DEFAULT_BLUE);
            let sp = req.int_val.unwrap_or(5).clamp(1, 10) as u8;
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.set_ambient(ef, color, br, sp) {
                Ok(()) => IpcResponse::ok(),
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "show_text" => {
            let text = req.str_val.as_deref().unwrap_or("").trim();
            if text.is_empty() { return IpcResponse::err("文字为空"); }
            let layout = req.str_val2.as_deref().and_then(TextLayout::from_str).unwrap_or(TextLayout::Center);
            let color = req.str_val3.as_deref().and_then(Rgb::parse).unwrap_or_else(|| st.effective_text_color());
            let Some(dev) = st.ensure_device(true) else { return IpcResponse::err("设备未连接"); };
            match dev.show_text(text, layout, color) {
                Ok(()) => { st.text_mode = false; st.last_text = None; IpcResponse::ok() }
                Err(e) => { st.device = None; IpcResponse::err(e) }
            }
        }
        "sync_time" => match st.sync_time_now(true) {
            Ok((ack, time_str)) => {
                if ack {
                    IpcResponse { ok: true, message: Some(time_str), ..IpcResponse::ok() }
                } else {
                    IpcResponse::err("设备未确认时钟同步")
                }
            }
            Err(e) => IpcResponse::err(e),
        },
        "exit" => {
            on_exit();
            IpcResponse::ok()
        }
        other => IpcResponse::err(format!("未知操作: {other}")),
    }
}
