#!/bin/bash
# Build Clawlock.app and install it in /Applications.
#
#   scripts/bundle.sh              build, sign for this Mac, install
#   scripts/bundle.sh --no-install build only (target/release/bundle/Clawlock.app)
#
# Needs only what macOS and Rust ship: cargo, swift, sips, iconutil, codesign.
set -euo pipefail

cd "$(dirname "$0")/.."
ROOT=$(pwd)

APP_NAME="Clawlock"
BUNDLE_ID="com.bimalthapa.clawlock"
BINARY="clawlock"
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
ICON_SVG="assets/icons/app-icon.svg"
ICNS="assets/AppIcon.icns"
OUT="target/release/bundle"
APP="$OUT/$APP_NAME.app"
INSTALL_DIR="/Applications"

install=true
for arg in "$@"; do
    case "$arg" in
        --no-install) install=false ;;
        *) echo "Unknown option: $arg" >&2; exit 2 ;;
    esac
done

# 1. App icon: regenerate the .icns when the SVG is newer (or it's missing).
if [[ ! -f "$ICNS" || "$ICON_SVG" -nt "$ICNS" ]]; then
    echo "==> Rendering app icon"
    work=$(mktemp -d)
    iconset="$work/AppIcon.iconset"
    mkdir "$iconset"
    swift scripts/render-icon.swift "$ICON_SVG" "$work/icon-1024.png" 1024
    for size in 16 32 128 256 512; do
        sips -z $size $size "$work/icon-1024.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
        double=$((size * 2))
        sips -z $double $double "$work/icon-1024.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
    done
    iconutil -c icns "$iconset" -o "$ICNS"
    rm -rf "$work"
fi

# 2. Release build.
echo "==> Building $APP_NAME $VERSION (release)"
cargo build --release

# 3. Assemble the bundle.
echo "==> Assembling $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp "target/release/$BINARY" "$APP/Contents/MacOS/$BINARY"
cp "$ICNS" "$APP/Contents/Resources/AppIcon.icns"
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>$APP_NAME</string>
    <key>CFBundleDisplayName</key>
    <string>$APP_NAME</string>
    <key>CFBundleIdentifier</key>
    <string>$BUNDLE_ID</string>
    <key>CFBundleExecutable</key>
    <string>$BINARY</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>$VERSION</string>
    <key>CFBundleVersion</key>
    <string>$VERSION</string>
    <key>LSMinimumSystemVersion</key>
    <string>11.0</string>
    <key>LSApplicationCategoryType</key>
    <string>public.app-category.productivity</string>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
PLIST

# 4. Sign for this Mac only (ad hoc). Without a Developer ID certificate,
#    other Macs will say the app is from an unidentified developer.
echo "==> Signing (ad hoc)"
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict "$APP"

if ! $install; then
    echo "Built $ROOT/$APP"
    exit 0
fi

# 5. Install. Refuse while it's running rather than pull it out from under you.
if pgrep -f "$INSTALL_DIR/$APP_NAME.app/Contents/MacOS/$BINARY" >/dev/null; then
    echo "$APP_NAME is running. Quit it (Cmd-Q) and run this again." >&2
    exit 1
fi
echo "==> Installing to $INSTALL_DIR/$APP_NAME.app"
rm -rf "$INSTALL_DIR/$APP_NAME.app"
ditto "$APP" "$INSTALL_DIR/$APP_NAME.app"
# Make Finder, the Dock and Spotlight pick up the new icon and version.
touch "$INSTALL_DIR/$APP_NAME.app"
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f "$INSTALL_DIR/$APP_NAME.app" || true
echo "Installed. Open it from Launchpad, Spotlight (Cmd-Space, \"Clawlock\") or /Applications."
