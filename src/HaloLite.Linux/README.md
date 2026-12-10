# HaloLite for Linux

HaloLite 的 Linux 移植：命令行工具 + 常驻歌词同步 daemon + 图形界面（`src/HaloLite.Linux.Gui`，Avalonia 实现，设计语言按 GNOME Adwaita 的度量：中性底色、卡片圆角 12、Adwaita 蓝强调色；三页与 Windows 版设置界面对应——歌词同步 / 灯光 / 设备，配置与 CLI 共用同一份 `config.json`）。

## 与 Windows 版的对应关系

| 能力 | Windows 版 | Linux 版 |
|---|---|---|
| HID 通信 | SetupAPI/HidD（MI_04 接口） | `/dev/hidraw*` 直连，sysfs 枚举 + 报告描述符匹配 UsagePage `0xFF14` |
| 媒体监听 | SMTC | MPRIS（D-Bus 会话总线，`org.mpris.MediaPlayer2.*`） |
| 封面取色 | WinRT BitmapDecoder 缩放 16×16 | StbImageSharp 解码 + 块平均缩放 16×16，主色算法与 Windows 版一致 |
| 歌词获取/拆分 | Core 共享源码 | 同一份共享源码（`HaloProtocol`、`LyricSplitter`、`LyricsService` 直接链接编译） |
| 常驻形态 | `HaloLite.Host.exe` 托盘进程 | `halolite watch` 前台进程 + systemd user 服务 |
| 配置 | WinUI 设置界面 | `~/.config/halolite/config.json`（可选） |

支持的播放器：任何实现 MPRIS 的播放器（Spotify、VLC、mpv、浏览器、网易云音乐 Linux 版等）。

## 构建

环境：.NET 10 SDK（仓库 `global.json` 指定的版本）。

```bash
dotnet build src/HaloLite.Linux
# 发布单文件（自包含，免装运行时）：
dotnet publish src/HaloLite.Linux -c Release -r linux-x64 --self-contained -o publish/linux
```

## 安装

```bash
# 1) 可执行文件
install -m755 publish/linux/halolite ~/.local/bin/halolite

# 2) 设备权限（udev 规则，否则打开 /dev/hidraw* 会被拒绝）
sudo cp src/HaloLite.Linux/packaging/99-halolite.rules /etc/udev/rules.d/
sudo udevadm control --reload-rules
# 重新插拔一次设备生效

# 3) 开机自启（用户级 systemd 服务，需要在桌面会话中运行以访问会话 D-Bus）
cp src/HaloLite.Linux/packaging/halolite.service ~/.config/systemd/user/
systemctl --user enable --now halolite
```

## 使用

命令集与 Windows 版 `HaloLite.Cli` 一致：

```bash
halolite probe            # 诊断：列出花再 hidraw 接口及 UsagePage
halolite status           # 连接状态 + 硬件音量
halolite watch            # 歌词同步 daemon（前台；systemd 服务用的就是这条）
halolite watch spotify    # 只跟随指定播放器（总线名子串）
halolite text "你好" center #66AFFF
halolite scene clock
halolite volume 10
halolite light breathing #66AFFF medium 5
halolite light off
```

## 配置（可选）

`~/.config/halolite/config.json`，不存在则用默认值：

```json
{
  "textColor": "#66AFFF",
  "preferredPlayer": "spotify",
  "offsetMs": 0,
  "syncAmbientWithAlbumColor": true,
  "syncScreenWithAlbumColor": false,
  "showTitleWhenNoLyrics": true
}
```

歌词缓存目录：`~/.cache/halolite/lyrics`（遵循 `XDG_CACHE_HOME`）。

## 已知差异

- 无 GUI 设置界面；改配置改 JSON 或用命令行参数。
- 设备热插拔没有 Windows `WM_DEVICECHANGE` 的等价事件流：daemon 用打开失败后的节流重试实现"插上自动恢复"（最多延迟约 5 秒 + 下一次刷新时机）。
- hidraw 写报告长度由报告描述符推导；个别固件若描述符与 Windows 报告的 Caps 不一致，可能需要按 `probe` 输出调整。
