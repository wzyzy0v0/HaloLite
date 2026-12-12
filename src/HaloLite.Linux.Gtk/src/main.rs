mod common;
mod config;
mod device_page;
mod ipc;
mod light_page;
mod sync_page;

use common::{status_text, Ctx};
use gtk4::prelude::*;
use libadwaita as adw;
use serde_json::json;
use std::cell::Cell;
use std::rc::Rc;

// HaloLite Linux GUI（GTK4 + libadwaita 瘦客户端）：
// 状态与命令走守护进程 IPC（Unix socket），设置读写 config.json 后通知守护进程重读。
// 守护进程不在时自动拉起同目录的 `halolite watch`，GUI 关闭后守护进程继续常驻。

const PAGES: [(&str, &str); 3] = [
    ("歌词同步", "audio-x-generic-symbolic"),
    ("灯光", "display-brightness-symbolic"),
    ("设备", "computer-symbolic"),
];

fn main() -> gtk4::glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("io.github.wzyzy0v0.HaloLite")
        .build();
    app.connect_activate(build_ui);
    app.run()
}

fn build_ui(app: &adw::Application) {
    let toast = adw::ToastOverlay::new();
    let ctx = Ctx::new(toast.clone());

    let (sync, sync_refs) = sync_page::build(&ctx);
    let light = light_page::build(&ctx);
    let (device, device_refs) = device_page::build(&ctx);
    let sync_refs = Rc::new(sync_refs);
    let device_refs = Rc::new(device_refs);

    let stack = gtk4::Stack::new();
    stack.set_transition_type(gtk4::StackTransitionType::Crossfade);
    stack.add_named(&sync, Some("sync"));
    stack.add_named(&light, Some("light"));
    stack.add_named(&device, Some("device"));

    let title = adw::WindowTitle::new("歌词同步", "");
    let content_header = adw::HeaderBar::new();
    content_header.set_title_widget(Some(&title));
    let content_toolbar = adw::ToolbarView::new();
    content_toolbar.add_top_bar(&content_header);
    content_toolbar.set_content(Some(&stack));
    let content_page = adw::NavigationPage::new(&content_toolbar, "HaloLite");

    // 侧边栏
    let sidebar_status = gtk4::Label::new(Some("正在连接守护进程…"));
    sidebar_status.add_css_class("dim-label");
    sidebar_status.set_wrap(true);
    sidebar_status.set_xalign(0.0);
    sidebar_status.set_margin_start(18);
    sidebar_status.set_margin_end(18);
    sidebar_status.set_margin_bottom(14);

    let nav = gtk4::ListBox::new();
    nav.add_css_class("navigation-sidebar");
    nav.set_selection_mode(gtk4::SelectionMode::Single);
    for (label, icon) in PAGES {
        let row = gtk4::ListBoxRow::new();
        let hbox = gtk4::Box::new(gtk4::Orientation::Horizontal, 12);
        hbox.set_margin_start(6);
        hbox.set_margin_end(6);
        hbox.set_margin_top(4);
        hbox.set_margin_bottom(4);
        hbox.append(&gtk4::Image::from_icon_name(icon));
        hbox.append(&gtk4::Label::new(Some(label)));
        row.set_child(Some(&hbox));
        nav.append(&row);
    }
    nav.select_row(nav.row_at_index(0).as_ref());

    let sidebar_box = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    let heading = gtk4::Label::new(Some("HaloLite"));
    heading.add_css_class("title-2");
    heading.set_xalign(0.0);
    heading.set_margin_start(18);
    heading.set_margin_top(18);
    let sub = gtk4::Label::new(Some("Halo 像素屏控制器"));
    sub.add_css_class("dim-label");
    sub.set_xalign(0.0);
    sub.set_margin_start(18);
    sub.set_margin_bottom(12);
    sidebar_box.append(&heading);
    sidebar_box.append(&sub);
    sidebar_box.append(&nav);
    let spacer = gtk4::Box::new(gtk4::Orientation::Vertical, 0);
    spacer.set_vexpand(true);
    sidebar_box.append(&spacer);
    sidebar_box.append(&sidebar_status);

    let sidebar_header = adw::HeaderBar::new();
    sidebar_header.set_show_title(false);
    let sidebar_toolbar = adw::ToolbarView::new();
    sidebar_toolbar.add_top_bar(&sidebar_header);
    sidebar_toolbar.set_content(Some(&sidebar_box));
    let sidebar_page = adw::NavigationPage::new(&sidebar_toolbar, "HaloLite");

    let split = adw::NavigationSplitView::new();
    split.set_sidebar(Some(&sidebar_page));
    split.set_content(Some(&content_page));
    split.set_min_sidebar_width(220.0);
    split.set_max_sidebar_width(260.0);

    {
        let stack = stack.clone();
        let title = title.clone();
        let split_c = split.clone();
        nav.connect_row_selected(move |_, row| {
            if let Some(row) = row {
                let idx = row.index() as usize;
                let names = ["sync", "light", "device"];
                stack.set_visible_child_name(names[idx]);
                title.set_title(PAGES[idx].0);
                if split_c.is_collapsed() {
                    split_c.set_show_content(true);
                }
            }
        });
    }

    toast.set_child(Some(&split));

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("HaloLite")
        .default_width(980)
        .default_height(660)
        .content(&toast)
        .build();
    window.present();

    // 拉起守护进程（不在时），随后每秒轮询状态
    std::thread::spawn(|| {
        ipc::ensure_daemon();
    });

    let polling = Rc::new(Cell::new(false));
    let ctx_poll = ctx.clone();
    gtk4::glib::timeout_add_seconds_local(1, move || {
        if !polling.get() {
            polling.set(true);
            let ctx = ctx_poll.clone();
            let sync_refs = sync_refs.clone();
            let device_refs = device_refs.clone();
            let sidebar_status = sidebar_status.clone();
            let polling = polling.clone();
            gtk4::glib::spawn_future_local(async move {
                match ctx.call(json!({ "Action": "get_state" })).await {
                    Ok(resp) => {
                        if let Some(snap) = resp.get("Snapshot") {
                            sync_page::apply_snapshot(&sync_refs, snap);
                            device_page::apply_snapshot(&device_refs, snap);
                            let status = snap.get("Status").and_then(|v| v.as_str()).unwrap_or("");
                            let track = snap.get("TrackTitle").and_then(|v| v.as_str());
                            sidebar_status.set_text(&match track {
                                Some(t) => format!("{} · {t}", status_text(status)),
                                None => status_text(status).to_string(),
                            });
                        }
                    }
                    Err(_) => {
                        sync_page::apply_offline(&sync_refs);
                        device_page::apply_offline(&device_refs);
                        sidebar_status.set_text("守护进程未运行");
                    }
                }
                polling.set(false);
            });
        }
        gtk4::glib::ControlFlow::Continue
    });
}
