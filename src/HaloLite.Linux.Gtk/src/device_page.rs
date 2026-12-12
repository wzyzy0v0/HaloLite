use crate::common::*;
use crate::config::Config;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::rc::Rc;

pub struct DeviceRefs {
    pub product: adw::ActionRow,
    pub path: adw::ActionRow,
}

const SEND_LAYOUTS: [(&str, &str); 4] = [
    ("居中", "Center"),
    ("左对齐", "Left"),
    ("右对齐", "Right"),
    ("滚动", "ScrollRightToLeft"),
];

pub fn build(ctx: &Rc<Ctx>) -> (adw::PreferencesPage, DeviceRefs) {
    let page = adw::PreferencesPage::new();

    // 设备信息
    let g = group("设备信息");
    let product = info_row("型号");
    let path = info_row("路径");
    g.add(&product);
    g.add(&path);
    {
        let row = adw::ActionRow::new();
        row.set_title("全部接口");
        row.set_subtitle("—");
        let btn = flat_button("刷新");
        {
            let row_c = row.clone();
            btn.connect_clicked(move |_| refresh_probe(&row_c));
        }
        row.add_suffix(&btn);
        g.add(&row);
        refresh_probe(&row);
    }
    page.add(&g);

    // 发送文字
    let g = group("发送文字");
    {
        let entry = adw::EntryRow::new();
        entry.set_title("输入要显示的文字（最多 16 字）");
        g.add(&entry);

        let labels: Vec<&str> = SEND_LAYOUTS.iter().map(|x| x.0).collect();
        let layout_combo = combo_row("布局", None, &labels, 0, |_| {});
        g.add(&layout_combo);

        let row = adw::ActionRow::new();
        row.set_title("发送到像素屏");
        let btn = suggested_button("发送");
        {
            let c = ctx.clone();
            let entry_c = entry.clone();
            let combo_c = layout_combo.clone();
            btn.connect_clicked(move |_| {
                let text = entry_c.text().trim().to_string();
                if text.is_empty() {
                    c.toast("先输入文字");
                    return;
                }
                let layout = SEND_LAYOUTS[combo_c.selected() as usize].1;
                let color = c.config.borrow().text_color.clone();
                c.command(
                    json!({
                        "Action": "show_text",
                        "StrVal": text,
                        "StrVal2": layout,
                        "StrVal3": color,
                    }),
                    "已发送",
                );
            });
        }
        row.add_suffix(&btn);
        g.add(&row);
    }
    page.add(&g);

    // 数据
    let g = group("数据");
    {
        let row = adw::ActionRow::new();
        row.set_title("歌词缓存");
        let btn = flat_button("清空缓存");
        {
            let c = ctx.clone();
            let row_c = row.clone();
            btn.connect_clicked(move |_| {
                let dir = Config::cache_dir();
                let mut n = 0;
                if let Ok(entries) = walk_files(&dir) {
                    for f in entries {
                        if std::fs::remove_file(&f).is_ok() {
                            n += 1;
                        }
                    }
                }
                c.toast(&format!("已清空 {n} 个缓存文件"));
                refresh_cache(&row_c);
            });
        }
        row.add_suffix(&btn);
        g.add(&row);
        refresh_cache(&row);
    }
    page.add(&g);

    // 关于
    let g = group("关于");
    {
        let row = adw::ActionRow::new();
        row.set_title("版本");
        row.set_subtitle("HaloLite 1.1.0 · Linux GUI（GTK4 / libadwaita）");
        g.add(&row);

        let row = adw::ActionRow::new();
        row.set_title("项目地址");
        row.set_subtitle("github.com/wzyzy0v0/HaloLite");
        row.set_activatable(true);
        row.add_suffix(&gtk4::Image::from_icon_name("external-link-symbolic"));
        row.connect_activated(|_| {
            let launcher = gtk4::UriLauncher::new("https://github.com/wzyzy0v0/HaloLite");
            launcher.launch(gtk4::Window::NONE, gtk4::gio::Cancellable::NONE, |_| {});
        });
        g.add(&row);

        let row = adw::ActionRow::new();
        row.set_title("许可协议");
        row.set_subtitle("EULA 与 MIT 开源许可");
        let eula_btn = flat_button("查看 EULA");
        let license_btn = flat_button("查看开源许可");
        {
            let c = ctx.clone();
            eula_btn.connect_clicked(move |_| open_doc(&c, "EULA.txt"));
        }
        {
            let c = ctx.clone();
            license_btn.connect_clicked(move |_| open_doc(&c, "LICENSE.txt"));
        }
        row.add_suffix(&eula_btn);
        row.add_suffix(&license_btn);
        g.add(&row);
    }
    page.add(&g);

    (page, DeviceRefs { product, path })
}

fn walk_files(dir: &PathBuf) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    if !dir.exists() {
        return Ok(out);
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let p = entry.path();
        if p.is_dir() {
            out.extend(walk_files(&p)?);
        } else {
            out.push(p);
        }
    }
    Ok(out)
}

fn refresh_cache(row: &adw::ActionRow) {
    let dir = Config::cache_dir();
    let text = if dir.exists() {
        let files = walk_files(&dir).unwrap_or_default();
        let bytes: u64 = files
            .iter()
            .filter_map(|f| std::fs::metadata(f).ok())
            .map(|m| m.len())
            .sum();
        format!("{}\n{} 个文件 · {:.0} KB", dir.display(), files.len(), bytes as f64 / 1024.0)
    } else {
        format!("{}\n（尚无缓存）", dir.display())
    };
    row.set_subtitle(&text);
}

/// 全部接口列表：直接调同目录/PATH 的 `halolite probe`，输出与 CLI 完全一致。
fn refresh_probe(row: &adw::ActionRow) {
    let row = row.clone();
    gtk4::glib::spawn_future_local(async move {
        let text = match gtk4::gio::spawn_blocking(|| {
            let exe = std::env::current_exe().ok();
            let sibling = exe
                .as_ref()
                .and_then(|p| p.parent().map(|d| d.join("halolite")))
                .filter(|p| p.exists());
            let program = sibling.unwrap_or_else(|| PathBuf::from("halolite"));
            std::process::Command::new(program)
                .arg("probe")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        })
        .await
        {
            Ok(Ok(t)) if !t.is_empty() => t,
            Ok(Ok(_)) => "未发现花再 hidraw 接口".to_string(),
            _ => "枚举失败：未找到 halolite 命令".to_string(),
        };
        row.set_subtitle(&text);
    });
}

fn open_doc(ctx: &Rc<Ctx>, file_name: &str) {
    // 优先程序自带 docs/，其次 deb 包的 /usr/share/doc/halolite/
    let local = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("docs").join(file_name)));
    let path = match local {
        Some(p) if p.exists() => p,
        _ => PathBuf::from("/usr/share/doc/halolite").join(file_name),
    };
    if !path.exists() {
        ctx.toast(&format!("未找到 {file_name}"));
        return;
    }
    let _ = std::process::Command::new("xdg-open").arg(&path).spawn();
}

pub fn apply_snapshot(refs: &DeviceRefs, snap: &Value) {
    let s = |k: &str| snap.get(k).and_then(|v| v.as_str()).map(|v| v.to_string());
    refs.product.set_subtitle(s("DeviceProduct").as_deref().unwrap_or("未连接"));
    refs.path.set_subtitle(s("DevicePath").as_deref().unwrap_or("—"));
}

pub fn apply_offline(refs: &DeviceRefs) {
    refs.product.set_subtitle("—");
    refs.path.set_subtitle("—");
}
