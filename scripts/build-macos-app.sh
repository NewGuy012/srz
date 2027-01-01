#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist"
APP_DIR="${DIST_DIR}/srz.app"
RUST_BIN="${ROOT_DIR}/target/release/srz"
CUSTOM_RUST_BIN=0
SKIP_RUST=0
BUILD_DMG=0
DMG_PATH=""
DO_INSTALL=0
DO_OPEN=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-rust) SKIP_RUST=1; shift ;;
    --rust-bin)
      if [[ $# -lt 2 || -z "$2" ]]; then
        echo "Missing path for --rust-bin" >&2
        exit 1
      fi
      RUST_BIN="$2"
      CUSTOM_RUST_BIN=1
      SKIP_RUST=1
      shift 2
      ;;
    --dmg) BUILD_DMG=1; shift ;;
    --dmg-out)
      if [[ $# -lt 2 || -z "$2" ]]; then
        echo "Missing path for --dmg-out" >&2
        exit 1
      fi
      DMG_PATH="$2"
      BUILD_DMG=1
      shift 2
      ;;
    --install) DO_INSTALL=1; shift ;;
    --open) DO_OPEN=1; shift ;;
    -h|--help)
      echo "Usage: $0 [--skip-rust] [--rust-bin <path>] [--dmg] [--dmg-out <path.dmg>] [--install] [--open]"
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      exit 1
      ;;
  esac
done

VERSION="$(sed -n 's/^version = "\([^"]*\)".*/\1/p' "${ROOT_DIR}/Cargo.toml" | head -n 1)"
if [[ -z "${VERSION}" ]]; then
  echo "Failed to read version from Cargo.toml" >&2
  exit 1
fi

if [[ "${BUILD_DMG}" -eq 1 ]]; then
  if [[ -z "${DMG_PATH}" ]]; then
    ARCH="$(uname -m)"
    [[ "${ARCH}" == "arm64" ]] && ARCH="aarch64"
    DMG_PATH="${DIST_DIR}/srz-v${VERSION}-${ARCH}-apple-darwin.dmg"
  elif [[ "${DMG_PATH}" != *.dmg ]]; then
    echo "DMG output path must end with .dmg: ${DMG_PATH}" >&2
    exit 1
  fi
fi

if [[ "${CUSTOM_RUST_BIN}" -eq 1 ]]; then
  if [[ ! -f "${RUST_BIN}" || ! -x "${RUST_BIN}" ]]; then
    echo "Rust binary not found or not executable: ${RUST_BIN}" >&2
    exit 1
  fi
  echo "==> Using provided srz binary (${RUST_BIN})"
elif [[ "${SKIP_RUST}" -eq 0 || ! -x "${RUST_BIN}" ]]; then
  echo "==> Building release srz binary (v${VERSION})..."
  (cd "${ROOT_DIR}" && cargo build --release --locked)
else
  echo "==> Reusing existing release srz binary (${RUST_BIN})"
fi

echo "==> Building Swift menu bar app..."
if [[ -z "${DEVELOPER_DIR:-}" ]]; then
  ACTIVE_DEV_DIR="$(xcode-select -p 2>/dev/null || true)"
  if [[ "${ACTIVE_DEV_DIR}" != *.app/Contents/Developer && -d "/Applications/Xcode.app/Contents/Developer" ]]; then
    export DEVELOPER_DIR="/Applications/Xcode.app/Contents/Developer"
  fi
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

WORK_TMP="$(mktemp -d "${TMPDIR:-/tmp}/srz-macos-build.XXXXXX")"
trap 'rm -rf "${WORK_TMP}"' EXIT
echo "==> Generating AppIcon.icns..."
swift "${ROOT_DIR}/scripts/generate-app-icon.swift" "${WORK_TMP}/AppIcon.iconset"
/usr/bin/iconutil -c icns "${WORK_TMP}/AppIcon.iconset" -o "${APP_DIR}/Contents/Resources/AppIcon.icns"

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

if [[ "${BUILD_DMG}" -eq 1 ]]; then
  echo "==> Packaging ${DMG_PATH}..."
  DMG_STAGE="${WORK_TMP}/dmg-stage"
  mkdir -p "${DMG_STAGE}" "$(dirname "${DMG_PATH}")"
  ditto "${APP_DIR}" "${DMG_STAGE}/srz.app"
  ln -s /Applications "${DMG_STAGE}/Applications"
  rm -f "${DMG_PATH}"

  # Retry on transient Spotlight "Resource busy" failures in headless CI.
  dmg_created=0
  for attempt in 1 2 3; do
    if hdiutil create \
      -volname "srz" \
      -srcfolder "${DMG_STAGE}" \
      -ov \
      -format UDZO \
      -imagekey zlib-level=9 \
      "${DMG_PATH}"; then
      dmg_created=1
      break
    fi
    echo "Warning: hdiutil create attempt ${attempt} failed; retrying..." >&2
    sleep 2
  done
  if [[ "${dmg_created}" -ne 1 ]]; then
    echo "Failed to create DMG at ${DMG_PATH}" >&2
    exit 1
  fi
  hdiutil verify "${DMG_PATH}"
  echo "==> Built DMG ${DMG_PATH}"
fi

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
