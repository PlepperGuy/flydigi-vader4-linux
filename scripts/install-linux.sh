#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"

echo "==> Building release binaries (vader4ctl CLI & vader4-gui)..."
cargo build --release --manifest-path "${ROOT_DIR}/Cargo.toml" -p vader4-cli -p vader4-gui

mkdir -p "${BIN_DIR}"
install -m 0755 "${ROOT_DIR}/target/release/vader4ctl" "${BIN_DIR}/vader4ctl"
install -m 0755 "${ROOT_DIR}/target/release/vader4-gui" "${BIN_DIR}/vader4-gui"

echo "==> Installed binaries to ${BIN_DIR}:"
echo "    - ${BIN_DIR}/vader4ctl"
echo "    - ${BIN_DIR}/vader4-gui"

echo ""
echo "==> Optional: install udev rules for non-root wired USB access:"
echo "    sudo install -m 0644 \"${ROOT_DIR}/udev/99-flydigi-vader4.rules\" /etc/udev/rules.d/"
echo "    sudo udevadm control --reload-rules && sudo udevadm trigger"
echo ""
if [[ "${1:-}" == "--install-udev" ]]; then
  echo "==> Installing udev rules via sudo..."
  sudo install -m 0644 "${ROOT_DIR}/udev/99-flydigi-vader4.rules" /etc/udev/rules.d/
  sudo udevadm control --reload-rules
  sudo udevadm trigger
  echo "Done. Replug your Vader 4 Pro if it was already connected."
fi
