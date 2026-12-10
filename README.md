# HaloLite

漫步者花再 **Halo PixelBar / Soundbar** 轻量级 Windows 控制器。基于 **.NET 10 + WinUI 3 + Native AOT**，采用**双进程轻量化架构**，常驻后台监听系统媒体（SMTC）并在音响像素屏上实时显示同步歌词。

> 非官方社区开源项目，不依赖 EDIFIER TempoHub 或官方云账号，通过本地 USB HID 直接通信。

## 核心特性

- **SMTC 通用歌词同步**：自动监听系统媒体会话（网易云音乐、QQ 音乐、Spotify、浏览器等），通过 `Lyricify.Lyrics.Helper` 自动拉取歌词并本地缓存；超出 16 字的长句智能拆段并按字数比例分配时长。
- **专辑封面取色联动**：切歌时从 SMTC 缩略图提取主色调，自动同步到氛围灯（可选同步像素屏文字色）。
- **常用硬件控制**：独立硬件音量（0–16）、9 种内置像素屏场景、屏幕主题色 / 同步氛围灯颜色、氛围灯全功能控制（开关、6 种灯效、RGB、亮度、速度）、自定义文字发送。
- **极致轻量化**：
  - **后台常驻 `HaloLite.Host.exe`**（纯 Win32 托盘 + USB 插拔监听 + SMTC 引擎，无 WinUI 依赖）：实测专用内存 **~17 MB**，待机 CPU **0.00%**。
  - **WinUI 3 设置界面 `HaloLite.exe`**（Mica 材质、Fluent 控件）：按需启动，关闭窗口即彻底退出进程释放全部 UI 内存。
- **零轮询事件驱动**：SMTC 事件触发、单次精确定时唤醒、仅换行写入 HID、`WM_DEVICECHANGE` 热插拔自动重连。

## 支持设备

- 漫步者花再 Halo PixelBar（USB `VID 0x2D99`，`PID 0xA160` / `0xA106`，HID 接口 `MI_04`，Usage Page `0xFF14`）
- 请使用支持数据传输的 USB 线连接电脑，使用前建议关闭官方 TempoHub 以免同时写入 HID 冲突。

## 使用方法

1. 在 [Releases](../../releases) 下载最新安装程序 `HaloLite-Setup-v1.0.0-win-x64.exe`，按向导完成安装（支持开始菜单/桌面快捷方式、开机自启和标准卸载）。
2. 启动 `HaloLite`（会自动拉起后台托盘服务 `HaloLite.Host.exe`）。
3. 播放音乐即可在音响像素屏看到实时歌词；关闭主窗口后程序会保留在右下角系统托盘继续工作。
4. 可在「设置」中开启开机自启（仅静默启动 `HaloLite.Host.exe`）。

## 从源码编译

环境要求：Windows 10 19041+ / Windows 11、.NET 10 SDK、VS Build Tools（C++ 桌面工具链用于 Native AOT）。

```powershell
# 运行单元测试
dotnet test

# Native AOT 发布（输出到 publish/HaloLite）
dotnet publish src/HaloLite -c Release -p:Platform=x64 -o publish/HaloLite
dotnet publish src/HaloLite.Host -c Release -r win-x64 -o publish/HaloLite

# 使用 Inno Setup 6 构建标准安装程序（输出到 release/）
ISCC.exe installer\HaloLite.iss
```

## 开源致谢

- [Seraph310/halo-pixelbar-mcp](https://github.com/Seraph310/halo-pixelbar-mcp)（MIT）：USB HID 协议逆向与实测文档
- [XFEstudio/HaloPixelToolBox](https://github.com/XFEstudio/HaloPixelToolBox)（MIT）：花再像素屏控制与交互参考
- [WXRIW/Lyricify-Lyrics-Helper](https://github.com/WXRIW/Lyricify-Lyrics-Helper)（Apache-2.0）：多平台歌词搜索与解析库

## License

[MIT](LICENSE)
