#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
source "${SCRIPT_DIR}/config.env"

INSTALL_PATH="/Library/Audio/Plug-Ins/HAL/${DRIVER_NAME}.driver"

if [[ -d "${INSTALL_PATH}" ]]; then
  echo "==> Removing ${INSTALL_PATH} (requires sudo)..."
  sudo rm -rf "${INSTALL_PATH}"
else
  echo "==> ${INSTALL_PATH} is not installed; nothing to remove."
fi

echo "==> Restarting coreaudiod..."
sudo killall -9 coreaudiod || true

echo "==> Uninstalled ${DEVICE_NAME}."
