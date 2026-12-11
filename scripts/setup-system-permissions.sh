#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "请使用 sudo 运行本脚本，例如："
  echo "  sudo $0"
  exit 1
fi

TARGET_USER="${SUDO_USER:-$USER}"
RULE_FILE="/etc/udev/rules.d/99-voxmote-uinput.rules"
MODULES_FILE="/etc/modules-load.d/voxmote-uinput.conf"

echo "[1/4] 写入 udev 规则 ${RULE_FILE}..."
cat > "${RULE_FILE}" <<'EOF'
# Allow members of the input group (and local active sessions via uaccess) to use /dev/uinput
KERNEL=="uinput", MODE="0660", GROUP="input", TAG+="uaccess", OPTIONS+="static_node=uinput"
EOF

echo "[2/4] 确保开机自动加载 uinput 内核模块..."
echo "uinput" > "${MODULES_FILE}"
modprobe uinput || true

echo "[3/4] 确保用户 ${TARGET_USER} 位于 input 组..."
if id -nG "${TARGET_USER}" | tr ' ' '\n' | grep -qx "input"; then
  echo "  用户 ${TARGET_USER} 已在 input 组中。"
else
  usermod -aG input "${TARGET_USER}"
  echo "  已将 ${TARGET_USER} 加入 input 组（需重新登录后生效）。"
fi

echo "[4/4] 重新加载 udev 规则..."
udevadm control --reload-rules
udevadm trigger --name-match=uinput || true

echo "完成！当前 /dev/uinput 权限："
ls -la /dev/uinput
