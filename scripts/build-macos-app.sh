#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist"
APP_DIR="${DIST_DIR}/srz.app"
SKIP_RUST=0
DO_INSTALL=0
DO_OPEN=0

for arg in "$@"; do
  case "$arg" in
    --skip-rust) SKIP_RUST=1 ;;
    --install) DO_INSTALL=1 ;;
    --open) DO_OPEN=1 ;;
    -h|--help)
      echo "Usage: $0 [--skip-rust] [--install] [--open]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "${ROOT_DIR}/Cargo.toml" | head -n 1)"
if [[ -z "${VERSION}" ]]; then
  echo "Failed to read version from Cargo.toml" >&2
  exit 1
fi

RUST_BIN="${ROOT_DIR}/target/release/srz"
if [[ "${SKIP_RUST}" -eq 0 || ! -x "${RUST_BIN}" ]]; then
  echo "==> Building release srz binary (v${VERSION})..."
  (cd "${ROOT_DIR}" && cargo build --release --locked)
else
  echo "==> Reusing existing release srz binary (${RUST_BIN})"
fi

echo "==> Building Swift menu bar app..."
if [[ -z "${DEVELOPER_DIR:-}" && -d "/Applications/Xcode.app/Contents/Developer" ]]; then
  export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
fi
(cd "${ROOT_DIR}/macos" && swift build -c release)
SWIFT_BIN="$(cd "${ROOT_DIR}/macos" && swift build -c release --show-bin-path)/srz-app"

if [[ ! -x "${SWIFT_BIN}" ]]; then
  echo "Swift executable not found at ${SWIFT_BIN}" >&2
  exit 1
fi

echo "==> Assembling ${APP_DIR}..."
rm -rf "${APP_DIR}"
mkdir -p "${APP_DIR}/Contents/MacOS" "${APP_DIR}/Contents/Helpers" "${APP_DIR}/Contents/Resources"
cp "${SWIFT_BIN}" "${APP_DIR}/Contents/MacOS/srz-app"
cp "${RUST_BIN}" "${APP_DIR}/Contents/Helpers/srz"
chmod +x "${APP_DIR}/Contents/MacOS/srz-app" "${APP_DIR}/Contents/Helpers/srz"

ICON_TMP="$(mktemp -d "${TMPDIR:-/tmp}/srz-iconset.XXXXXX")"
trap 'rm -rf "${ICON_TMP}"' EXIT
echo "==> Generating AppIcon.icns..."
swift "${ROOT_DIR}/scripts/generate-app-icon.swift" "${ICON_TMP}/AppIcon.iconset"
/usr/bin/iconutil -c icns "${ICON_TMP}/AppIcon.iconset" -o "${APP_DIR}/Contents/Resources/AppIcon.icns"

cat > "${APP_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>srz</string>
    <key>CFBundleDisplayName</key>
    <string>srz</string>
    <key>CFBundleExecutable</key>
    <string>srz-app</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>com.newguy012.srz</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key>
    <string>14.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
    <key>NSPrincipalClass</key>
    <string>NSApplication</string>
</dict>
</plist>
EOF

echo "==> Ad-hoc signing srz.app..."
codesign --force --sign - "${APP_DIR}/Contents/Helpers/srz"
codesign --force --sign - "${APP_DIR}"
codesign --verify --deep --strict "${APP_DIR}"

TARGET_APP="${APP_DIR}"
if [[ "${DO_INSTALL}" -eq 1 ]]; then
  echo "==> Installing to /Applications/srz.app..."
  rm -rf "/Applications/srz.app"
  cp -R "${APP_DIR}" "/Applications/srz.app"
  TARGET_APP="/Applications/srz.app"
fi

echo "==> Built ${TARGET_APP} (srz v${VERSION})"
if [[ "${DO_OPEN}" -eq 1 ]]; then
  open "${TARGET_APP}"
fi
