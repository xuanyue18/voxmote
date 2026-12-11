#!/usr/bin/env bash
set -euo pipefail

BIN_PATH="${HOME}/.local/bin/voxmote"
SERVICE_NAME="voxmote.service"
SERVICE_PATH="${HOME}/.config/systemd/user/${SERVICE_NAME}"
CONFIG_DIR="${XDG_CONFIG_HOME:-${HOME}/.config}/voxmote"

PURGE_CONFIG=0
for arg in "$@"; do
  case "${arg}" in
    --purge)
      PURGE_CONFIG=1
      ;;
    -h|--help)
      cat <<EOF
用法: $0 [--purge]

选项:
  --purge   同时删除 ${CONFIG_DIR}（默认保留用户配置与备份）
  -h,--help 显示此帮助
EOF
      exit 0
      ;;
    *)
      echo "未知参数: ${arg}" >&2
      exit 1
      ;;
  esac
done

echo "[1/3] 停止并禁用 ${SERVICE_NAME}..."
systemctl --user disable --now "${SERVICE_NAME}" 2>/dev/null || true

echo "[2/3] 移除服务单元与可执行文件..."
rm -f "${SERVICE_PATH}" "${BIN_PATH}"
systemctl --user daemon-reload

if [[ "${PURGE_CONFIG}" -eq 1 ]]; then
  echo "[3/3] 清理配置目录 ${CONFIG_DIR}..."
  rm -rf "${CONFIG_DIR}"
else
  echo "[3/3] 已保留用户配置与备份目录: ${CONFIG_DIR}（如需一并删除请使用 --purge）"
fi

echo ""
echo "卸载完成（未修改系统 udev 规则、fcitx5 或 Niri 配置）。"
