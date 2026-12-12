use crate::album;
use crate::http;
use crate::protocol::Rgb;
use rustbus::connection::Timeout;
use rustbus::message_builder::MarshalledMessage;
use rustbus::wire::unmarshal::traits::Variant;
use rustbus::{standard_messages, MessageBuilder, MessageType, RpcConn};
use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

// Linux 版媒体监听：MPRIS（D-Bus 会话总线 org.mpris.MediaPlayer2.*），行为与 .NET 版
// MprisWatcher 一致：完全事件驱动（PropertiesChanged / Seeked / NameOwnerChanged），
// 播放进度用"锚点 + 单调时钟"本地推算，不轮询。
// D-Bus 实现用 rustbus（纯 Rust 同步库）：一个专用线程持有连接，信号与方法调用都在该线程串行处理；
// 对外接口与 Windows 版 media.rs 对齐，engine.rs 只需小改。

const PLAYER_INTERFACE: &str = "org.mpris.MediaPlayer2.Player";
const PLAYER_PATH: &str = "/org/mpris/MediaPlayer2";
const PROPS_INTERFACE: &str = "org.freedesktop.DBus.Properties";
const CALL_TIMEOUT: Timeout = Timeout::Duration(Duration::from_secs(2));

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

#[derive(Debug, Clone, Default)]
struct Meta {
    title: String,
    artist: String,
    album: String,
    duration_ms: i64,
    art_url: Option<String>,
}

struct PlayerState {
    name: String,               // well-known 总线名 org.mpris.MediaPlayer2.xxx
    unique: Option<String>,     // unique 名 :1.xx，信号 sender 靠它映射回播放器
    status: String,
    metadata: Option<Meta>,
    art_url: Option<String>,    // 上次已抓取封面的 URL，避免重复抓
}

struct MediaState {
    players: Vec<PlayerState>,
    current: Option<String>,
    preferred: Option<String>,
    track: Option<TrackInfo>,
    is_playing: bool,
    anchor_pos_ms: f64,
    anchor_instant: Instant,
    rate: f64,
    album_color: Option<Rgb>,
    on_event: Arc<dyn Fn(MediaEvent) + Send + Sync>,
}

enum MediaCmd {
    SetPreferred(Option<String>),
    Shutdown,
}

pub struct MediaWatcher {
    inner: Arc<Mutex<MediaState>>,
    cmd_tx: Sender<MediaCmd>,
}

impl MediaWatcher {
    /// 连接会话总线并完成首轮播放器枚举；连不上返回 Err（watch 命令据此报错退出，与 .NET 版一致）。
    pub fn new(
        preferred_app: Option<String>,
        on_event: impl Fn(MediaEvent) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let mut conn = RpcConn::session_conn(CALL_TIMEOUT)
            .map_err(|e| format!("{e:?}"))?;

        for rule in [
            "type='signal',sender='org.freedesktop.DBus',interface='org.freedesktop.DBus',member='NameOwnerChanged',path='/org/freedesktop/DBus'",
            "type='signal',interface='org.freedesktop.DBus.Properties',member='PropertiesChanged',path='/org/mpris/MediaPlayer2'",
            "type='signal',interface='org.mpris.MediaPlayer2.Player',member='Seeked',path='/org/mpris/MediaPlayer2'",
        ] {
            let mut msg = standard_messages::add_match(rule);
            send_and_wait(&mut conn, &mut msg);
        }

        let inner = Arc::new(Mutex::new(MediaState {
            players: Vec::new(),
            current: None,
            preferred: preferred_app,
            track: None,
            is_playing: false,
            anchor_pos_ms: 0.0,
            anchor_instant: Instant::now(),
            rate: 1.0,
            album_color: None,
            on_event: Arc::new(on_event),
        }));

        // 首轮枚举（同步完成，行为对齐 .NET CreateAsync）
        let mut reanchors: Vec<String> = Vec::new();
        if let Some(names) = list_names(&mut conn) {
            for name in names.iter().filter(|n| is_player_name(n)) {
                add_player(&mut conn, &inner, name, &mut reanchors);
            }
        }
        select_player(&inner, &mut reanchors);
        process_reanchors(&mut conn, &inner, &mut reanchors);

        let (cmd_tx, cmd_rx) = mpsc::channel::<MediaCmd>();
        let inner_thread = Arc::clone(&inner);
        thread::spawn(move || media_loop(conn, inner_thread, cmd_rx));

        Ok(Self { inner, cmd_tx })
    }

    pub fn set_preferred_app(&self, app: Option<String>) {
        let _ = self.cmd_tx.send(MediaCmd::SetPreferred(app));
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
        self.inner
            .lock()
            .map(|s| s.players.iter().map(|p| p.name.clone()).collect())
            .unwrap_or_default()
    }
}

impl Drop for MediaWatcher {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(MediaCmd::Shutdown);
    }
}

fn is_player_name(name: &str) -> bool {
    name.starts_with("org.mpris.MediaPlayer2.")
}

fn media_loop(mut conn: RpcConn, inner: Arc<Mutex<MediaState>>, cmd_rx: Receiver<MediaCmd>) {
    let mut reanchors: Vec<String> = Vec::new();
    loop {
        // 命令通道（非阻塞检查，靠下面的 refill 超时节拍）
        loop {
            match cmd_rx.try_recv() {
                Ok(MediaCmd::SetPreferred(app)) => {
                    if let Ok(mut s) = inner.lock() {
                        s.preferred = app;
                    }
                    select_player(&inner, &mut reanchors);
                }
                Ok(MediaCmd::Shutdown) => return,
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }

        match conn.try_refill_once(Timeout::Duration(Duration::from_millis(200))) {
            Ok(_) => {}
            Err(rustbus::connection::Error::TimedOut) => {}
            Err(_) => {
                // 会话总线断开（通常是注销/总线重启）：清空状态后退出媒体线程。
                clear_all(&inner);
                return;
            }
        }

        while let Some(sig) = conn.try_get_signal() {
            handle_signal(&mut conn, &inner, sig, &mut reanchors);
        }
        process_reanchors(&mut conn, &inner, &mut reanchors);
    }
}

fn clear_all(inner: &Arc<Mutex<MediaState>>) {
    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
        s.players.clear();
        s.current = None;
        s.track = None;
        s.is_playing = false;
        s.album_color = None;
        Arc::clone(&s.on_event)
    };
    cb(MediaEvent::TrackChanged);
    cb(MediaEvent::PlaybackChanged);
}

fn handle_signal(
    conn: &mut RpcConn,
    inner: &Arc<Mutex<MediaState>>,
    sig: MarshalledMessage,
    reanchors: &mut Vec<String>,
) {
    let interface = sig.dynheader.interface.as_deref().unwrap_or("");
    let member = sig.dynheader.member.as_deref().unwrap_or("");
    match (interface, member) {
        ("org.freedesktop.DBus", "NameOwnerChanged") => {
            let mut parser = sig.body.parser();
            let (Ok(name), Ok(old), Ok(new)) = (
                parser.get::<String>(),
                parser.get::<String>(),
                parser.get::<String>(),
            ) else { return; };
            if !is_player_name(&name) {
                return;
            }
            if old.is_empty() && !new.is_empty() {
                add_player(conn, inner, &name, reanchors);
                select_player(inner, reanchors);
            } else if !old.is_empty() && new.is_empty() {
                if let Ok(mut s) = inner.lock() {
                    s.players.retain(|p| p.name != name);
                }
                select_player(inner, reanchors);
            } else if !new.is_empty() {
                // 所有者变更（播放器重启）：更新 unique 映射并重新拉属性
                if let Ok(mut s) = inner.lock() {
                    if let Some(p) = s.players.iter_mut().find(|p| p.name == name) {
                        p.unique = Some(new);
                    }
                }
                if let Some(all) = get_all(conn, &name) {
                    apply_all(inner, &name, all);
                }
                select_player(inner, reanchors);
            }
        }
        ("org.freedesktop.DBus.Properties", "PropertiesChanged") => {
            let sender = sig.dynheader.sender.clone().unwrap_or_default();
            let mut parser = sig.body.parser();
            let Ok(changed_interface) = parser.get::<String>() else { return; };
            if changed_interface != PLAYER_INTERFACE {
                return;
            }
            let Ok(changed) = parser.get::<HashMap<String, Variant>>() else { return; };
            let Some(player_name) = player_name_by_unique(inner, &sender) else { return; };
            let props = parse_props(&changed);
            on_properties_changed(inner, &player_name, props, reanchors);
        }
        ("org.mpris.MediaPlayer2.Player", "Seeked") => {
            let sender = sig.dynheader.sender.clone().unwrap_or_default();
            let Some(player_name) = player_name_by_unique(inner, &sender) else { return; };
            let is_current = inner.lock().map(|s| s.current.as_deref() == Some(player_name.as_str())).unwrap_or(false);
            if !is_current {
                return;
            }
            if let Ok(pos_us) = sig.body.parser().get::<i64>() {
                reanchor(inner, pos_us as f64 / 1000.0);
            }
        }
        _ => {}
    }
}

fn player_name_by_unique(inner: &Arc<Mutex<MediaState>>, unique: &str) -> Option<String> {
    let s = inner.lock().ok()?;
    s.players
        .iter()
        .find(|p| p.unique.as_deref() == Some(unique))
        .map(|p| p.name.clone())
}

fn add_player(
    conn: &mut RpcConn,
    inner: &Arc<Mutex<MediaState>>,
    name: &str,
    _reanchors: &mut Vec<String>,
) {
    {
        let Ok(mut s) = inner.lock() else { return; };
        if s.players.iter().any(|p| p.name == name) {
            return;
        }
        s.players.push(PlayerState {
            name: name.to_string(),
            unique: None,
            status: "Stopped".to_string(),
            metadata: None,
            art_url: None,
        });
    }
    if let Some(unique) = get_name_owner(conn, name) {
        if let Ok(mut s) = inner.lock() {
            if let Some(p) = s.players.iter_mut().find(|p| p.name == name) {
                p.unique = Some(unique);
            }
        }
    }
    if let Some(all) = get_all(conn, name) {
        apply_all(inner, name, all);
    }
}

/// 从 a{sv} 提取出的自有属性（Variant 借用消息缓冲，必须在消息存活时转成自有数据）。
#[derive(Default)]
struct Props {
    status: Option<String>,
    metadata: Option<Meta>,
    rate: Option<f64>,
}

fn parse_props(dict: &HashMap<String, Variant>) -> Props {
    Props {
        status: dict.get("PlaybackStatus").and_then(var_string),
        metadata: dict.get("Metadata").and_then(var_metadata),
        rate: dict.get("Rate").and_then(var_f64),
    }
}

fn apply_all(inner: &Arc<Mutex<MediaState>>, name: &str, props: Props) {
    if let Ok(mut s) = inner.lock() {
        if let Some(r) = props.rate {
            if r > 0.0 {
                s.rate = r;
            }
        }
        if let Some(p) = s.players.iter_mut().find(|p| p.name == name) {
            if let Some(st) = props.status {
                p.status = st;
            }
            if props.metadata.is_some() {
                p.metadata = props.metadata;
            }
        }
    }
}

fn on_properties_changed(
    inner: &Arc<Mutex<MediaState>>,
    player_name: &str,
    props: Props,
    reanchors: &mut Vec<String>,
) {
    let metadata_changed = props.metadata.is_some();
    let status_changed = props.status.is_some();
    let status_now;
    {
        let Ok(mut s) = inner.lock() else { return; };
        if let Some(r) = props.rate {
            if r > 0.0 {
                s.rate = r;
            }
        }
        let Some(p) = s.players.iter_mut().find(|p| p.name == player_name) else { return; };
        if props.metadata.is_some() {
            p.metadata = props.metadata;
        }
        if let Some(st) = props.status {
            p.status = st;
        }
        status_now = p.status.clone();
    }

    let is_current = inner.lock().map(|s| s.current.as_deref() == Some(player_name)).unwrap_or(false);
    // 有播放器开始播放时抢占当前会话（对应 SMTC 的 CurrentSession 语义，与 .NET 版一致）
    if status_changed && status_now == "Playing" && !is_current {
        select_player(inner, reanchors);
        return;
    }
    if !is_current {
        return;
    }
    if metadata_changed {
        refresh_track(inner, player_name);
    }
    if status_changed {
        set_playing(inner, status_now == "Playing");
        reanchors.push(player_name.to_string());
    }
    if metadata_changed {
        reanchors.push(player_name.to_string());
    }
}

fn select_player(inner: &Arc<Mutex<MediaState>>, reanchors: &mut Vec<String>) {
    let target: Option<String> = {
        let Ok(mut s) = inner.lock() else { return; };
        let mut target: Option<String> = None;
        if let Some(pref) = s.preferred.clone().filter(|p| !p.is_empty()) {
            let pref_low = pref.to_lowercase();
            target = s
                .players
                .iter()
                .find(|p| p.name.to_lowercase().contains(&pref_low))
                .map(|p| p.name.clone());
        }
        if target.is_none() {
            target = s
                .players
                .iter()
                .find(|p| p.status == "Playing")
                .or_else(|| s.players.first())
                .map(|p| p.name.clone());
        }
        s.current = target.clone();
        target
    };

    match target {
        None => {
            set_playing(inner, false);
            if let Ok(mut s) = inner.lock() {
                s.album_color = None;
            }
            set_track(inner, None);
        }
        Some(name) => {
            refresh_track(inner, &name);
            let playing = inner
                .lock()
                .ok()
                .and_then(|s| s.players.iter().find(|p| p.name == name).map(|p| p.status == "Playing"))
                .unwrap_or(false);
            set_playing(inner, playing);
            reanchors.push(name);
        }
    }
}

fn refresh_track(inner: &Arc<Mutex<MediaState>>, player_name: &str) {
    let meta = {
        let Ok(s) = inner.lock() else { return; };
        s.players.iter().find(|p| p.name == player_name).and_then(|p| p.metadata.clone())
    };
    let Some(meta) = meta else {
        set_track(inner, None);
        return;
    };
    if meta.title.trim().is_empty() {
        set_track(inner, None);
        return;
    }
    let new_track = TrackInfo {
        app_id: player_name.to_string(),
        title: meta.title.trim().to_string(),
        artist: meta.artist.trim().to_string(),
        album: meta.album.trim().to_string(),
        duration_ms: meta.duration_ms,
    };
    let song_changed = {
        let Ok(s) = inner.lock() else { return; };
        s.track.as_ref().map(|t| !t.same_song(&new_track)).unwrap_or(true)
    };
    set_track(inner, Some(new_track.clone()));

    // 封面取色：切歌或尚无颜色、且 artUrl 变化时抓取（与 .NET 版一致）
    let need_fetch = {
        let Ok(mut s) = inner.lock() else { return; };
        let album_none = s.album_color.is_none();
        match s.players.iter_mut().find(|p| p.name == player_name) {
            Some(p) if (song_changed || album_none) && p.art_url != meta.art_url => {
                p.art_url = meta.art_url.clone();
                true
            }
            _ => false,
        }
    };
    if need_fetch {
        let inner_clone = Arc::clone(inner);
        let art_url = meta.art_url.clone();
        thread::spawn(move || fetch_album_color(inner_clone, new_track, art_url));
    }
}

fn fetch_album_color(inner: Arc<Mutex<MediaState>>, for_track: TrackInfo, art_url: Option<String>) {
    let mut color = None;
    if let Some(url) = art_url.as_deref().filter(|u| !u.is_empty()) {
        let bytes = if let Some(path) = url.strip_prefix("file://") {
            std::fs::read(percent_decode(path)).ok()
        } else if url.starts_with("http") {
            http::get_bytes(url, 6000)
        } else {
            None
        };
        if let Some(bytes) = bytes {
            color = album::pick_from_image_bytes(&bytes);
        }
    }
    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
        // 已经切歌则丢弃
        if s.track.as_ref().map(|t| !t.same_song(&for_track)).unwrap_or(true) {
            return;
        }
        if s.album_color == color {
            return;
        }
        s.album_color = color;
        Arc::clone(&s.on_event)
    };
    cb(MediaEvent::AlbumColorChanged);
}

fn set_track(inner: &Arc<Mutex<MediaState>>, track: Option<TrackInfo>) {
    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
        let changed = match (&track, &s.track) {
            (Some(a), Some(b)) => !a.same_song(b),
            (None, None) => false,
            _ => true,
        };
        if !changed {
            if let (Some(new), Some(old)) = (&track, &mut s.track) {
                if new.duration_ms > 0 {
                    old.duration_ms = new.duration_ms;
                    old.album = new.album.clone();
                }
            }
            return;
        }
        s.track = track;
        Arc::clone(&s.on_event)
    };
    cb(MediaEvent::TrackChanged);
}

fn set_playing(inner: &Arc<Mutex<MediaState>>, playing: bool) {
    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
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

fn reanchor(inner: &Arc<Mutex<MediaState>>, pos_ms: f64) {
    let cb = {
        let Ok(mut s) = inner.lock() else { return; };
        s.anchor_pos_ms = pos_ms.max(0.0);
        s.anchor_instant = Instant::now();
        Arc::clone(&s.on_event)
    };
    cb(MediaEvent::PlaybackChanged);
}

fn process_reanchors(conn: &mut RpcConn, inner: &Arc<Mutex<MediaState>>, reanchors: &mut Vec<String>) {
    if reanchors.is_empty() {
        return;
    }
    let names: Vec<String> = std::mem::take(reanchors);
    // 只对当前播放器锚定（与 .NET 版 ReanchorFromPlayerAsync 的 CurrentName 检查一致）
    let current = inner.lock().ok().and_then(|s| s.current.clone());
    let Some(current) = current else { return; };
    if !names.iter().any(|n| n == &current) {
        return;
    }
    if let Some(pos_us) = get_position(conn, &current) {
        let still_current = inner.lock().map(|s| s.current.as_deref() == Some(current.as_str())).unwrap_or(false);
        if still_current {
            reanchor(inner, pos_us as f64 / 1000.0);
        }
    }
}

// ---- D-Bus 方法调用 ----

fn send_and_wait(conn: &mut RpcConn, msg: &mut MarshalledMessage) -> Option<MarshalledMessage> {
    let serial = conn.send_message(msg).ok()?.write_all().ok()?;
    let resp = conn.wait_response(serial, CALL_TIMEOUT).ok()?;
    if resp.typ == MessageType::Error {
        return None;
    }
    Some(resp)
}

fn call(
    conn: &mut RpcConn,
    dest: &str,
    path: &str,
    interface: &str,
    member: &str,
    params: &[&str],
) -> Option<MarshalledMessage> {
    let mut msg = MessageBuilder::new()
        .call(member)
        .with_interface(interface)
        .on(path)
        .at(dest)
        .build();
    for p in params {
        msg.body.push_param(*p).ok()?;
    }
    send_and_wait(conn, &mut msg)
}

fn list_names(conn: &mut RpcConn) -> Option<Vec<String>> {
    let mut msg = standard_messages::list_names();
    let resp = send_and_wait(conn, &mut msg)?;
    resp.body.parser().get::<Vec<String>>().ok()
}

fn get_name_owner(conn: &mut RpcConn, name: &str) -> Option<String> {
    let resp = call(conn, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetNameOwner", &[name])?;
    resp.body.parser().get::<String>().ok()
}

fn get_all(conn: &mut RpcConn, player: &str) -> Option<Props> {
    let resp = call(conn, player, PLAYER_PATH, PROPS_INTERFACE, "GetAll", &[PLAYER_INTERFACE])?;
    let dict = resp.body.parser().get::<HashMap<String, Variant>>().ok()?;
    Some(parse_props(&dict))
}

fn get_position(conn: &mut RpcConn, player: &str) -> Option<i64> {
    let resp = call(conn, player, PLAYER_PATH, PROPS_INTERFACE, "Get", &[PLAYER_INTERFACE, "Position"])?;
    let variant = resp.body.parser().get::<Variant>().ok()?;
    var_i64(&variant)
}

// ---- Variant 解析 ----

fn var_string(v: &Variant) -> Option<String> {
    v.get::<String>().ok()
}

/// rustbus 未给 f64 实现 Unmarshal（D-Bus double 签名 'd'），自己补一个包装类型。
struct DbF64(f64);

impl rustbus::Signature for DbF64 {
    fn signature() -> rustbus::signature::Type {
        rustbus::signature::Type::Base(rustbus::signature::Base::Double)
    }
    fn alignment() -> usize {
        8
    }
}

impl<'buf, 'fds> rustbus::Unmarshal<'buf, 'fds> for DbF64 {
    fn unmarshal(
        ctx: &mut rustbus::wire::unmarshal::UnmarshalContext<'fds, 'buf>,
    ) -> rustbus::wire::unmarshal::UnmarshalResult<Self> {
        let padding = ctx.align_to(8)?;
        if ctx.offset + 8 > ctx.buf.len() {
            return Err(rustbus::wire::errors::UnmarshalError::NotEnoughBytes);
        }
        let bytes: [u8; 8] = ctx.buf[ctx.offset..ctx.offset + 8].try_into().unwrap();
        ctx.offset += 8;
        let val = match ctx.byteorder {
            rustbus::ByteOrder::LittleEndian => f64::from_le_bytes(bytes),
            rustbus::ByteOrder::BigEndian => f64::from_be_bytes(bytes),
        };
        Ok((padding + 8, DbF64(val)))
    }
}

fn var_f64(v: &Variant) -> Option<f64> {
    v.get::<DbF64>().ok().map(|d| d.0)
}

fn var_i64(v: &Variant) -> Option<i64> {
    if let Ok(x) = v.get::<i64>() {
        return Some(x);
    }
    v.get::<u64>().ok().map(|x| x as i64)
}

fn var_metadata(v: &Variant) -> Option<Meta> {
    let dict = v.get::<HashMap<String, Variant>>().ok()?;
    Some(parse_metadata(&dict))
}

fn parse_metadata(dict: &HashMap<String, Variant>) -> Meta {
    let title = dict.get("xesam:title").and_then(var_string).unwrap_or_default();
    let artist = dict
        .get("xesam:artist")
        .map(|v| {
            if let Ok(arr) = v.get::<Vec<String>>() {
                arr.join(", ")
            } else {
                var_string(v).unwrap_or_default()
            }
        })
        .unwrap_or_default();
    let album = dict.get("xesam:album").and_then(var_string).unwrap_or_default();
    let duration_ms = dict
        .get("mpris:length")
        .and_then(var_i64)
        .map(|us| (us / 1000).max(0))
        .unwrap_or(0);
    let art_url = dict
        .get("mpris:artUrl")
        .and_then(var_string)
        .filter(|s| !s.is_empty());
    Meta { title, artist, album, duration_ms, art_url }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
