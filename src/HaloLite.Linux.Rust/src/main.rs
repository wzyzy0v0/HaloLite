mod album;
mod config;
mod engine;
mod hid;
mod http;
mod ipc;
mod lyrics;
mod media;
mod protocol;

use config::AppSettings;
use engine::{EngineCallbacks, EngineMsg, IpcRequest};
use hid::{HaloDevice, OpenError};
use protocol::{AmbientBrightness, AmbientEffect, Rgb, Scene, TextLayout};
use std::io::Write;
use std::sync::mpsc;
use std::time::Duration;

// HaloLite Linux 版命令行（Rust）：命令集、输出文案、退出码与 .NET 版 Program.cs 对齐，
// watch 即守护进程（MPRIS 歌词同步 + Unix socket IPC）。

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(run(&args));
}

fn run(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help" | "help") {
        println!(
            "用法: halolite <命令> [参数]\n  \
             probe                                列出所有花再 hidraw 接口（诊断）\n  \
             status                               检测设备并查询音量\n  \
             watch [播放器关键字] [#RRGGBB]        监听 MPRIS 并推送歌词到屏幕（Ctrl+C 退出；systemd 用此命令）\n  \
             text <文字> [center|left|right|scroll] [#RRGGBB]\n  \
             scene <clock|game|work|read|cats|dogs|memes|cyber|waves> [#RRGGBB]\n  \
             color <#RRGGBB>                      屏幕主题色\n  \
             sync                                 屏幕颜色同步氛围灯\n  \
             volume [0-16]                        查询/设置硬件音量\n  \
             light <breathing|colortide|static|ripple|flow|dynamic> [#RRGGBB] [low|medium|high] [1-10]\n  \
             light on|off\n\n\
             配置文件: ~/.config/halolite/config.json（可选，字段见 src/HaloLite.Linux/README.md）\n\
             设备权限: 需要 udev 规则 packaging/99-halolite.rules，否则打开 /dev/hidraw* 会被拒绝。"
        );
        return 0;
    }

    if args[0] == "probe" {
        let lines = hid::probe_lines();
        if lines.is_empty() {
            println!("未发现花再 hidraw 接口（VID 2D99）。");
        } else {
            for line in lines {
                println!("{line}");
            }
        }
        return 0;
    }

    if args[0].eq_ignore_ascii_case("watch") {
        return run_watch(args);
    }

    let mut dev = match HaloDevice::try_open() {
        Ok(d) => d,
        Err(OpenError::PermissionDenied) => {
            eprintln!("打开 /dev/hidraw* 权限不足。请先安装 udev 规则 packaging/99-halolite.rules 并重新插拔设备。");
            return 2;
        }
        Err(OpenError::NotFound) => {
            eprintln!("未找到 Halo 控制接口 (VID 2D99 / PID A160|A106 / UsagePage FF14)。请确认数据线已连接。");
            return 2;
        }
    };

    let arg = |i: usize, def: &str| -> String { args.get(i).cloned().unwrap_or_else(|| def.to_string()) };
    let color = |i: usize| -> Result<Rgb, String> {
        let s = arg(i, "#FFFFFF");
        Rgb::parse(&s).ok_or_else(|| format!("无效颜色: {s}"))
    };

    let result: Result<(), String> = (|| {
        match args[0].to_lowercase().as_str() {
            "status" => {
                println!("已连接: {}", dev.product);
                println!("路径: {}", dev.path);
                match dev.get_volume()? {
                    Some((max, cur)) => println!("硬件音量: {cur}/{max}"),
                    None => println!("音量查询无响应"),
                }
            }
            "text" => {
                let layout = match arg(2, "center").to_lowercase().as_str() {
                    "left" => TextLayout::Left,
                    "right" => TextLayout::Right,
                    "scroll" => TextLayout::ScrollRightToLeft,
                    _ => TextLayout::Center,
                };
                dev.show_text(&arg(1, "HaloLite"), layout, color(3)?)?;
                println!("已发送");
            }
            "scene" => {
                let scene = parse_scene(&arg(1, "clock"))?;
                dev.set_scene(scene, color(2)?)?;
                println!("已切换场景");
            }
            "color" => {
                dev.set_screen_color(color(1)?)?;
                println!("已设置屏幕颜色");
            }
            "sync" => {
                let synced = match dev.get_ambient_color()? {
                    Some(c) => {
                        dev.set_screen_color(c)?;
                        true
                    }
                    None => false,
                };
                println!("{}", if synced { "已同步" } else { "读取灯光颜色失败" });
            }
            "volume" => {
                if args.len() > 1 {
                    let vol: i32 = args[1].parse().map_err(|_| format!("无效音量: {}", args[1]))?;
                    println!(
                        "{}",
                        if dev.set_volume(vol)? { "设置成功（已回读校验）" } else { "设置后回读不一致" }
                    );
                } else {
                    match dev.get_volume()? {
                        Some((max, cur)) => println!("{cur}/{max}"),
                        None => println!("无响应"),
                    }
                }
            }
            "light" => {
                let mode = arg(1, "on").to_lowercase();
                if mode == "on" || mode == "off" {
                    dev.set_ambient_power(mode == "on")?;
                } else {
                    let effect = parse_effect(&mode)?;
                    let brightness = parse_brightness(&arg(3, "medium"))?;
                    let speed: i32 = arg(4, "5").parse().map_err(|_| "无效速度".to_string())?;
                    dev.set_ambient(effect, color(2)?, brightness, speed.clamp(1, 10) as u8)?;
                }
                println!("已设置灯光");
            }
            other => {
                eprintln!("未知命令: {other}");
                return Ok(());
            }
        }
        Ok(())
    })();

    match result {
        Ok(()) => {
            // 未知命令已在上面打印，退出码 1（与 .NET 版一致）
            if matches!(
                args[0].to_lowercase().as_str(),
                "status" | "text" | "scene" | "color" | "sync" | "volume" | "light"
            ) {
                0
            } else {
                1
            }
        }
        Err(e) => {
            eprintln!("失败: {e}");
            1
        }
    }
}

fn parse_scene(s: &str) -> Result<Scene, String> {
    Scene::from_str(&capitalize(s)).ok_or_else(|| format!("未知场景: {s}"))
}

fn parse_effect(s: &str) -> Result<AmbientEffect, String> {
    AmbientEffect::from_str(&capitalize(s)).ok_or_else(|| format!("未知灯效: {s}"))
}

fn parse_brightness(s: &str) -> Result<AmbientBrightness, String> {
    AmbientBrightness::from_str(&capitalize(s)).ok_or_else(|| format!("未知亮度: {s}"))
}

/// "colortide" -> "ColorTide"、"clock" -> "Clock"（枚举名大小写不敏感解析）
fn capitalize(s: &str) -> String {
    let lower = s.to_lowercase();
    match lower.as_str() {
        "colortide" => "ColorTide".to_string(),
        _ => {
            let mut chars = lower.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => String::new(),
            }
        }
    }
}

fn now_hms() -> String {
    unsafe {
        let mut t: libc::time_t = 0;
        libc::time(&mut t);
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
    }
}

fn run_watch(args: &[String]) -> i32 {
    let mut settings = AppSettings::load();
    for a in &args[1..] {
        if Rgb::parse(a).is_some() {
            settings.text_color_hex = a.clone();
        } else {
            settings.preferred_app_id = Some(a.clone());
        }
    }

    if ipc::daemon_already_running() {
        println!("HaloLite 守护进程已在运行（IPC socket 已被占用），本次启动退出。");
        return 0;
    }

    // 先屏蔽 SIGINT/SIGTERM，后续线程继承屏蔽，主线程 sigwait 统一处理退出
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut());
    }

    println!("开始监听 MPRIS，按 Ctrl+C 退出...");
    let _ = std::io::stdout().flush();

    let callbacks = EngineCallbacks {
        on_log: Box::new(|msg| {
            println!("[{}] {msg}", now_hms());
            let _ = std::io::stdout().flush();
        }),
        on_text: Box::new(|txt| {
            println!("[{}] ♫ {txt}", now_hms());
            let _ = std::io::stdout().flush();
        }),
        on_exit: Box::new(|| unsafe {
            libc::raise(libc::SIGTERM);
        }),
    };

    let handle = match engine::spawn_engine(settings, callbacks) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("无法连接会话 D-Bus: {e}（请在桌面会话内运行，或确认 DBUS_SESSION_BUS_ADDRESS 已设置）");
            return 2;
        }
    };

    ipc::spawn_ipc_server(handle.tx.clone());

    // 打印当前 MPRIS 播放器（与 .NET 版一致）
    let (rtx, rrx) = mpsc::channel();
    let req = IpcRequest {
        action: "get_sessions".to_string(),
        bool_val: None,
        int_val: None,
        str_val: None,
        str_val2: None,
        str_val3: None,
    };
    if handle.tx.send(EngineMsg::Ipc { req, reply: rtx }).is_ok() {
        if let Ok(resp) = rrx.recv_timeout(Duration::from_secs(3)) {
            if let Some(sessions) = resp.sessions.filter(|s| !s.is_empty()) {
                println!("当前 MPRIS 播放器: {}", sessions.join(", "));
                let _ = std::io::stdout().flush();
            }
        }
    }

    // 等待退出信号
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGINT);
        libc::sigaddset(&mut set, libc::SIGTERM);
        let mut sig: libc::c_int = 0;
        libc::sigwait(&set, &mut sig);
    }

    let _ = handle.tx.send(EngineMsg::Shutdown);
    let _ = std::fs::remove_file(AppSettings::ipc_socket_path());
    println!("已退出监听。");
    0
}
