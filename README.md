<div align="center">
  <img src="./assets/HaloLite.png" width="96" height="96" alt="HaloLite" />
  <h1>HaloLite</h1>
  <p>漫步者花再 Halo PixelBar / Soundbar 轻量级桌面控制器 —— 监听系统媒体，在像素屏实时显示歌词，支持氛围灯联动、独立音量与硬件时钟同步。</p>
  <p>
    <a href="https://github.com/wzyzy0v0/HaloLite/releases/latest"><img src="https://img.shields.io/github/v/release/wzyzy0v0/HaloLite?style=flat-square" alt="Release" /></a>
    <img src="https://img.shields.io/badge/Windows-10%20%2F%2011-0078D4?style=flat-square" alt="Windows" />
    <img src="https://img.shields.io/badge/Linux-x64%20%2F%20ARM64-FCC624?style=flat-square" alt="Linux" />
    <img src="https://img.shields.io/badge/License-MITNC--1.0-green?style=flat-square" alt="MITNC-1.0" />
  </p>
</div>

> 本项目以 MITNC-1.0（MIT + No Claude）协议开源，为第三方独立开发的社区软件，与漫步者（EDIFIER）或「花再」品牌无任何官方关联。歌词数据实时获取自公开第三方接口并仅用于个人桌面欣赏，详见 [EULA.txt](./EULA.txt)。

## 下载安装

去 [Releases](https://github.com/wzyzy0v0/HaloLite/releases/latest) 下载对应平台的安装包即可：

- **Windows x64**：下载 `HaloLite-Setup-x.x.x-x64.exe` 直接运行，采用 WinUI 3 Mica 风格单文件安装器，自带运行所需依赖，装完即用。
- **Windows ARM64**：下载 `HaloLite-v1.0.3-win-arm64-setup.exe`（后续版本持续兼容）。
- **Linux（x64 / ARM64）**：提供 `.deb`、`.AppImage` 和 `.tar.gz`，内置 `hidraw` udev 规则与 `systemd --user` 后台服务。

安装与使用小贴士：
- 使用前请用 USB-C 数据线连接音响，并**退出官方 EDIFIER TempoHub**（HID 控制接口不能同时被两个程序占用）。
- 安装器支持自定义安装目录，覆盖升级会自动沿用上次的安装位置，解压前会自动校验安装包 SHA256。
- 个人开源项目没买代码签名证书，如果 Windows SmartScreen 弹出拦截提示，点「更多信息 → 仍要运行」即可，也可以对照 Release 页面提供的 SHA256 核验文件。
- 旧版 Windows 10 如果缺少 WebView2，安装器启动时会自动提示并帮你下载安装。

## 做了什么

### 极轻量双进程与系统习惯
- **Rust 原生常驻后台（`HaloLite.Host.exe`）**：任务管理器实测后台常驻仅 **~3.4 MB 内存、0% CPU**，二进制仅 **0.4 MB**，无 GC 膨胀，开机放托盘几乎零存在感。
- **WinUI 3 按需控制界面（`HaloLite.exe`）**：采用 Windows 11 原生 Mica 材质，自动跟随系统深浅色与 DPI；关闭主窗口即彻底退出前端释放全部 UI 内存，双击托盘图标随时拉起。
- 支持系统托盘右键快捷控制（开关歌词推送、切回时钟场景、一键同步音响时间、退出）、USB 热插拔自动重连和开机后台自启。

### 歌词同步与像素屏
- **系统级媒体监听（SMTC）**：无需装插件或改播放器，网易云音乐、QQ 音乐、Spotify、Apple Music、Melo、浏览器播放等支持 Windows SMTC 的播放器开箱即用，也可在设置里锁定只跟随某个播放器。
- **三源歌词与本地缓存**：按优先级自动匹配网易云音乐、QQ 音乐与 LRCLIB，自动缓存到本地，断网也能正常显示。
- **智能断句与偏移微调**：针对像素屏 16 字 / 48 字节上限自动智能拆句并按字数比例分配时长，支持居中 / 左对齐 / 滚动排版、毫秒级时间偏移微调，暂停超时自动切回时钟或其他内置场景。

### 氛围灯与专辑封面联动
- 支持氛围灯总开关、6 种灯效（呼吸、幻彩潮汐、常亮纯色、色彩涟漪、流光溢彩、动感律动）、低中高亮度、1–10 级速度以及自定义 RGB 调色，自动适配 `PID 0xA160` 与 `0xA106`。
- **专辑封面取色联动**：切歌时自动提取封面主色调，实时同步到氛围灯和/或像素屏文字，支持单独设置联动灯效（呼吸 / 常亮）、亮度与呼吸速度。

### 设备控制与硬件时钟同步
- **独立硬件音量（0–16 级）**：直接读写音响硬件音量并回读校验。
- **内置场景与自定义文字**：一键切换时钟、游戏、工作、阅读、猫咪、狗狗、梗图、赛博、声波等场景，随时推送自定义文字或同步氛围灯颜色到屏幕。
- **硬件时钟同步（`0x77`）**：连接音响、热插拔重连及每小时自动将电脑本地时间同步至音响内部 RTC 时钟；设备页和托盘右键也提供一键手动对时。

### Linux 原生支持
- 守护进程与 CLI 采用 Rust 实现（`src/HaloLite.Linux.Rust`），通过 `hidraw` + D-Bus MPRIS 监听播放，空闲常驻约 4.7 MB。
- 桌面端采用 `gtk4-rs + libadwaita` 原生瘦客户端（`src/HaloLite.Linux.Gtk`），与 Windows 版保持一致的功能与操作习惯。

## 从源码构建

Windows 端需要 Windows 10/11、.NET 10 SDK、Rust 工具链（MSVC）：

```powershell
# 运行协议与断句单元测试
dotnet test tests/HaloLite.Tests/HaloLite.Tests.csproj

# 命令行调试工具（探测设备 / 同步时间 / 监听歌词）
dotnet run --project src/HaloLite.Cli -- status
dotnet run --project src/HaloLite.Cli -- time
dotnet run --project src/HaloLite.Cli -- watch

# 一键构建 Rust 后台 + WinUI 3 前端 + Mica 单文件安装程序（输出到 dist-release/）
pwsh -ExecutionPolicy Bypass -File scripts/build-installer.ps1
```

## 致谢

HaloLite 的协议逆向与功能设计参考了许多优秀的开源项目，非常感谢各位作者：

- [halo-pixelbar-mcp](https://github.com/Seraph310/halo-pixelbar-mcp) — 花再 Halo PixelBar HID 协议笔记与基准参考
- [HaloPixelToolBox](https://github.com/XFEstudio/HaloPixelToolBox) — 桌面像素屏控制与 WinUI 3 思路参考
- [PixelBar-Display-Hook](https://github.com/ethan71950701/PixelBar-Display-Hook) — 官方 TempoHub 抓包分析与 `0x77` 时钟同步协议验证
- [Lyricify-Lyrics-Helper](https://github.com/WXRIW/Lyricify-Lyrics-Helper) / [LRCLIB](https://github.com/tranxuanthang/lrclib) — 多源歌词获取思路与开放歌词库
- [Melo](https://github.com/wzyzy0v0/Melo-Music) — WinUI 3 Mica 单文件安装器设计
- [Tauri](https://github.com/tauri-apps/tauri) / [window-vibrancy](https://github.com/tauri-apps/window-vibrancy) / [windows-rs](https://github.com/microsoft/windows-rs) / [WinUI 3 (Windows App SDK)](https://github.com/microsoft/WindowsAppSDK)

## 免责声明与隐私说明

HaloLite 是个人开发的非官方开源工具，与漫步者（EDIFIER）及花再 Halo 无隶属、合作或授权关系，不修改设备固件。本项目不设开发者服务器，不收集、不上传个人信息；设备设置、歌词缓存仅存本机。设备指令基于公开协议分析，**请自行评估与固件版本的兼容性并保留官方 App 恢复**。**本项目按「现状」提供，不保证无故障或适用于特定用途**，不排除法律规定不得排除的责任。未满 14 周岁请在监护人指导下使用。

详细免责声明与隐私说明见 [DISCLAIMER.md](./DISCLAIMER.md)。

## License

[MITNC-1.0](./LICENSE)
