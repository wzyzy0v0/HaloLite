# Changelog

本项目遵循语义化版本规范，记录每个版本的重点更新与问题修复。

## [v1.1.0] - 2026-12-10

### 重大轻量化升级
- **Windows x64 后台常驻进程（`HaloLite.Host.exe`）全面采用 Rust 重写**：
  - 任务管理器常驻内存由 ~31 MB（长期运行）骤降至 **~3.4 MB**（降幅近 **90%**），专用提交字节 ~4.5 MB，待机 CPU **0.00%**，无 GC 膨胀。
  - 后台可执行文件体积从 16.7 MB 降至 **0.4 MB**（安装包体积同步缩小约 6 MB）。
  - 纯原生调用 Windows `hid.dll`、`winhttp.dll`（自动跟随系统代理）、WinRT SMTC 与 `BitmapDecoder`，零异步运行时与重型第三方库依赖。
  - 100% 兼容现有 WinUI 3 前端界面、命名管道 `HaloLite_IPC_v1`、`settings.json` 与本地歌词缓存（网易云 / QQ 音乐 / LRCLIB 三源）。

### Linux 版 Rust 化（.NET 摘除）
- **守护进程 + CLI 改为 Rust 单二进制**（`src/HaloLite.Linux.Rust`）：hidraw 直连、rustbus 同步 D-Bus 监听 MPRIS、ureq + 系统 OpenSSL 搜词、zune-jpeg/png 封面取色；二进制约 1.2 MB、空闲常驻约 4.7 MB，命令集、输出文案、退出码、`config.json` 与歌词缓存格式与 .NET 版全兼容。
- **GUI 改为 gtk4-rs + libadwaita 原生瘦客户端**（`src/HaloLite.Linux.Gtk`，约 0.54 MB）：三页与 Avalonia 版对齐，状态与命令走 Unix socket IPC（与 Windows 命名管道同一协议），守护进程不在时自动拉起；跟随系统深浅色。
- **打包切换为 Rust 二进制**（`build-release-rust.sh`）：图标构建时从 `assets/HaloLite.ico` 抽取，仓库不存二进制图标；x64 `.deb` 由 37 MB 降至 633 KB、`.tar.gz` 840 KB、AppImage 35.8 MB（内捆 GTK 运行时）；ARM64 `.deb` 1.07 MB（含 GUI）、`.tar.gz` 1.30 MB、AppImage 35.6 MB。

## [v1.0.3] - 2026-12-10

### 新增
- **全平台安装包正式发布**：
  - Windows x64（Native AOT 双进程安装向导）
  - Windows ARM64（原生 ARM64 完整版安装向导）
  - Linux x64 / ARM64（基于 `hidraw` + MPRIS + `systemd --user` + Avalonia 12，提供 `.deb` / `.AppImage` / `.tar.gz`）
  - 统一全平台 Release 文件命名规范，并提供完整 `SHA256SUMS.txt` 校验文件。
- **专辑封面联动氛围灯可选灯效**：在「设置 → 专辑封面取色联动」新增独立的联动灯效（呼吸光效 / 常亮纯色）、联动亮度（低 / 中 / 高）与呼吸速度（1–10），修改后立即生效。
- **完整《最终用户许可协议（EULA）与免责声明》**：涵盖非官方身份与商标权、硬件安全边界、第三方歌词版权与个人非商业用途、零遥测隐私保护、MIT 开源许可及责任限制等七大章节；安装向导与软件「关于」页弹窗同步展示同一份 `EULA.txt`。

## [v1.0.2] - 2026-12-10

### 修复
- **适配花再 PID `A160` 氛围灯协议**：通过首次 `0x6A` 查询自动识别硬件区段 ID（`A160` 使用 `0x20`，`A106` 使用 `0x13`），并修正 `0x6A` 44 字节回包的 RGB 颜色解析。
- **修复专辑封面取色联动**：歌词颜色变化时自动补发 `ScreenColor`（`0xEF 03`）确保像素屏文字实时变色；切歌及切换设置开关时立即将封面主色下发至氛围灯与屏幕。

### 新增
- 安装向导接入简体中文许可协议确认步骤，「设置 → 关于」新增协议查看弹窗。

## [v1.0.1] - 2026-12-10

### 修复
- 修复后台 `HaloLite.Host` 托盘消息循环在 `await` 后切到线程池导致托盘左键/右键菜单无响应的问题，改为同步 `[STAThread] Main` 保障消息循环与托盘窗口同线程运行。
- 修复命名管道 IPC 使用带 BOM 的 `Encoding.UTF8` 导致 `System.Text.Json` 反序列化失败的问题，统一改为无 BOM UTF-8。
- 修复 `HaloLite.exe` 启动窗口延迟或重复点击桌面图标无响应的问题，改为先同步显示主窗口再后台拉起托管服务；优化自定义图标加载路径。

## [v1.0.0] - 2026-12-10

### 首个正式版本
- 实现花再 Halo PixelBar（VID `0x2D99` / PID `0xA160` & `0xA106`）本地 USB HID 协议层与 25+ 单元测试。
- 实现事件驱动 SMTC 监听、`Lyricify.Lyrics.Helper` 多源搜词与本地缓存、16 字语义拆段调度及暂停自动切回场景。
- 采用 **Native AOT 双进程轻量化架构**：后台托盘 `HaloLite.Host.exe` 专用内存 ~17 MB、待机 CPU 0.00%；WinUI 3（Mica）主窗口按需启动、关闭即释放全部 UI 内存。
- 支持独立硬件音量（0–16）、9 种内置场景、屏幕主题色 / 同步氛围灯、氛围灯全功能控制、自定义文字与专辑封面主色提取。
- 提供多尺寸自定义应用图标与 Inno Setup 简体中文标准安装向导。
