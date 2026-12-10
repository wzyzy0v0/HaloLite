#!/bin/sh
# HaloLite Linux 一键安装（用户级，免 root；udev 规则一步需要 sudo）
set -e
DIR="$(cd "$(dirname "$0")" && pwd)"
mkdir -p "$HOME/.local/opt" "$HOME/.local/bin"
rm -rf "$HOME/.local/opt/halolite"
cp -r "$DIR" "$HOME/.local/opt/halolite"
chmod +x "$HOME/.local/opt/halolite/halolite" "$HOME/.local/opt/halolite/halolite-gui"
ln -sf "$HOME/.local/opt/halolite/halolite" "$HOME/.local/bin/halolite"
ln -sf "$HOME/.local/opt/halolite/halolite-gui" "$HOME/.local/bin/halolite-gui"
echo "已安装到 ~/.local/opt/halolite，命令：halolite / halolite-gui"
if [ -f /etc/udev/rules.d/99-halolite.rules ]; then
  echo "udev 规则已存在，跳过"
else
  echo "安装 udev 规则（需要 sudo）..."
  sudo cp "$DIR/99-halolite.rules" /etc/udev/rules.d/
  sudo udevadm control --reload-rules
  echo "udev 规则已装，请把设备断开重连一次"
fi
echo "可选开机自启：cp $DIR/halolite.service ~/.config/systemd/user/ && systemctl --user enable --now halolite"
