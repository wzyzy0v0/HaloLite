# HaloLite Linux GUI (GTK4 + libadwaita)

Linux 图形界面的 Rust 实现，替代 Avalonia 版 `src/HaloLite.Linux.Gui`（方案 B 二期）。
瘦客户端：状态与命令走守护进程 IPC（Unix socket，协议见 `src/HaloLite.Linux.Rust/README.md`），
设置读写 `~/.config/halolite/config.json` 后发 `reload_settings` 通知守护进程。
守护进程不在时自动拉起同目录或 PATH 里的 `halolite watch`（脱离进程组常驻，
GUI 关闭后守护进程继续运行，与 Windows 版 Host 模型一致）。

三页与 Avalonia 版对齐：歌词同步（状态/同步开关/封面联动氛围灯/显示/播放器）、
灯光（氛围灯/像素屏/硬件音量）、设备（设备信息/发送文字/歌词缓存/关于）。
控件全部用 libadwaita 原生件（NavigationSplitView、PreferencesPage/Group、
SwitchRow、ComboRow、SpinRow、EntryRow、ToastOverlay），跟随系统深浅色。

## 构建

```bash
cargo build --release   # 产物 target/release/halolite-gui（约 0.54MB）
```

构建依赖：Rust 工具链 + `libgtk-4-dev` + `libadwaita-1-dev` + `pkg-config`。
crate 版本对齐 Ubuntu 24.04（GTK 4.14 / libadwaita 1.5，gtk4 0.8 + libadwaita 0.6）；
更新的系统直接运行同一二进制，构建机更新时可上调 Cargo.toml 的 feature 档位。
运行依赖：`libgtk-4-1`、`libadwaita-1-0`（桌面发行版基本自带或 apt 一装即有）。

ARM64 交叉编译需要 arm64 的 GTK 开发库。多架构 apt 做法（Ubuntu x86_64 构建机）：

```bash
sudo dpkg --add-architecture arm64
# 现有源加 Architectures: amd64，再加 ports 源（Architectures: arm64）
sudo apt-get update && sudo apt-get install libgtk-4-dev:arm64 libadwaita-1-dev:arm64 gcc-aarch64-linux-gnu
PKG_CONFIG_PATH=/usr/lib/aarch64-linux-gnu/pkgconfig PKG_CONFIG_SYSROOT_DIR=/ \
CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
cargo build --release --target aarch64-unknown-linux-gnu
```

打包见 `src/HaloLite.Linux/packaging/build-release-rust.sh`（deb / tar.gz / AppImage，
AppImage 内捆 GTK 运行时库闭包，不依赖宿主 GTK）。

## 验证状态（2026-12-10，云电脑无真机）

已验证：`cargo build --release` 零警告；Xvfb + 守护进程 + 假 MPRIS 播放器 + 假 hidraw
联调截图三页渲染正常，IPC 状态（设备/播放器/歌曲/歌词/引擎状态/侧边栏）实时显示，
设备页 probe 列表正常。

未验证（等虚拟机真机）：真实设备下各命令（音量/氛围灯/场景/发送文字）实际效果、
真实播放器状态跟随、深色模式、守护进程自动拉起在真实桌面会话的表现、
AppImage 在无 GTK4 系统上的运行。
