# HaloLite

漫步者花再 **Halo PixelBar / Soundbar** 轻量级跨平台控制器（支持 **Windows x64 / ARM64** 与 **Linux x64 / ARM64**）。常驻后台监听系统媒体播放，在音响像素屏上实时同步显示歌词，并提供专辑封面取色联动氛围灯、硬件音量、场景切换等常用控制。

> 非官方社区开源项目，不依赖 EDIFIER TempoHub 或官方云账号，通过本地 USB HID 直接通信。详见 [用户协议与免责声明 (EULA)](EULA.txt)。

---

## 核心特性

- **通用媒体歌词同步**：
  - Windows 通过系统原生 **SMTC**、Linux 通过 **MPRIS D-Bus** 自动监听任意主流播放器（网易云音乐、QQ 音乐、Spotify、VLC、浏览器等）。
  - 歌词三源自动回退（网易云 → QQ 音乐 → LRCLIB）并本地缓存，同一首歌只联网一次；Windows / Linux 共用同一套缓存格式。
  - 超出 16 字的长句按词边界均匀拆段，按字数比例精准定时唤醒推送，不轮询。
- **专辑封面取色联动**：
  - 切歌时自动提取专辑封面主色调，同步到音响氛围灯（支持独立选择**呼吸光效 / 常亮纯色**、**低 / 中 / 高亮度**与**呼吸速度 1–10**），并可选同步像素屏文字颜色。
- **常用硬件控制**：
  - 独立硬件音量（0–16，带回读校验）
  - 9 种内置像素屏场景（时钟 / 游戏 / 工作 / 阅读 / 猫咪 / 狗狗 / 梗图 / 赛博 / 声波）
  - 屏幕主题色 / 同步氛围灯颜色、氛围灯开关与 6 种灯效、自定义文字发送
  - 暂停超时自动切回时钟等内置场景
- **极致轻量化**：
  - Windows x64 版采用 **Rust 原生后台 + WinUI 3 按需界面双进程架构**：常驻托盘 `HaloLite.Host.exe` 体积仅 **0.4 MB**、任务管理器内存仅 **~3.4 MB**、待机 **0.00% CPU**；WinUI 3 设置窗口按需启动，关闭即彻底退出释放 100% UI 内存。
  - Linux 版守护进程与 CLI 同样为 **Rust 单二进制**（约 **1.2 MB**，空闲常驻约 **4.7 MB**），GUI 为 **gtk4-rs + libadwaita** 原生瘦客户端（约 **0.54 MB**），整套不再依赖 .NET 运行时；x64 `.deb` 安装包仅 **633 KB**（.NET 版为 37 MB）。

---

## 工作原理与跨平台架构

| 模块 | Windows 版（x64 / ARM64） | Linux 版（x64 / ARM64） |
|---|---|---|
| **USB HID 通信** | 原生 Win32 `hid.dll` / `cfgmgr32.dll` + `WM_DEVICECHANGE` 热插拔重连 | 内核 `/dev/hidraw*` 直连 + `udev` 规则（`TAG+="uaccess"` 免 `sudo`） |
| **媒体播放监听** | 系统原生 SMTC（`Windows.Media.Control`）事件驱动 | `rustbus`（纯 Rust 同步 D-Bus，无 async 运行时）监听桌面 **MPRIS** 接口，事件驱动 |
| **封面主色提取** | 原生 WinRT `BitmapDecoder`（16×16 缩放采样，零外部库） | `zune-jpeg` / `png` 解码 `mpris:artUrl`，16×16 块平均 + 饱和度加权取色 |
| **歌词与调度** | 三源搜词 + 单次精确定时器（仅换行发包） | 同左，协议与歌词分段逻辑与 Windows Rust 后台同构复用 |
| **后台与界面** | Rust 托盘后台 `HaloLite.Host.exe` + 命名管道 IPC + WinUI 3（Mica）按需界面 | Rust 守护进程（`systemd --user` 托管）+ Unix socket IPC（与 Windows 命名管道同一协议）+ gtk4-rs / libadwaita 原生 GUI 瘦客户端 |
| **硬件协议适配** | 首次发灯通过 `0x6A` 自动识别区段 ID（**A160=`0x20`** / **A106=`0x13`**）；歌词换色自动补发 `0xEF 03` | 同左 |

---

## 支持设备

- 漫步者花再 **Halo PixelBar / Soundbar**（USB `VID 0x2D99`，`PID 0xA160` 与 `PID 0xA106`，HID 接口 `MI_04`，Usage Page `0xFF14`）
- 请使用支持数据传输的 USB 线连接电脑；Windows 使用前建议关闭官方 TempoHub，避免并发写入 HID 冲突。

---

## 下载与安装

前往 [Releases](../../releases/latest) 下载对应平台的安装包（可对照 `SHA256SUMS.txt` 校验完整性）：

| 平台与架构 | 推荐文件 | 说明 |
|---|---|---|
| **Windows x64** | `HaloLite-v1.1.0-win-x64-setup.exe` | 标准中文安装向导（Rust 后台 ~3.4 MB + WinUI 3 按需界面） |
| **Windows ARM64** | `HaloLite-v1.0.3-win-arm64-setup.exe` | 标准中文安装向导（原生 ARM64 完整版） |
| **Linux x64（Debian / Ubuntu）** | `HaloLite-v1.1.0-linux-x64.deb`（633 KB） | `sudo apt install ./HaloLite-v1.1.0-linux-x64.deb`（自动配 `udev` 与 `systemd`；依赖 `libssl3`、`libgtk-4-1`、`libadwaita-1-0`） |
| **Linux x64（通用）** | `HaloLite-v1.1.0-linux-x64.AppImage`（35.8 MB）/ `.tar.gz`（840 KB） | 便携免安装版，AppImage 内捆 GTK 运行时、不依赖宿主 GTK（`tar.gz` 内含 `install.sh` 一键安装脚本） |
| **Linux ARM64（Debian / Ubuntu）** | `HaloLite-v1.1.0-linux-arm64.deb`（1.07 MB） | `sudo apt install ./HaloLite-v1.1.0-linux-arm64.deb` |
| **Linux ARM64（通用）** | `HaloLite-v1.1.0-linux-arm64.AppImage`（35.6 MB）/ `.tar.gz`（1.30 MB） | 便携免安装版 |

### Linux 常用命令
```bash
# 启用并启动用户级后台歌词同步服务（开机自启）
systemctl --user enable --now halolite.service

# 打开图形界面
halolite-gui

# 命令行工具
halolite probe | status | watch | text | scene | color | sync | volume | light
```

---

## 从源码编译（Windows）

环境要求：Windows 10 19041+ / Windows 11、.NET 10 SDK、VS Build Tools（C++ 桌面工具链用于 Native AOT）、Inno Setup 6（打包安装程序）。

```powershell
# 运行单元测试
dotnet test

# Windows x64 Native AOT 发布与打包
dotnet publish src/HaloLite -c Release -p:Platform=x64 -o publish/HaloLite
dotnet publish src/HaloLite.Host -c Release -r win-x64 -o publish/HaloLite
ISCC.exe installer\HaloLite.iss

# Windows ARM64 发布与打包
dotnet publish src/HaloLite -c Release -p:Platform=ARM64 -r win-arm64 -p:PublishAot=false -p:SelfContained=true -o publish/HaloLite-arm64
dotnet publish src/HaloLite.Host -c Release -p:Platform=ARM64 -r win-arm64 -p:PublishAot=false -p:SelfContained=true -o publish/HaloLite-arm64
ISCC.exe installer\HaloLite-arm64.iss
```

---

## 从源码编译（Linux）

环境要求：Rust 工具链；守护进程需 OpenSSL 开发头文件（`libssl-dev`），GUI 需 `libgtk-4-dev`、`libadwaita-1-dev` 与 `pkg-config`（crate 版本对齐 Ubuntu 24.04 的 GTK 4.14 / libadwaita 1.5，更新的系统直接运行同一二进制）。

```bash
# 守护进程 + CLI（产物 target/release/halolite，约 1.2 MB）
cargo build --release --manifest-path src/HaloLite.Linux.Rust/Cargo.toml

# GUI 瘦客户端（产物 target/release/halolite-gui，约 0.54 MB）
cargo build --release --manifest-path src/HaloLite.Linux.Gtk/Cargo.toml

# 打包 x64 / ARM64 的 deb / AppImage / tar.gz（图标构建时从 assets/HaloLite.ico 抽取）
src/HaloLite.Linux/packaging/build-release-rust.sh
```

旧 .NET 版 Linux 工程（`src/HaloLite.Linux`、`src/HaloLite.Linux.Gui`）保留在仓库中作参考，发布包已切换为 Rust 版。

---

## 更新日志

完整版本演进记录请见 [CHANGELOG.md](CHANGELOG.md)。

## 开源致谢

- [Seraph310/halo-pixelbar-mcp](https://github.com/Seraph310/halo-pixelbar-mcp)（MIT）：USB HID 协议逆向与实测文档
- [XFEstudio/HaloPixelToolBox](https://github.com/XFEstudio/HaloPixelToolBox)（MIT）：花再像素屏控制与交互参考
- [WXRIW/Lyricify-Lyrics-Helper](https://github.com/WXRIW/Lyricify-Lyrics-Helper)（Apache-2.0）：多平台歌词搜索与解析库

## 许可与免责

- 源代码采用 [MIT License](LICENSE) 开源。
- 安装或使用前请阅读 [用户协议与免责声明 (EULA.txt)](EULA.txt)。
