#!/bin/sh
# HaloLite Linux 发布打包：x64 + arm64 双架构，各产出 deb / tar.gz / AppImage + 汇总 SHA256SUMS。
# 用法：在仓库根目录执行  src/HaloLite.Linux/packaging/build-release.sh [输出目录] [x64|arm64|all]
# 依赖：.NET 10 SDK、dpkg-deb；AppImage 需要 appimagetool（脚本会尝试自动下载到构建目录）。
# 注意：构建目录不要放在 /tmp 等小容量 tmpfs 上（自包含发布约 200MB/架构）。
# 布局：CLI 与 GUI 合并发布到同一目录共享一套 .NET 运行时（避免运行时重复打包）；
# 所有载荷统一权限（目录 755 / 文件 644 / 可执行 755），否则普通用户读不了 DLL。
set -e
VERSION=1.0.3
OUT="${1:-./release-linux}"
ARCHES="${2:-all}"
BUILD="$(mktemp -d -p . halolite-build.XXXXXX)"
trap 'rm -rf "$BUILD"' EXIT
mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd)"

# 权限归一化：$1=目录，之后参数为需要 +x 的可执行文件（相对路径）
fix_perms() {
  _root="$1"; shift
  find "$_root" -type d -exec chmod 755 {} +
  find "$_root" -type f -exec chmod 644 {} +
  for _f in "$@"; do chmod 755 "$_root/$_f"; done
}

export DOTNET_CLI_TELEMETRY_OPTOUT=1

# appimagetool 只需准备一次（arm64 另需 aarch64 版 runtime 文件）
TOOL="$BUILD/appimagetool.AppImage"
if [ ! -x "$TOOL" ]; then
  curl -fsSL -o "$TOOL" "https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-x86_64.AppImage"
  chmod +x "$TOOL"
fi
(cd "$BUILD" && ./appimagetool.AppImage --appimage-extract >/dev/null)

# $1=RID(linux-x64/linux-arm64) $2=包架构后缀(x64/arm64) $3=deb架构(amd64/arm64) $4=AppImage架构(x86_64/aarch64)
build_arch() {
  _rid="$1"; _suffix="$2"; _debarch="$3"; _aiarch="$4"
  echo "=== 构建 $_rid ==="
  APP="$BUILD/app-$_suffix"
  dotnet publish src/HaloLite.Linux -c Release -r "$_rid" --self-contained -o "$APP" --nologo
  dotnet publish src/HaloLite.Linux.Gui -c Release -r "$_rid" --self-contained -o "$APP" --nologo
  find "$APP" -name '*.pdb' -delete

  # ---------- tar.gz ----------
  T="$BUILD/tar-$_suffix/halolite-$VERSION-linux-$_suffix"
  mkdir -p "$T"
  cp -r "$APP"/* "$T/"
  cp src/HaloLite.Linux/packaging/99-halolite.rules "$T/"
  sed 's|ExecStart=%h/.local/bin/halolite watch|ExecStart=%h/.local/opt/halolite/halolite watch|' \
    src/HaloLite.Linux/packaging/halolite.service > "$T/halolite.service"
  cp src/HaloLite.Linux/packaging/install.sh "$T/"
  cat > "$T/README-Linux.txt" <<EOF
HaloLite for Linux $VERSION ($_suffix, 自包含，免装 .NET)

安装：./install.sh
手动运行：./halolite probe|status|watch|... ；图形界面：./halolite-gui
说明文档：https://github.com/wzyzy0v0/HaloLite/tree/main/src/HaloLite.Linux
EOF
  fix_perms "$T" halolite halolite-gui install.sh
  tar -czf "$OUT/halolite-$VERSION-linux-$_suffix.tar.gz" -C "$BUILD/tar-$_suffix" "halolite-$VERSION-linux-$_suffix"

  # ---------- deb ----------
  D="$BUILD/deb-$_suffix"
  mkdir -p "$D/DEBIAN" "$D/opt/halolite" "$D/usr/bin" "$D/usr/share/applications" \
    "$D/usr/lib/systemd/user" "$D/lib/udev/rules.d" \
    "$D/usr/share/icons/hicolor/256x256/apps" "$D/usr/share/icons/hicolor/48x48/apps" \
    "$D/usr/share/doc/halolite"
  cp -r "$APP"/* "$D/opt/halolite/"
  ln -s /opt/halolite/halolite "$D/usr/bin/halolite"
  ln -s /opt/halolite/halolite-gui "$D/usr/bin/halolite-gui"
  cp src/HaloLite.Linux/packaging/99-halolite.rules "$D/lib/udev/rules.d/"
  sed 's|ExecStart=%h/.local/bin/halolite watch|ExecStart=/usr/bin/halolite watch|' \
    src/HaloLite.Linux/packaging/halolite.service > "$D/usr/lib/systemd/user/halolite.service"
  cp src/HaloLite.Linux/packaging/halolite-gui.desktop "$D/usr/share/applications/"
  cp src/HaloLite.Linux/packaging/icons/halolite-256.png "$D/usr/share/icons/hicolor/256x256/apps/halolite.png"
  cp src/HaloLite.Linux/packaging/icons/halolite-48.png "$D/usr/share/icons/hicolor/48x48/apps/halolite.png"
  cp LICENSE "$D/usr/share/doc/halolite/copyright"
  cp EULA.txt "$D/usr/share/doc/halolite/EULA.txt"
  sed "s/^Architecture: .*/Architecture: $_debarch/" \
    src/HaloLite.Linux/packaging/debian/control > "$D/DEBIAN/control"
  cp src/HaloLite.Linux/packaging/debian/postinst "$D/DEBIAN/postinst"
  fix_perms "$D" opt/halolite/halolite opt/halolite/halolite-gui
  chmod 755 "$D/DEBIAN/postinst"
  dpkg-deb --build --root-owner-group "$D" "$OUT/halolite_${VERSION}_${_debarch}.deb"

  # ---------- AppImage ----------
  A="$BUILD/AppDir-$_suffix"
  mkdir -p "$A/usr/opt/halolite"
  cp -r "$APP"/* "$A/usr/opt/halolite/"
  cp src/HaloLite.Linux/packaging/AppRun "$A/AppRun"
  sed 's|^Exec=.*|Exec=halolite-gui|' \
    src/HaloLite.Linux/packaging/halolite-gui.desktop > "$A/halolite.desktop"
  cp src/HaloLite.Linux/packaging/icons/halolite-256.png "$A/halolite.png"
  cp src/HaloLite.Linux/packaging/halolite.svg "$A/halolite.svg"
  fix_perms "$A" AppRun usr/opt/halolite/halolite usr/opt/halolite/halolite-gui
  if [ "$_aiarch" = "x86_64" ]; then
    ARCH=x86_64 "$BUILD/squashfs-root/AppRun" --no-appstream "$A" "$OUT/HaloLite-$VERSION-x86_64.AppImage"
  else
    _rt="$BUILD/runtime-$_aiarch"
    if [ ! -f "$_rt" ]; then
      curl -fsSL -o "$_rt" "https://github.com/AppImage/AppImageKit/releases/download/continuous/runtime-$_aiarch"
    fi
    ARCH="$_aiarch" "$BUILD/squashfs-root/AppRun" --no-appstream --runtime-file "$_rt" "$A" "$OUT/HaloLite-$VERSION-$_aiarch.AppImage"
  fi
}

case "$ARCHES" in
  x64)   build_arch linux-x64 x64 amd64 x86_64 ;;
  arm64) build_arch linux-arm64 arm64 arm64 aarch64 ;;
  all)   build_arch linux-x64 x64 amd64 x86_64; build_arch linux-arm64 arm64 arm64 aarch64 ;;
  *) echo "未知架构参数：$ARCHES（可用 x64 / arm64 / all）" >&2; exit 2 ;;
esac

# ---------- 校验 ----------
(cd "$OUT" && ls halolite_*deb halolite-*.tar.gz HaloLite-*.AppImage 2>/dev/null | xargs sha256sum > SHA256SUMS.txt)
echo "完成：$OUT"
ls -la "$OUT"
