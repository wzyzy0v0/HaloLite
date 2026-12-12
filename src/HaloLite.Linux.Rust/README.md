# HaloLite Linux (Rust)

Linux 守护进程 + CLI 的 Rust 实现，替代 .NET 版 `src/HaloLite.Linux`（方案 B 一期；
GUI 后续换 gtk4-rs 做瘦客户端，二期）。单个二进制 `halolite`，命令集、输出文案、退出码、
配置文件与歌词缓存格式全部与 .NET 版兼容，可直接替换打包里的同名二进制。

## 构建

```bash
cargo build --release   # 产物 target/release/halolite
```

构建依赖：Rust 工具链 + OpenSSL 开发头文件（`libssl-dev`，native-tls 用）。
运行依赖：`libssl3`/`libcrypto3`（Debian 12+ / Ubuntu 22.04+ 自带）、会话 D-Bus（桌面会话）。
若打包环境拿不到 OpenSSL，把 `Cargo.toml` 里 ureq 的 `native-tls` 换成 `tls`（rustls）即可，
代码不用改，体积约 +1MB。

## 用法

与 .NET 版一致：`probe / status / watch / text / scene / color / sync / volume / light`，
`halolite --help` 看详情。`watch` 即守护进程（systemd user service 用它），同时监听 IPC socket。
守护进程单实例：已有实例在跑时第二次启动直接退出（退出码 0）。

配置：`~/.config/halolite/config.json`（与 GUI 共用全量 camelCase 字段，保存时保留未知字段）。
歌词缓存：`~/.cache/halolite/lyrics`（SHA1 文件名与 `[re:HaloLite:<来源>]` 标签与 C# 版互通，
三源顺序网易云 → QQ 音乐 → LRCLIB，负缓存 24 小时）。

## 架构

与 Windows 版 Rust 后台（`src/HaloLite.Host.Rust`）同构：`protocol.rs` / `lyrics.rs` 基本原样复用，
`engine.rs` 单串行队列 + 精确定时唤醒、零轮询；平台层重写：

| 模块 | 实现 |
|---|---|
| `hid.rs` | sysfs 枚举 + hidraw 直连；报告描述符按顶层 Collection 解析，只认 UsagePage 0xFF14（A160 双 Collection 已实测字节验证）；氛围灯区段 0x6A 自动探测 |
| `media.rs` | MPRIS（rustbus 纯 Rust 同步 D-Bus，无 async 运行时）：PropertiesChanged / Seeked / NameOwnerChanged 事件驱动，Position 锚点推算 |
| `http.rs` | ureq 同步客户端 + 系统 OpenSSL；代理走环境变量并尊重 NO_PROXY |
| `album.rs` | zune-jpeg / png 解码封面，块平均 16x16 + 饱和度加权取色（算法与 Windows/.NET 版一致） |
| `config.rs` | config.json 全量字段读写，保留未知字段 |
| `ipc.rs` | Unix socket IPC（见下） |

选型取舍（体积优先）：zbus 即使 blocking 也要带 async 运行时，实测整包 2.64MB；
rustbus + ureq(rustls) 1.84MB；rustbus + ureq(native-tls 系统 OpenSSL，与 Windows 用系统
WinHTTP 同思路) 最终二进制约 1.19MB、守护进程空闲 RSS 约 4.7MB。

## IPC 协议（GUI 瘦客户端预留）

- 地址：`$XDG_RUNTIME_DIR/halolite/ipc.sock`（无运行时目录时退到 `/tmp/halolite-<uid>/ipc.sock`）
- 格式：无 BOM UTF-8，按行 JSON，一行请求一行响应，连接可复用长连接
- 与 Windows 版命名管道协议完全一致（字段 PascalCase）

请求：`{"Action":"get_state","BoolVal":null,"IntVal":null,"StrVal":null,"StrVal2":null,"StrVal3":null}`
（BoolVal/IntVal/StrVal* 按动作选填，可省略）

响应：`{"Ok":true,"Error":null,"Snapshot":{...},"VolumeMax":null,"VolumeCurrent":null,"ColorHex":null,"Sessions":null}`

动作一览：

| Action | 参数 | 响应 |
|---|---|---|
| `ping` | — | Ok |
| `get_state` | — | Snapshot（Status/LyricsPushEnabled/DeviceConnected/DeviceProduct/DevicePath/TrackTitle/TrackArtist/TrackAlbum/TrackAppId/CurrentText/LyricsSource/EffectiveColorHex/AlbumColorHex/OffsetMs/CacheDirectory） |
| `set_push` | BoolVal | Snapshot |
| `set_offset` | IntVal（毫秒，钳制 ±10000，落盘） | Snapshot |
| `refetch` | — | 清当前歌缓存并重新抓歌词 |
| `get_sessions` | — | Sessions（MPRIS 总线名列表） |
| `reload_settings` | — | 重读 config.json 后 Snapshot |
| `get_volume` | — | VolumeMax / VolumeCurrent |
| `set_volume` | IntVal（0–16，回读校验） | Ok |
| `set_scene` | StrVal=场景名，StrVal2=#RRGGBB（可选） | Ok |
| `set_screen_color` | StrVal=#RRGGBB | Ok |
| `get_ambient_color` | — | ColorHex（只读，二期 GUI 新增） |
| `sync_screen_ambient` | — | ColorHex（并落盘 textColor） |
| `set_ambient_power` | BoolVal | Ok |
| `set_ambient` | StrVal=灯效，StrVal2=亮度，StrVal3=#RRGGBB，IntVal=速度 1–10 | Ok |
| `show_text` | StrVal=文字，StrVal2=布局，StrVal3=#RRGGBB（可选） | Ok |
| `exit` | — | 守护进程退出 |

枚举名与 Windows 版一致：场景 `Clock/Game/Work/Read/Cats/Dogs/Memes/Cyber/Waves`，
灯效 `Breathing/ColorTide/Static/Ripple/Flow/Dynamic`，亮度 `Low/Medium/High`，
布局 `Left/Center/Right/Stretch/ScrollLeftToRight/ScrollRightToLeft`。
Status 取值：`NoDevice/Idle/Searching/Lyrics/NoLyrics/Paused`。

## 验证状态（2026-12-10，云电脑无真机）

已验证：`cargo build --release` 零警告；单元测试（双 Collection 描述符解析用真机字节、
config 全量字段往返 + 未知字段保留、PNG 取色）；伪造 sysfs 下 probe 输出与 .NET 版一致；
dbus-run-session + 假 MPRIS 播放器端到端（枚举、Metadata 解析、播放/暂停、Seeked 后歌词
定位、切歌、封面取色联动氛围灯、歌词缓存命中、IPC 全部动作、单实例、SIGINT/SIGTERM 退出）；
假 hidraw 文件验证报文格式（ScreenColor 先行、氛围灯连发 3 次、区段回退 0x20、校验和）；
本地 HTTPS 服务验证 TLS 链路。

未验证（等虚拟机真机）：真实 HID 收发与音量/氛围灯回读、真实播放器（Firefox/网易云等）
的 MPRIS 细节、歌词实际上屏效果、热插拔恢复、ARM64 交叉编译打包。
外网 HTTPS 抓歌词在本机 VM 未能验证（其带认证出口代理与 ureq 的 CONNECT 不兼容；
HTTP 经代理、本地 HTTPS 均正常，直连/Clash 环境预期正常）。

测试钩子（真机勿设）：`HALOLITE_SYSFS_HIDRAW_ROOT`、`HALOLITE_DEV_ROOT` 可把 sysfs/dev
根目录指到伪造目录。
