use crate::common::*;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;

pub struct SyncRefs {
    pub device: adw::ActionRow,
    pub player: adw::ActionRow,
    pub track: adw::ActionRow,
    pub lyric: adw::ActionRow,
    pub state: adw::ActionRow,
}

pub fn build(ctx: &Rc<Ctx>) -> (adw::PreferencesPage, SyncRefs) {
    let page = adw::PreferencesPage::new();
    let cfg = ctx.config.borrow().clone();

    // 状态
    let g = group("状态");
    let device = info_row("设备");
    let player = info_row("播放器");
    let track = info_row("当前歌曲");
    let lyric = info_row("当前歌词");
    let state = info_row("引擎状态");
    for r in [&device, &player, &track, &lyric, &state] {
        g.add(r);
    }
    page.add(&g);

    // 同步开关
    let g = group("同步");
    {
        let c = ctx.clone();
        g.add(&switch_row(
            "推送到屏幕",
            Some("关闭后引擎继续运行，只是不再刷新像素屏"),
            cfg.push_enabled,
            move |on| {
                c.config.borrow_mut().push_enabled = on;
                c.config.borrow_mut().save();
                c.command(json!({ "Action": "set_push", "BoolVal": on }), "");
            },
        ));
    }
    {
        let c = ctx.clone();
        g.add(&switch_row("无歌词时显示歌名", Some("长歌名自动滚动"), cfg.show_title_when_no_lyrics, move |on| {
            c.config.borrow_mut().show_title_when_no_lyrics = on;
            c.save_and_reload();
        }));
    }
    {
        let c = ctx.clone();
        g.add(&switch_row("封面色同步氛围灯", Some("切歌时从专辑封面提取主色"), cfg.sync_ambient_with_album_color, move |on| {
            c.config.borrow_mut().sync_ambient_with_album_color = on;
            c.save_and_reload();
        }));
    }
    {
        let c = ctx.clone();
        g.add(&switch_row("封面色同步文字色", Some("像素屏文字颜色跟随封面主色"), cfg.sync_screen_with_album_color, move |on| {
            c.config.borrow_mut().sync_screen_with_album_color = on;
            c.save_and_reload();
        }));
    }
    page.add(&g);

    // 封面联动氛围灯
    let g = group("封面联动氛围灯");
    {
        let c = ctx.clone();
        let labels: Vec<&str> = ALBUM_EFFECTS.iter().map(|x| x.0).collect();
        g.add(&combo_row(
            "联动灯效",
            Some("仅呼吸 / 静态支持封面单色（与 Windows 版一致）"),
            &labels,
            index_of(&ALBUM_EFFECTS, &cfg.album_ambient_effect.as_str()),
            move |i| {
                c.config.borrow_mut().album_ambient_effect = ALBUM_EFFECTS[i].1.into();
                c.save_and_reload();
            },
        ));
    }
    {
        let c = ctx.clone();
        let labels: Vec<&str> = BRIGHTNESS.iter().map(|x| x.0).collect();
        g.add(&combo_row("联动亮度", None, &labels,
            index_of(&BRIGHTNESS, &cfg.album_ambient_brightness.as_str()),
            move |i| {
                c.config.borrow_mut().album_ambient_brightness = BRIGHTNESS[i].1.into();
                c.save_and_reload();
            },
        ));
    }
    {
        let c = ctx.clone();
        g.add(&spin_row("联动速度", None, 1.0, 10.0, 1.0, cfg.album_ambient_speed as f64, move |v| {
            c.config.borrow_mut().album_ambient_speed = v as i32;
            c.save_and_reload();
        }));
    }
    page.add(&g);

    // 显示
    let g = group("显示");
    {
        let c = ctx.clone();
        let (row, _) = color_row("文字颜色", None, &cfg.text_color, move |hex| {
            c.config.borrow_mut().text_color = hex;
            c.save_and_reload();
        });
        g.add(&row);
    }
    {
        let c = ctx.clone();
        let labels: Vec<&str> = LAYOUTS.iter().map(|x| x.0).collect();
        g.add(&combo_row("歌词布局", None, &labels,
            index_of(&LAYOUTS, &cfg.lyric_layout.as_str()),
            move |i| {
                c.config.borrow_mut().lyric_layout = LAYOUTS[i].1.into();
                c.save_and_reload();
            },
        ));
    }
    {
        let c = ctx.clone();
        g.add(&spin_row(
            "歌词偏移（毫秒）",
            Some("正数提前显示，负数延后"),
            -2000.0, 2000.0, 100.0, cfg.offset_ms as f64,
            move |v| {
                c.config.borrow_mut().offset_ms = v as i32;
                c.command(json!({ "Action": "set_offset", "IntVal": v as i32 }), "");
            },
        ));
    }
    {
        let c = ctx.clone();
        let labels: Vec<&str> = DELAYS.iter().map(|x| x.0).collect();
        let selected = DELAYS
            .iter()
            .position(|(_, s)| match (s, cfg.restore_delay_sec) {
                (None, None) => true,
                (Some(a), Some(b)) => (a - b).abs() < 0.5,
                _ => false,
            })
            .unwrap_or(0);
        g.add(&combo_row("暂停后切回延迟", Some("停止播放一段时间后恢复场景画面"), &labels, selected, move |i| {
            c.config.borrow_mut().restore_delay_sec = DELAYS[i].1;
            c.save_and_reload();
        }));
    }
    {
        let c = ctx.clone();
        let labels: Vec<&str> = SCENES.iter().map(|x| x.0).collect();
        g.add(&combo_row("切回场景", None, &labels,
            index_of(&SCENES, &cfg.restore_scene.as_str()),
            move |i| {
                c.config.borrow_mut().restore_scene = SCENES[i].1.into();
                c.save_and_reload();
            },
        ));
    }
    page.add(&g);

    // 播放器
    let g = group("播放器");
    let player_items = Rc::new(RefCell::new(vec!["自动".to_string()]));
    let player_combo = adw::ComboRow::new();
    player_combo.set_title("跟随的播放器");
    player_combo.set_subtitle("自动 = 跟随当前正在播放的 MPRIS 播放器");
    player_combo.set_model(Some(&gtk4::StringList::new(&["自动"])));
    {
        let c = ctx.clone();
        let items = player_items.clone();
        let loading = Rc::new(std::cell::Cell::new(true));
        let loading_c = loading.clone();
        player_combo.connect_selected_notify(move |row| {
            if loading_c.get() {
                return;
            }
            let idx = row.selected() as usize;
            let value = items.borrow().get(idx).cloned();
            c.config.borrow_mut().preferred_player =
                value.filter(|v| v != "自动");
            c.save_and_reload();
        });
        // 初始选中在 refresh_players 里校正后解除 loading
        let l = loading.clone();
        gtk4::glib::timeout_add_seconds_local(2, move || {
            l.set(false);
            gtk4::glib::ControlFlow::Break
        });
    }
    let refresh_btn = flat_button("刷新");
    {
        let c = ctx.clone();
        let combo = player_combo.clone();
        let items = player_items.clone();
        refresh_btn.connect_clicked(move |_| refresh_players(&c, &combo, &items));
    }
    player_combo.add_suffix(&refresh_btn);
    g.add(&player_combo);
    page.add(&g);

    // 初次拉播放器列表
    refresh_players(ctx, &player_combo, &player_items);

    (
        page,
        SyncRefs { device, player, track, lyric, state },
    )
}

pub fn refresh_players(ctx: &Rc<Ctx>, combo: &adw::ComboRow, items: &Rc<RefCell<Vec<String>>>) {
    let ctx = ctx.clone();
    let combo = combo.clone();
    let items = items.clone();
    gtk4::glib::spawn_future_local(async move {
        let sessions = match ctx.call(json!({ "Action": "get_sessions" })).await {
            Ok(resp) => resp
                .get("Sessions")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect::<Vec<_>>())
                .unwrap_or_default(),
            Err(_) => Vec::new(),
        };
        let mut list = vec!["自动".to_string()];
        list.extend(sessions);
        let current = ctx.config.borrow().preferred_player.clone();
        let selected = current
            .as_ref()
            .and_then(|cur| list.iter().position(|x| x == cur))
            .unwrap_or(0);
        let labels: Vec<&str> = list.iter().map(|s| s.as_str()).collect();
        combo.set_model(Some(&gtk4::StringList::new(&labels)));
        combo.set_selected(selected as u32);
        *items.borrow_mut() = list;
    });
}

pub fn apply_snapshot(refs: &SyncRefs, snap: &Value) {
    let s = |k: &str| snap.get(k).and_then(|v| v.as_str()).map(|v| v.to_string());
    let device = match (s("DeviceProduct"), s("DevicePath")) {
        (Some(p), Some(path)) => format!("{p}（{path}）"),
        (Some(p), None) => p,
        _ => "未连接".to_string(),
    };
    refs.device.set_subtitle(&device);
    refs.player.set_subtitle(s("TrackAppId").as_deref().unwrap_or("—"));
    let track = match (s("TrackTitle"), s("TrackArtist")) {
        (Some(t), Some(a)) if !a.is_empty() => format!("{t} - {a}"),
        (Some(t), _) => t,
        _ => "—".to_string(),
    };
    refs.track.set_subtitle(&track);
    refs.lyric.set_subtitle(s("CurrentText").as_deref().unwrap_or("—"));
    let mut state = status_text(s("Status").as_deref().unwrap_or("")).to_string();
    if let Some(src) = s("LyricsSource") {
        state += &format!(" · 歌词来源 {src}");
    }
    refs.state.set_subtitle(&state);
}

pub fn apply_offline(refs: &SyncRefs) {
    refs.device.set_subtitle("—");
    refs.player.set_subtitle("—");
    refs.track.set_subtitle("—");
    refs.lyric.set_subtitle("—");
    refs.state.set_subtitle("守护进程未运行");
}
