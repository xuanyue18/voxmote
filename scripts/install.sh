#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
SYSTEMD_USER_DIR="${HOME}/.config/systemd/user"
SERVICE_NAME="voxmote.service"

CLEAN_BUILD=0
for arg in "$@"; do
  case "${arg}" in
    --clean)
      CLEAN_BUILD=1
      ;;
    -h|--help)
      cat <<EOF
用法: $0 [--clean]

选项:
  --clean   先执行 cargo clean 再编译 release（默认增量快速重部署）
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

cd "${ROOT_DIR}"

if [[ "${CLEAN_BUILD}" -eq 1 ]]; then
  echo "[0/4] 清理旧构建产物 (cargo clean)..."
  cargo clean
fi

echo "[1/4] 编译 release 二进制 voxmote..."
cargo build --release

echo "[2/4] 安装可执行文件到 ${BIN_DIR}/voxmote..."
mkdir -p "${BIN_DIR}"
install -m 755 "${ROOT_DIR}/target/release/voxmote" "${BIN_DIR}/voxmote"

echo "[3/4] 安装 systemd 用户服务到 ${SYSTEMD_USER_DIR}/${SERVICE_NAME}..."
mkdir -p "${SYSTEMD_USER_DIR}"
install -m 644 "${ROOT_DIR}/packaging/${SERVICE_NAME}" "${SYSTEMD_USER_DIR}/${SERVICE_NAME}"

echo "[4/4] 重载并重启 ${SERVICE_NAME}..."
systemctl --user daemon-reload
systemctl --user enable --now "${SERVICE_NAME}"
systemctl --user restart "${SERVICE_NAME}"

sleep 0.5
STATE="$(systemctl --user is-active "${SERVICE_NAME}" || true)"
echo ""
echo "部署完成！服务状态: ${STATE}"
echo "  控制面板: http://127.0.0.1:18920"
echo "  服务状态: systemctl --user status ${SERVICE_NAME}"
echo "  实时日志: journalctl --user -u ${SERVICE_NAME} -f"
