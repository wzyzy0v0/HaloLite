#!/bin/sh
# HaloLite Linux 发布打包（Rust 版，二期）：守护进程+CLI（HaloLite.Linux.Rust）
# + GTK4/libadwaita GUI（HaloLite.Linux.Gtk），彻底去掉 .NET 运行时。
# 用法：在仓库根目录执行  src/HaloLite.Linux/packaging/build-release-rust.sh [输出目录] [x64|arm64|all]
# 依赖：Rust 工具链、python3（抽图标）、dpkg-deb；x64 GUI 需 libgtk-4-dev + libadwaita-1-dev，
#       守护进程 x64 需 libssl-dev；arm64 守护进程交叉编译需 aarch64-linux-gnu-gcc
#       （TLS 走 rustls，免 arm64 OpenSSL）；AppImage 需 appimagetool（自动下载）。
# arm64 GUI：需要 arm64 的 GTK 开发库（多架构 apt 或原生 arm64 机器/CI）。
#       设 HALOLITE_GUI_ARM64=1 且 pkg-config 能找到 arm64 gtk4 时才会构建，
#       否则 arm64 包只含守护进程+CLI（脚本会明确警告，包内 README 也会注明）。
#       sysroot 做法：apt-get install --download-only libgtk-4-dev:arm64 libadwaita-1-dev:arm64
#       后把 /var/cache/apt/archives/*.deb 全部 dpkg-deb -x 解到一个目录，再补系统已装的
#       arm64 libc（/lib/aarch64-linux-gnu 与 ld-linux）进去，HALOLITE_ARM64_SYSROOT 指过去。
# 图标：构建时从 assets/HaloLite.ico 抽 PNG 帧，仓库不存二进制图标。
set -e
VERSION=1.1.0
OUT="${1:-./release-linux-rust}"
ARCHES="${2:-all}"
PKG=src/HaloLite.Linux/packaging
BUILD="$(mktemp -d -p . halolite-rust-build.XXXXXX)"
trap 'rm -rf "$BUILD"' EXIT
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

fix_perms() {
  _root="$1"; shift
  find "$_root" -type d -exec chmod 755 {} +
  find "$_root" -type f -exec chmod 644 {} +
  for _f in "$@"; do chmod 755 "$_root/$_f"; done
}

# ---------- 图标：从 ICO 抽 256/48 PNG 帧 ----------
mkdir -p "$BUILD/icons"
python3 - "$BUILD/icons" <<'PYEOF'
import struct, sys
out = sys.argv[1]
data = open('assets/HaloLite.ico', 'rb').read()
count = struct.unpack('<H', data[4:6])[0]
want = {256: 'halolite-256.png', 48: 'halolite-48.png'}
for i in range(count):
    w, h, _, _, _, _, size, off = struct.unpack('<BBBBHHII', data[6 + i * 16:22 + i * 16])
    size_px = w or 256
    if size_px in want and data[off:off + 4] == b'\x89PNG':
        open(f'{out}/{want[size_px]}', 'wb').write(data[off:off + size])
        del want[size_px]
if want:
    sys.exit(f'ICO 里缺 PNG 帧: {list(want)}')
PYEOF

# ---------- appimagetool ----------
TOOL="$BUILD/appimagetool.AppImage"
curl -fsSL -o "$TOOL" "https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage"
chmod +x "$TOOL"
(cd "$BUILD" && ./appimagetool.AppImage --appimage-extract >/dev/null)

# GTK 运行时库闭包拷入 AppDir（AppImage 不依赖宿主 GTK）。
# 排除 glibc 基础库与图形驱动栈（必须用宿主的，linuxdeploy excludelist 同口径）。
# $1=GUI 二进制 $2=AppDir lib 目录 $3=库搜索目录（冒号分隔，arm64 时为 sysroot 内目录）
# 用 readelf 递归 DT_NEEDED，跨架构也能算闭包（ldd 只能跑本机架构）。
bundle_gtk_libs() {
  _bin="$1"; _libdir="$2"; _search="$3"
  mkdir -p "$_libdir"
  _queue="$_bin"
  _seen=""
  while [ -n "$_queue" ]; do
    _next=""
    for _f in $_queue; do
      for _need in $(readelf -d "$_f" 2>/dev/null | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p'); do
        case " $_seen " in *" $_need "*) continue ;; esac
        _seen="$_seen $_need"
        case "$_need" in
          libc.so*|libm.so*|libdl.so*|libpthread.so*|librt.so*|ld-linux*|\
          libstdc++.so*|libgcc_s.so*|libGL.so*|libGLX.so*|libEGL.so*|\
          libvulkan.so*|libdrm.so*|libgbm.so*|libOpenGL.so*|libGLdispatch.so*)
            continue ;;
        esac
        _found=""
        _oldifs="$IFS"; IFS=:
        for _dir in $_search; do
          if [ -e "$_dir/$_need" ]; then _found="$_dir/$_need"; break; fi
        done
        IFS="$_oldifs"
        if [ -n "$_found" ]; then
          cp -L "$_found" "$_libdir/$_need"
          _next="$_next $_libdir/$_need"
        else
          echo "警告：AppImage 捆绑缺库 $_need（搜索路径 $_search）" >&2
        fi
      done
    done
    _queue="$_next"
  done
  # gdk-pixbuf loaders（删 loaders.cache，AppRun 用 MODULEDIR 让它扫描）
  _multiarch="$(basename "$(echo "$_search" | cut -d: -f1)")"
  _pixbuf="$(echo "$_search" | cut -d: -f1)/gdk-pixbuf-2.0"
  if [ -d "$_pixbuf" ]; then
    mkdir -p "$_libdir/gdk-pixbuf-2.0"
    cp -r "$_pixbuf"/* "$_libdir/gdk-pixbuf-2.0/"
    find "$_libdir/gdk-pixbuf-2.0" -name 'loaders.cache' -delete
  fi
  # gio 模块（dconf / gnutls 等）
  _gio="$(echo "$_search" | cut -d: -f1)/gio/modules"
  if [ -d "$_gio" ]; then
    mkdir -p "$_libdir/gio/modules"
    cp -L "$_gio"/*.so "$_libdir/gio/modules/" 2>/dev/null || true
  fi
  # glib schemas（GTK/libadwaita 设置）
  if [ -f /usr/share/glib-2.0/schemas/gschemas.compiled ]; then
    mkdir -p "$_libdir/../share/glib-2.0/schemas"
    cp /usr/share/glib-2.0/schemas/gschemas.compiled "$_libdir/../share/glib-2.0/schemas/"
  fi
  # GUI 用到的 symbolic 图标（不打包整个 Adwaita 主题）
  _icons="$_libdir/../share/icons/hicolor/scalable/actions"
  mkdir -p "$_icons"
  for _icon in audio-x-generic display-brightness computer external-link; do
    for _src in /usr/share/icons/Adwaita/symbolic/*/"$_icon-symbolic.svg" \
                /usr/share/icons/hicolor/scalable/*/"$_icon-symbolic.svg"; do
      [ -f "$_src" ] && cp "$_src" "$_icons/" && break
    done
  done
  cat > "$_libdir/../share/icons/hicolor/index.theme" <<'EOF'
[Icon Theme]
Name=Hicolor
Comment=Fallback icon theme
Directories=scalable/actions
[scalable/actions]
Size=16
MinSize=8
MaxSize=512
Type=Scalable
Context=Actions
EOF
}

# $1=架构后缀(x64/arm64) $2=deb架构(amd64/arm64) $3=AppImage架构(x86_64/aarch64) $4=target三元组
build_arch() {
  _suffix="$1"; _debarch="$2"; _aiarch="$3"; _target="$4"
  echo "=== 构建 $_suffix ($_target) ==="
  APP="$BUILD/app-$_suffix"
  mkdir -p "$APP/docs"
  cp EULA.txt "$APP/docs/EULA.txt"
  cp LICENSE "$APP/docs/LICENSE.txt"

  # 守护进程+CLI
  if [ "$_suffix" = "x64" ]; then
    (cd src/HaloLite.Linux.Rust && cargo build --release)
    cp src/HaloLite.Linux.Rust/target/release/halolite "$APP/halolite"
    _ssl_dep=", libssl3t64 | libssl3"
  else
    (cd src/HaloLite.Linux.Rust && \
      CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
      cargo build --release --target "$_target" --no-default-features --features rustls)
    cp "src/HaloLite.Linux.Rust/target/$_target/release/halolite" "$APP/halolite"
    _ssl_dep=""
  fi

  # GUI
  _has_gui=0
  if [ "$_suffix" = "x64" ]; then
    (cd src/HaloLite.Linux.Gtk && cargo build --release)
    cp src/HaloLite.Linux.Gtk/target/release/halolite-gui "$APP/halolite-gui"
    _has_gui=1
  elif [ "${HALOLITE_GUI_ARM64:-0}" = "1" ]; then
    # 两种 arm64 GTK 库来源：多架构 apt 装到系统目录，或 apt-get download 解包的 sysroot
    # （HALOLITE_ARM64_SYSROOT 指向解包根目录；多架构直装常因 python3 等包冲突装不上，
    # sysroot 方式只下载不安装，实测可行）。
    _sysroot="${HALOLITE_ARM64_SYSROOT:-/}"
    (cd src/HaloLite.Linux.Gtk && \
      PKG_CONFIG_PATH="$_sysroot/usr/lib/aarch64-linux-gnu/pkgconfig:$_sysroot/usr/share/pkgconfig" \
      PKG_CONFIG_SYSROOT_DIR="$_sysroot" \
      RUSTFLAGS="-L native=$_sysroot/usr/lib/aarch64-linux-gnu -C link-arg=--sysroot=$_sysroot" \
      CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc \
      cargo build --release --target "$_target")
    cp "src/HaloLite.Linux.Gtk/target/$_target/release/halolite-gui" "$APP/halolite-gui"
    _has_gui=1
  else
    echo "警告：arm64 GUI 未构建（缺 arm64 GTK 开发库），arm64 包只含守护进程+CLI。" >&2
    echo "      在 arm64 机器/CI 上构建，或配多架构 apt 后设 HALOLITE_GUI_ARM64=1。" >&2
  fi
  if [ "$_has_gui" = "1" ]; then
    _gui_dep=", libgtk-4-1, libadwaita-1-0"
    _execs="halolite halolite-gui"
  else
    _gui_dep=""
    _execs="halolite"
  fi

  # ---------- tar.gz ----------
  T="$BUILD/tar-$_suffix/HaloLite-v$VERSION-linux-$_suffix"
  mkdir -p "$T"
  cp -r "$APP"/* "$T/"
  cp "$PKG/99-halolite.rules" "$T/"
  sed 's|ExecStart=%h/.local/bin/halolite watch|ExecStart=%h/.local/opt/halolite/halolite watch|' \
    "$PKG/halolite.service" > "$T/halolite.service"
  cp "$PKG/install.sh" "$T/"
  if [ "$_has_gui" = "1" ]; then _gui_note="图形界面：./halolite-gui（需系统 GTK4 + libadwaita）"
  else _gui_note="本包不含图形界面（arm64 GUI 需原生构建），只有守护进程+CLI"; fi
  cat > "$T/README-Linux.txt" <<EOF
HaloLite for Linux $VERSION ($_suffix, Rust 版，无 .NET 运行时)

安装：./install.sh
手动运行：./halolite probe|status|watch|...
$_gui_note
说明文档：https://github.com/wzyzy0v0/HaloLite
EOF
  # shellcheck disable=SC2086
  fix_perms "$T" $_execs install.sh
  tar -czf "$OUT/HaloLite-v$VERSION-linux-$_suffix.tar.gz" \
    -C "$BUILD/tar-$_suffix" "HaloLite-v$VERSION-linux-$_suffix"

  # ---------- deb ----------
  D="$BUILD/deb-$_suffix"
  mkdir -p "$D/DEBIAN" "$D/usr/bin" "$D/usr/share/applications" \
    "$D/usr/lib/systemd/user" "$D/lib/udev/rules.d" \
    "$D/usr/share/icons/hicolor/256x256/apps" "$D/usr/share/icons/hicolor/48x48/apps" \
    "$D/usr/share/doc/halolite"
  cp "$APP/halolite" "$D/usr/bin/halolite"
  if [ "$_has_gui" = "1" ]; then
    cp "$APP/halolite-gui" "$D/usr/bin/halolite-gui"
    cp "$PKG/halolite-gui.desktop" "$D/usr/share/applications/"
  fi
  cp "$PKG/99-halolite.rules" "$D/lib/udev/rules.d/"
  sed 's|ExecStart=%h/.local/bin/halolite watch|ExecStart=/usr/bin/halolite watch|' \
    "$PKG/halolite.service" > "$D/usr/lib/systemd/user/halolite.service"
  cp "$BUILD/icons/halolite-256.png" "$D/usr/share/icons/hicolor/256x256/apps/halolite.png"
  cp "$BUILD/icons/halolite-48.png" "$D/usr/share/icons/hicolor/48x48/apps/halolite.png"
  cp LICENSE "$D/usr/share/doc/halolite/copyright"
  cp EULA.txt "$D/usr/share/doc/halolite/EULA.txt"
  cat > "$D/DEBIAN/control" <<EOF
Package: halolite
Version: $VERSION
Section: utils
Priority: optional
Architecture: $_debarch
Maintainer: wzyzy0v0 <https://github.com/wzyzy0v0/HaloLite>
Depends: libc6$_ssl_dep$_gui_dep
Description: Edifier Halo PixelBar controller for Linux
 Lightweight controller for the Edifier Halo PixelBar / Soundbar:
 HID control over hidraw, MPRIS lyrics sync, ambient light and
 hardware volume. Rust daemon + CLI with a GTK4/libadwaita GUI.
EOF
  cp "$PKG/debian/postinst" "$D/DEBIAN/postinst"
  # shellcheck disable=SC2086
  fix_perms "$D" $(for e in $_execs; do echo "usr/bin/$e"; done)
  chmod 755 "$D/DEBIAN/postinst"
  dpkg-deb --build --root-owner-group "$D" "$OUT/HaloLite-v$VERSION-linux-$_suffix.deb"

  # ---------- AppImage ----------
  A="$BUILD/AppDir-$_suffix"
  mkdir -p "$A/usr/bin" "$A/usr/share/doc/halolite"
  cp "$APP/halolite" "$A/usr/bin/halolite"
  cp "$APP/docs/EULA.txt" "$APP/docs/LICENSE.txt" "$A/usr/share/doc/halolite/"
  mkdir -p "$A/usr/bin/docs"
  cp "$APP/docs/EULA.txt" "$APP/docs/LICENSE.txt" "$A/usr/bin/docs/"
  if [ "$_has_gui" = "1" ]; then
    cp "$APP/halolite-gui" "$A/usr/bin/halolite-gui"
    if [ "$_suffix" = "x64" ]; then
      _search="/usr/lib/x86_64-linux-gnu:/lib/x86_64-linux-gnu"
    else
      _sysroot="${HALOLITE_ARM64_SYSROOT:-/}"
      _search="$_sysroot/usr/lib/aarch64-linux-gnu:$_sysroot/lib/aarch64-linux-gnu"
    fi
    bundle_gtk_libs "$APP/halolite-gui" "$A/usr/lib" "$_search"
  fi
  cat > "$A/AppRun" <<'EOF'
#!/bin/sh
# HaloLite AppImage 入口：默认打开图形界面；第一个参数为 cli 时转命令行版。
HERE="$(dirname "$(readlink -f "$0")")"
if [ "$1" = "cli" ]; then
  shift
  exec "$HERE/usr/bin/halolite" "$@"
fi
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export GDK_PIXBUF_MODULEDIR="$HERE/usr/lib/gdk-pixbuf-2.0/2.10.0/loaders"
export GIO_EXTRA_MODULES="$HERE/usr/lib/gio/modules"
export GSETTINGS_SCHEMA_DIR="$HERE/usr/share/glib-2.0/schemas"
export XDG_DATA_DIRS="$HERE/usr/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}"
exec "$HERE/usr/bin/halolite-gui" "$@"
EOF
  sed 's|^Exec=.*|Exec=halolite-gui|' "$PKG/halolite-gui.desktop" > "$A/halolite.desktop"
  cp "$BUILD/icons/halolite-256.png" "$A/halolite.png"
  cp "$PKG/halolite.svg" "$A/halolite.svg"
  # shellcheck disable=SC2086
  fix_perms "$A" AppRun $(for e in $_execs; do echo "usr/bin/$e"; done)
  if [ "$_aiarch" = "x86_64" ]; then
    ARCH=x86_64 "$BUILD/squashfs-root/AppRun" --no-appstream "$A" \
      "$OUT/HaloLite-v$VERSION-linux-$_suffix.AppImage"
  else
    _rt="$BUILD/runtime-$_aiarch"
    if [ ! -f "$_rt" ]; then
      curl -fsSL -o "$_rt" "https://github.com/AppImage/AppImageKit/releases/download/continuous/runtime-$_aiarch"
    fi
    ARCH="$_aiarch" "$BUILD/squashfs-root/AppRun" --no-appstream --runtime-file "$_rt" "$A" \
      "$OUT/HaloLite-v$VERSION-linux-$_suffix.AppImage"
  fi
}

case "$ARCHES" in
  x64)   build_arch x64 amd64 x86_64 x86_64-unknown-linux-gnu ;;
  arm64) build_arch arm64 arm64 aarch64 aarch64-unknown-linux-gnu ;;
  all)   build_arch x64 amd64 x86_64 x86_64-unknown-linux-gnu
         build_arch arm64 arm64 aarch64 aarch64-unknown-linux-gnu ;;
  *) echo "未知架构参数：$ARCHES（可用 x64 / arm64 / all）" >&2; exit 2 ;;
esac

(cd "$OUT" && ls HaloLite-v$VERSION-linux-*.deb HaloLite-v$VERSION-linux-*.tar.gz \
  HaloLite-v$VERSION-linux-*.AppImage 2>/dev/null | xargs sha256sum > SHA256SUMS.txt)
echo "完成：$OUT"
ls -la "$OUT"
