use crate::common::*;
use gtk4::prelude::*;
use libadwaita as adw;
use libadwaita::prelude::*;
use serde_json::json;
use std::cell::RefCell;
use std::rc::Rc;

pub fn build(ctx: &Rc<Ctx>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let cfg = ctx.config.borrow().clone();
    // 屏幕主题色当前选择（点「应用」才下发，与 Avalonia 版一致）
    let screen_color = Rc::new(RefCell::new(cfg.text_color.clone()));

    // 氛围灯
    let g = group("氛围灯");
    {
        let c = ctx.clone();
        g.add(&switch_row("氛围灯电源", None, cfg.ambient_enabled, move |on| {
            c.config.borrow_mut().ambient_enabled = on;
            c.config.borrow_mut().save();
            c.command(
                json!({ "Action": "set_ambient_power", "BoolVal": on }),
                if on { "氛围灯已打开" } else { "氛围灯已关闭" },
            );
        }));
    }
    {
        let c = ctx.clone();
        let labels: Vec<&str> = EFFECTS.iter().map(|x| x.0).collect();
        g.add(&combo_row("特效", None, &labels,
            index_of(&EFFECTS, &cfg.ambient_effect.as_str()),
            move |i| {
                c.config.borrow_mut().ambient_effect = EFFECTS[i].1.into();
                c.config.borrow_mut().save();
            },
        ));
    }
    {
        let c = ctx.clone();
        let (row, _) = color_row("颜色", None, &cfg.ambient_color, move |hex| {
            c.config.borrow_mut().ambient_color = hex;
            c.config.borrow_mut().save();
        });
        g.add(&row);
    }
    {
        let c = ctx.clone();
        let labels: Vec<&str> = BRIGHTNESS.iter().map(|x| x.0).collect();
        g.add(&combo_row("亮度", None, &labels,
            index_of(&BRIGHTNESS, &cfg.ambient_brightness.as_str()),
            move |i| {
                c.config.borrow_mut().ambient_brightness = BRIGHTNESS[i].1.into();
                c.config.borrow_mut().save();
            },
        ));
    }
    {
        let c = ctx.clone();
        g.add(&spin_row("速度", None, 1.0, 10.0, 1.0, cfg.ambient_speed as f64, move |v| {
            c.config.borrow_mut().ambient_speed = v as i32;
            c.config.borrow_mut().save();
        }));
    }
    {
        let row = adw::ActionRow::new();
        row.set_title("应用");
        row.set_subtitle("把上面的特效、颜色、亮度、速度下发到氛围灯");
        let read_btn = flat_button("读取当前颜色");
        let apply_btn = suggested_button("应用到氛围灯");
        {
            let c = ctx.clone();
            let row_c = row.clone();
            read_btn.connect_clicked(move |_| {
                let c = c.clone();
                let row_c = row_c.clone();
                gtk4::glib::spawn_future_local(async move {
                    match c.call(json!({ "Action": "get_ambient_color" })).await {
                        Ok(resp) => {
                            let hex = resp.get("ColorHex").and_then(|v| v.as_str()).unwrap_or("");
                            row_c.set_subtitle(&format!("当前氛围灯颜色：{hex}"));
                        }
                        Err(e) => c.toast(&format!("读取灯光颜色失败：{e}")),
                    }
                });
            });
        }
        {
            let c = ctx.clone();
            apply_btn.connect_clicked(move |_| {
                let cfg = c.config.borrow();
                let req = json!({
                    "Action": "set_ambient",
                    "StrVal": cfg.ambient_effect,
                    "StrVal2": cfg.ambient_brightness,
                    "StrVal3": cfg.ambient_color,
                    "IntVal": cfg.ambient_speed,
                });
                drop(cfg);
                c.command(req, "氛围灯已更新");
            });
        }
        row.add_suffix(&read_btn);
        row.add_suffix(&apply_btn);
        g.add(&row);
    }
    page.add(&g);

    // 像素屏
    let g = group("像素屏");
    {
        let sc = screen_color.clone();
        let (row, _) = color_row("屏幕主题色", Some("场景画面的主色调"), &cfg.text_color, move |hex| {
            *sc.borrow_mut() = hex;
        });
        let apply_btn = flat_button("应用");
        {
            let c = ctx.clone();
            let sc = screen_color.clone();
            apply_btn.connect_clicked(move |_| {
                let hex = sc.borrow().clone();
                c.command(
                    json!({ "Action": "set_screen_color", "StrVal": hex }),
                    "屏幕主题色已更新",
                );
            });
        }
        row.add_suffix(&apply_btn);
        g.add(&row);
    }
    {
        let row = adw::ActionRow::new();
        row.set_title("与氛围灯同步");
        row.set_subtitle("读取氛围灯颜色并设为屏幕主题色");
        let btn = flat_button("同步");
        {
            let c = ctx.clone();
            btn.connect_clicked(move |_| {
                c.command(json!({ "Action": "sync_screen_ambient" }), "已同步氛围灯颜色到屏幕");
            });
        }
        row.add_suffix(&btn);
        g.add(&row);
    }
    {
        // 场景按钮整行铺开：用 PreferencesRow 包纵向盒（标题 + FlowBox），
        // 不能塞 ActionRow 的 suffix（会被挤成窄列）。
        let row = adw::PreferencesRow::new();
        let flow = gtk4::FlowBox::new();
        flow.set_selection_mode(gtk4::SelectionMode::None);
        flow.set_column_spacing(8);
        flow.set_row_spacing(8);
        flow.set_max_children_per_line(9);
        for (label, value) in SCENES {
            let btn = gtk4::Button::with_label(label);
            let c = ctx.clone();
            btn.connect_clicked(move |_| {
                let color = c.config.borrow().text_color.clone();
                c.command(
                    json!({ "Action": "set_scene", "StrVal": value, "StrVal2": color }),
                    "场景已切换",
                );
            });
            flow.append(&btn);
        }
        let label = gtk4::Label::new(Some("场景"));
        label.set_xalign(0.0);
        let vbox = gtk4::Box::new(gtk4::Orientation::Vertical, 8);
        vbox.set_margin_start(12);
        vbox.set_margin_end(12);
        vbox.set_margin_top(10);
        vbox.set_margin_bottom(12);
        vbox.append(&label);
        vbox.append(&flow);
        row.set_child(Some(&vbox));
        g.add(&row);
    }
    page.add(&g);

    // 硬件音量
    let g = group("硬件音量");
    {
        let row = adw::ActionRow::new();
        row.set_title("音量");
        let scale = gtk4::Scale::with_range(gtk4::Orientation::Horizontal, 0.0, 16.0, 1.0);
        scale.set_draw_value(false);
        scale.set_size_request(220, -1);
        scale.set_valign(gtk4::Align::Center);
        let value_label = gtk4::Label::new(Some("0/16"));
        value_label.add_css_class("dim-label");
        value_label.set_valign(gtk4::Align::Center);
        {
            let vl = value_label.clone();
            scale.connect_value_changed(move |s| {
                vl.set_text(&format!("{}/16", s.value() as i32));
            });
        }
        let query_btn = flat_button("查询");
        let set_btn = suggested_button("设置");
        {
            let c = ctx.clone();
            let scale_c = scale.clone();
            let vl = value_label.clone();
            query_btn.connect_clicked(move |_| {
                let c = c.clone();
                let scale_c = scale_c.clone();
                let vl = vl.clone();
                gtk4::glib::spawn_future_local(async move {
                    match c.call(json!({ "Action": "get_volume" })).await {
                        Ok(resp) => {
                            let cur = resp.get("VolumeCurrent").and_then(|v| v.as_i64()).unwrap_or(0);
                            let max = resp.get("VolumeMax").and_then(|v| v.as_i64()).unwrap_or(16);
                            scale_c.set_value(cur as f64);
                            vl.set_text(&format!("{cur}/{max}"));
                        }
                        Err(e) => c.toast(&format!("查询音量失败：{e}")),
                    }
                });
            });
        }
        {
            let c = ctx.clone();
            let scale_c = scale.clone();
            set_btn.connect_clicked(move |_| {
                let target = scale_c.value() as i32;
                c.command(
                    json!({ "Action": "set_volume", "IntVal": target }),
                    "音量已设置",
                );
            });
        }
        row.add_suffix(&scale);
        row.add_suffix(&value_label);
        row.add_suffix(&query_btn);
        row.add_suffix(&set_btn);
        g.add(&row);
    }
    page.add(&g);

    page
}
