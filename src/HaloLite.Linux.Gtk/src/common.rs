use crate::config::{parse_hex, to_hex, Config};
use crate::ipc::IpcClient;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde_json::{json, Value};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

// 三页共享的上下文：配置、IPC、toast 反馈。页面只通过这里读写设置与发命令。

pub struct Ctx {
    pub config: RefCell<Config>,
    pub ipc: Arc<IpcClient>,
    toast: adw::ToastOverlay,
}

impl Ctx {
    pub fn new(toast: adw::ToastOverlay) -> Rc<Self> {
        Rc::new(Self {
            config: RefCell::new(Config::load()),
            ipc: Arc::new(IpcClient::new()),
            toast,
        })
    }

    pub fn toast(&self, msg: &str) {
        if !msg.is_empty() {
            self.toast.add_toast(adw::Toast::new(msg));
        }
    }

    /// 保存配置并通知守护进程重读（设置类改动的统一路径）。
    pub fn save_and_reload(self: &Rc<Self>) {
        self.config.borrow_mut().save();
        let ctx = self.clone();
        gtk4::glib::spawn_future_local(async move {
            let _ = ctx.call(json!({ "Action": "reload_settings" })).await;
        });
    }

    /// 在阻塞线程执行 IPC，回到主线程拿结果。
    pub async fn call(&self, req: Value) -> Result<Value, String> {
        let ipc = self.ipc.clone();
        match gtk4::gio::spawn_blocking(move || ipc.call(req)).await {
            Ok(r) => r,
            Err(_) => Err("内部错误".into()),
        }
    }

    /// 发命令并把结果/错误 toast 出来；成功时显示 ok_msg（为空则不提示）。
    pub fn command(self: &Rc<Self>, req: Value, ok_msg: &'static str) {
        let ctx = self.clone();
        gtk4::glib::spawn_future_local(async move {
            match ctx.call(req).await {
                Ok(_) => ctx.toast(ok_msg),
                Err(e) => ctx.toast(&e),
            }
        });
    }
}

pub const LAYOUTS: [(&str, &str); 5] = [
    ("居中", "Center"),
    ("左对齐", "Left"),
    ("右对齐", "Right"),
    ("拉伸", "Stretch"),
    ("滚动", "ScrollRightToLeft"),
];

pub const SCENES: [(&str, &str); 9] = [
    ("时钟", "Clock"), ("游戏", "Game"), ("工作", "Work"), ("阅读", "Read"),
    ("猫", "Cats"), ("狗", "Dogs"), ("表情包", "Memes"), ("赛博", "Cyber"), ("波浪", "Waves"),
];

pub const DELAYS: [(&str, Option<f64>); 5] = [
    ("不切回", None), ("3 秒", Some(3.0)), ("5 秒", Some(5.0)),
    ("10 秒", Some(10.0)), ("30 秒", Some(30.0)),
];

pub const EFFECTS: [(&str, &str); 6] = [
    ("呼吸", "Breathing"), ("色彩潮汐", "ColorTide"), ("静态", "Static"),
    ("涟漪", "Ripple"), ("流光", "Flow"), ("律动", "Dynamic"),
];

pub const ALBUM_EFFECTS: [(&str, &str); 2] = [("呼吸", "Breathing"), ("静态", "Static")];

pub const BRIGHTNESS: [(&str, &str); 3] =
    [("低", "Low"), ("中", "Medium"), ("高", "High")];

/// 预置色板（与 Avalonia 版一致，取自 GNOME 调色板）。
pub const PALETTE: [&str; 8] = [
    "#66AFFF", "#3584E4", "#33D17A", "#F6D32D",
    "#FF7800", "#E01B24", "#9141AC", "#FFFFFF",
];

pub fn status_text(status: &str) -> &str {
    match status {
        "NoDevice" => "未连接设备",
        "Idle" => "待机",
        "Searching" => "正在搜索歌词",
        "Lyrics" => "歌词同步中",
        "NoLyrics" => "未找到歌词",
        "Paused" => "已暂停",
        other => other,
    }
}

pub fn group(title: &str) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::new();
    g.set_title(title);
    g
}

pub fn combo_row(
    title: &str,
    subtitle: Option<&str>,
    labels: &[&str],
    selected: usize,
    on_change: impl Fn(usize) + 'static,
) -> adw::ComboRow {
    let row = adw::ComboRow::new();
    row.set_title(title);
    if let Some(s) = subtitle {
        row.set_subtitle(s);
    }
    row.set_model(Some(&gtk4::StringList::new(labels)));
    row.set_selected(selected.min(labels.len().saturating_sub(1)) as u32);
    row.connect_selected_notify(move |r| on_change(r.selected() as usize));
    row
}

pub fn switch_row(
    title: &str,
    subtitle: Option<&str>,
    active: bool,
    on_change: impl Fn(bool) + 'static,
) -> adw::SwitchRow {
    let row = adw::SwitchRow::new();
    row.set_title(title);
    if let Some(s) = subtitle {
        row.set_subtitle(s);
    }
    row.set_active(active);
    row.connect_active_notify(move |r| on_change(r.is_active()));
    row
}

pub fn spin_row(
    title: &str,
    subtitle: Option<&str>,
    min: f64,
    max: f64,
    step: f64,
    value: f64,
    on_change: impl Fn(f64) + 'static,
) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(min, max, step);
    row.set_title(title);
    if let Some(s) = subtitle {
        row.set_subtitle(s);
    }
    row.set_value(value);
    row.connect_value_notify(move |r| on_change(r.value()));
    row
}

pub fn info_row(title: &str) -> adw::ActionRow {
    let row = adw::ActionRow::new();
    row.set_title(title);
    row.set_subtitle("—");
    row
}

pub fn flat_button(label: &str) -> gtk4::Button {
    let b = gtk4::Button::with_label(label);
    b.set_valign(gtk4::Align::Center);
    b
}

pub fn suggested_button(label: &str) -> gtk4::Button {
    let b = flat_button(label);
    b.add_css_class("suggested-action");
    b
}

fn rgba_of(hex: &str) -> gtk4::gdk::RGBA {
    let (r, g, b) = parse_hex(hex).unwrap_or((0x66, 0xAF, 0xFF));
    gtk4::gdk::RGBA::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0)
}

fn hex_of(rgba: &gtk4::gdk::RGBA) -> String {
    to_hex(
        (rgba.red() * 255.0).round() as u8,
        (rgba.green() * 255.0).round() as u8,
        (rgba.blue() * 255.0).round() as u8,
    )
}

/// 颜色行：色板圆点 + hex 输入 + 系统取色器。返回行与一个外部设值函数
/// （同步颜色等场景需要程序化更新显示）。
pub fn color_row(
    title: &str,
    subtitle: Option<&str>,
    initial: &str,
    on_change: impl Fn(String) + 'static,
) -> (adw::ActionRow, Rc<dyn Fn(&str)>) {
    let row = adw::ActionRow::new();
    row.set_title(title);
    if let Some(s) = subtitle {
        row.set_subtitle(s);
    }

    let entry = gtk4::Entry::new();
    entry.set_text(initial);
    entry.set_width_chars(9);
    entry.set_valign(gtk4::Align::Center);

    let dialog = gtk4::ColorDialog::new();
    let picker = gtk4::ColorDialogButton::new(Some(dialog));
    picker.set_rgba(&rgba_of(initial));
    picker.set_valign(gtk4::Align::Center);

    let on_change = Rc::new(on_change);
    let updating = Rc::new(std::cell::Cell::new(false));

    // 色板
    let swatches = gtk4::Box::new(gtk4::Orientation::Horizontal, 6);
    swatches.set_valign(gtk4::Align::Center);
    for hex in PALETTE {
        let btn = gtk4::Button::new();
        btn.set_size_request(22, 22);
        btn.set_valign(gtk4::Align::Center);
        btn.add_css_class("halolite-swatch");
        // 每颗色点用内联 CSS 上色（类名唯一化）
        let class = format!("sw-{}", &hex[1..]);
        btn.add_css_class(&class);
        let provider = gtk4::CssProvider::new();
        provider.load_from_string(&format!(
            ".{class} {{ background: {hex}; border-radius: 9999px; padding: 0; \
             border: 1px solid alpha(currentColor, 0.25); min-width: 22px; min-height: 22px; }}"
        ));
        gtk4::style_context_add_provider_for_display(
            &gtk4::gdk::Display::default().unwrap(),
            &provider,
            gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
        let (entry_c, picker_c, on_c, upd) =
            (entry.clone(), picker.clone(), on_change.clone(), updating.clone());
        btn.connect_clicked(move |_| {
            upd.set(true);
            entry_c.set_text(hex);
            picker_c.set_rgba(&rgba_of(hex));
            upd.set(false);
            on_c(hex.to_string());
        });
        swatches.append(&btn);
    }

    {
        let (picker_c, on_c, upd) = (picker.clone(), on_change.clone(), updating.clone());
        entry.connect_activate(move |e| {
            let text = e.text().to_string();
            if let Some((r, g, b)) = parse_hex(&text) {
                let hex = to_hex(r, g, b);
                upd.set(true);
                e.set_text(&hex);
                picker_c.set_rgba(&rgba_of(&hex));
                upd.set(false);
                on_c(hex);
            }
        });
    }
    {
        let (entry_c, on_c, upd) = (entry.clone(), on_change.clone(), updating.clone());
        picker.connect_rgba_notify(move |p| {
            if upd.get() {
                return;
            }
            let hex = hex_of(&p.rgba());
            entry_c.set_text(&hex);
            on_c(hex);
        });
    }

    row.add_suffix(&swatches);
    row.add_suffix(&entry);
    row.add_suffix(&picker);

    let setter: Rc<dyn Fn(&str)> = {
        let (entry_c, picker_c, upd) = (entry.clone(), picker.clone(), updating.clone());
        Rc::new(move |hex: &str| {
            upd.set(true);
            entry_c.set_text(hex);
            picker_c.set_rgba(&rgba_of(hex));
            upd.set(false);
        })
    };
    (row, setter)
}

pub fn index_of<T: PartialEq>(items: &[(&str, T)], value: &T) -> usize {
    items.iter().position(|(_, v)| v == value).unwrap_or(0)
}
