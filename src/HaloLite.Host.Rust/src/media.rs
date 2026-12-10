use crate::protocol::Rgb;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Media::Control::{
    CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession,
    GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus, MediaPropertiesChangedEventArgs,
    PlaybackInfoChangedEventArgs, SessionsChangedEventArgs, TimelinePropertiesChangedEventArgs,
};
use windows::Storage::Streams::IRandomAccessStreamReference;

#[derive(Debug, Clone)]
pub struct TrackInfo {
    pub app_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
}

impl TrackInfo {
    pub fn same_song(&self, other: &TrackInfo) -> bool {
        self.app_id == other.app_id && self.title == other.title && self.artist == other.artist
    }

    pub fn display_name(&self) -> String {
        if self.artist.is_empty() {
            self.title.clone()
        } else {
            format!("{} - {}", self.title, self.artist)
        }
    }
}

#[derive(Debug, Clone)]
pub enum MediaEvent {
    TrackChanged,
    PlaybackChanged,
    AlbumColorChanged,
}

struct MediaState {
    manager: Option<GlobalSystemMediaTransportControlsSessionManager>,
    session: Option<GlobalSystemMediaTransportControlsSession>,
    preferred_app: Option<String>,
    track: Option<TrackInfo>,
    is_playing: bool,
    anchor_pos_ms: f64,
    anchor_instant: Instant,
    rate: f64,
    album_color: Option<Rgb>,
    on_event: Arc<dyn Fn(MediaEvent) + Send + Sync>,
}

pub struct MediaWatcher {
    inner: Arc<Mutex<MediaState>>,
}

impl MediaWatcher {
    pub fn new(preferred_app: Option<String>, on_event: impl Fn(MediaEvent) + Send + Sync + 'static) -> Option<Self> {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?.get().ok()?;
        let inner = Arc::new(Mutex::new(MediaState {
            manager: Some(manager.clone()),
            session: None,
            preferred_app,
            track: None,
            is_playing: false,
            anchor_pos_ms: 0.0,
            anchor_instant: Instant::now(),
            rate: 1.0,
            album_color: None,
            on_event: Arc::new(on_event),
        }));

        let w1 = Arc::clone(&inner);
        let _ = manager.CurrentSessionChanged(&TypedEventHandler::<_, CurrentSessionChangedEventArgs>::new(move |_, _| {
            select_session(&w1);
            Ok(())
        }));
        let w2 = Arc::clone(&inner);
        let _ = manager.SessionsChanged(&TypedEventHandler::<_, SessionsChangedEventArgs>::new(move |_, _| {
            select_session(&w2);
            Ok(())
        }));

        select_session(&inner);
        Some(Self { inner })
    }

    pub fn set_preferred_app(&self, app: Option<String>) {
        if let Ok(mut s) = self.inner.lock() {
            s.preferred_app = app;
        }
        select_session(&self.inner);
    }

    pub fn track(&self) -> Option<TrackInfo> {
        self.inner.lock().ok().and_then(|s| s.track.clone())
    }

    pub fn is_playing(&self) -> bool {
        self.inner.lock().map(|s| s.is_playing).unwrap_or(false)
    }

    pub fn album_color(&self) -> Option<Rgb> {
        self.inner.lock().ok().and_then(|s| s.album_color)
    }

    pub fn position_ms(&self) -> i32 {
        let Ok(s) = self.inner.lock() else { return 0; };
        if !s.is_playing {
            return s.anchor_pos_ms as i32;
        }
        let elapsed_ms = s.anchor_instant.elapsed().as_secs_f64() * 1000.0;
        (s.anchor_pos_ms + elapsed_ms * s.rate) as i32
    }

    pub fn get_session_app_ids(&self) -> Vec<String> {
        let mgr = self.inner.lock().ok().and_then(|s| s.manager.clone());
        let Some(mgr) = mgr else { return Vec::new(); };
        let Ok(list) = mgr.GetSessions() else { return Vec::new(); };
        let mut out = Vec::new();
        if let Ok(size) = list.Size() {
            for i in 0..size {
                if let Ok(item) = list.GetAt(i) {
                    if let Ok(id) = item.SourceAppUserModelId() {
                        out.push(id.to_string());
                    }
                }
            }
        }
        out
    }
}

fn select_session(inner: &Arc<Mutex<MediaState>>) {
    let (mgr, pref) = {
        let Ok(s) = inner.lock() else { return; };
        (s.manager.clone(), s.preferred_app.clone())
    };
    let Some(mgr) = mgr else { return; };

    let target: Option<GlobalSystemMediaTransportControlsSession> = if let Some(ref p) = pref.filter(|x| !x.is_empty()) {
        let p_low = p.to_lowercase();
        mgr.GetSessions().ok().and_then(|list| {
            let n = list.Size().ok()?;
            for i in 0..n {
                if let Ok(item) = list.GetAt(i) {
                    if let Ok(id) = item.SourceAppUserModelId() {
                        if id.to_string().to_lowercase().contains(&p_low) {
                            return Some(item);
                        }
                    }
                }
            }
            None
        })
    } else {
        mgr.GetCurrentSession().ok()
    };

    let (changed_to_none, cb) = {
        let Ok(mut s) = inner.lock() else { return; };
        let cur_id = s.session.as_ref().and_then(|x| x.SourceAppUserModelId().ok()).map(|x| x.to_string());
        let new_id = target.as_ref().and_then(|x| x.SourceAppUserModelId().ok()).map(|x| x.to_string());
        if cur_id == new_id && s.session.is_some() {
            return;
        }
        s.session = target.clone();
        if target.is_none() {
            s.is_playing = false;
            s.track = None;
            s.album_color = None;
            (true, Arc::clone(&s.on_event))
        } else {
            (false, Arc::clone(&s.on_event))
        }
    };

    if changed_to_none {
        cb(MediaEvent::TrackChanged);
        cb(MediaEvent::PlaybackChanged);
        return;
    }

    if let Some(sess) = target {
        let w1 = Arc::clone(inner);
        let _ = sess.MediaPropertiesChanged(&TypedEventHandler::<_, MediaPropertiesChangedEventArgs>::new(move |_, _| {
            refresh_media(&w1);
            Ok(())
        }));
        let w2 = Arc::clone(inner);
        let _ = sess.PlaybackInfoChanged(&TypedEventHandler::<_, PlaybackInfoChangedEventArgs>::new(move |_, _| {
            refresh_playback(&w2);
            Ok(())
        }));
        let w3 = Arc::clone(inner);
        let _ = sess.TimelinePropertiesChanged(&TypedEventHandler::<_, TimelinePropertiesChangedEventArgs>::new(move |_, _| {
            refresh_timeline(&w3);
            Ok(())
        }));

        refresh_timeline(inner);
        refresh_playback(inner);
        refresh_media(inner);
    }
}

fn refresh_playback(inner: &Arc<Mutex<MediaState>>) {
    let sess = inner.lock().ok().and_then(|s| s.session.clone());
    let Some(sess) = sess else { return; };
    let Ok(info) = sess.GetPlaybackInfo() else { return; };
    let playing = info.PlaybackStatus().map(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing).unwrap_or(false);
    let rate = info.PlaybackRate().ok().and_then(|r| r.GetDouble().ok()).filter(|&r| r > 0.0).unwrap_or(1.0);

    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
        s.rate = rate;
        if s.is_playing == playing {
            return;
        }
        if s.is_playing {
            s.anchor_pos_ms += s.anchor_instant.elapsed().as_secs_f64() * 1000.0 * s.rate;
        }
        s.is_playing = playing;
        s.anchor_instant = Instant::now();
        Arc::clone(&s.on_event)
    };
    cb(MediaEvent::PlaybackChanged);
}

fn refresh_timeline(inner: &Arc<Mutex<MediaState>>) {
    let sess = inner.lock().ok().and_then(|s| s.session.clone());
    let Some(sess) = sess else { return; };
    let Ok(tl) = sess.GetTimelineProperties() else { return; };
    let pos_100ns = tl.Position().map(|t| t.Duration).unwrap_or(0);
    let dur_100ns = tl.EndTime().map(|t| t.Duration).unwrap_or(0) - tl.StartTime().map(|t| t.Duration).unwrap_or(0);
    let last_upd_100ns = tl.LastUpdatedTime().map(|t| t.UniversalTime).unwrap_or(0);

    let mut pos_ms = (pos_100ns as f64) / 10_000.0;
    let dur_ms = (dur_100ns / 10_000).max(0);

    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
        if s.is_playing && last_upd_100ns > 0 {
            // Windows FILETIME epoch = 1601-01-01; Unix epoch = 1970-01-01 (差 11644473600 秒)
            const EPOCH_DIFF_100NS: i64 = 116_444_736_000_000_000;
            let now_unix_100ns = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or(Duration::ZERO).as_nanos() as i64 / 100;
            let now_ft = now_unix_100ns + EPOCH_DIFF_100NS;
            let elapsed_ms = ((now_ft - last_upd_100ns) as f64) / 10_000.0;
            if elapsed_ms > 0.0 && (dur_ms <= 0 || pos_ms + elapsed_ms <= dur_ms as f64) {
                pos_ms += elapsed_ms * s.rate;
            }
        }
        s.anchor_pos_ms = pos_ms.max(0.0);
        s.anchor_instant = Instant::now();
        if let Some(ref mut t) = s.track {
            if dur_ms > 0 && t.duration_ms != dur_ms {
                t.duration_ms = dur_ms;
            }
        }
        Arc::clone(&s.on_event)
    };
    cb(MediaEvent::PlaybackChanged);
}

fn refresh_media(inner: &Arc<Mutex<MediaState>>) {
    let sess = inner.lock().ok().and_then(|s| s.session.clone());
    let Some(sess) = sess else { return; };
    let Ok(op) = sess.TryGetMediaPropertiesAsync() else { return; };
    let Ok(props) = op.get() else { return; };

    let title = props.Title().map(|s| s.to_string().trim().to_string()).unwrap_or_default();
    if title.is_empty() {
        let cb = {
            let Ok(mut s) = inner.lock() else { return; };
            if s.track.is_none() { return; }
            s.track = None;
            Arc::clone(&s.on_event)
        };
        cb(MediaEvent::TrackChanged);
        return;
    }

    let artist = props.Artist().map(|s| s.to_string().trim().to_string()).unwrap_or_default();
    let album = props.AlbumTitle().map(|s| s.to_string().trim().to_string()).unwrap_or_default();
    let app_id = sess.SourceAppUserModelId().map(|s| s.to_string()).unwrap_or_default();
    let dur_ms = sess.GetTimelineProperties().ok()
        .map(|tl| ((tl.EndTime().map(|t| t.Duration).unwrap_or(0) - tl.StartTime().map(|t| t.Duration).unwrap_or(0)) / 10_000).max(0))
        .unwrap_or(0);

    let new_track = TrackInfo { app_id, title, artist, album, duration_ms: dur_ms };
    let (song_changed, need_color, cb) = {
        let Ok(mut s) = inner.lock() else { return; };
        let same = s.track.as_ref().map(|old| old.same_song(&new_track)).unwrap_or(false);
        if same {
            if let Some(ref mut t) = s.track {
                if dur_ms > 0 { t.duration_ms = dur_ms; }
                if !new_track.album.is_empty() { t.album = new_track.album.clone(); }
            }
        } else {
            s.track = Some(new_track);
        }
        (!same, !same || s.album_color.is_none(), Arc::clone(&s.on_event))
    };

    if song_changed {
        cb(MediaEvent::TrackChanged);
    }

    if need_color {
        if let Ok(thumb) = props.Thumbnail() {
            if let Some(color) = extract_album_color(&thumb) {
                let changed = {
                    let Ok(mut s) = inner.lock() else { return; };
                    if s.album_color != Some(color) {
                        s.album_color = Some(color);
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    cb(MediaEvent::AlbumColorChanged);
                }
            }
        }
    }
}

fn extract_album_color(thumb: &IRandomAccessStreamReference) -> Option<Rgb> {
    let stream = thumb.OpenReadAsync().ok()?.get().ok()?;
    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.get().ok()?;
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(16).ok()?;
    transform.SetScaledHeight(16).ok()?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Linear).ok()?;

    let pixel_data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Rgba8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )
        .ok()?
        .get()
        .ok()?;
    let bytes = pixel_data.DetachPixelData().ok()?;
    pick_dominant_color(&bytes)
}

fn pick_dominant_color(rgba: &[u8]) -> Option<Rgb> {
    if rgba.len() < 4 {
        return None;
    }
    let (mut sr, mut sg, mut sb, mut sw) = (0.0f64, 0.0, 0.0, 0.0);
    let (mut fr, mut fg, mut fb) = (0.0f64, 0.0, 0.0);
    let count = (rgba.len() / 4) as f64;

    for px in rgba.chunks_exact(4) {
        let (r, g, b) = (px[0], px[1], px[2]);
        fr += r as f64; fg += g as f64; fb += b as f64;
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        if max < 28 { continue; }
        let sat = if max == 0 { 0.0 } else { (max - min) as f64 / max as f64 };
        let val = max as f64 / 255.0;
        if val > 0.96 && sat < 0.12 { continue; }
        let w = (sat * sat + 0.08) * (0.35 + 0.65 * val);
        sr += r as f64 * w; sg += g as f64 * w; sb += b as f64 * w; sw += w;
    }

    let (mut or, mut og, mut ob) = if sw > 0.001 {
        (sr / sw, sg / sw, sb / sw)
    } else {
        (fr / count, fg / count, fb / count)
    };

    let peak = or.max(og).max(ob);
    if peak > 1.0 && peak < 150.0 {
        let boost = 150.0 / peak;
        or = (or * boost).min(255.0);
        og = (og * boost).min(255.0);
        ob = (ob * boost).min(255.0);
    }
    Some(Rgb { r: or.round() as u8, g: og.round() as u8, b: ob.round() as u8 })
}
