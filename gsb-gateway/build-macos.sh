#!/usr/bin/env bash
# macOS counterpart of build.ps1 / build-linux.sh: builds the Rust data plane
# and the Go control plane for this Mac's architecture and assembles
# ../dist-macos/GSB Gateway.app plus ../GSB_Gateway-macos-<arch>.zip.
# Needs go, cargo and the Xcode command line tools (the menu bar item uses
# Cocoa through cgo):
#   xcode-select --install; brew install go rust
#   bash gsb-gateway/build-macos.sh
# CARGO_TARGET_DIR may point outside the tree.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
root="$(dirname "$here")"
dist="$root/dist-macos"
app="$dist/GSB Gateway.app"
target="${CARGO_TARGET_DIR:-$here/core/target}"
arch="$(uname -m)" # arm64 (Apple Silicon) or x86_64 (Intel)
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$here/core/Cargo.toml" | head -1)"

cp "$root/ui.html" "$root/mini.html" "$here/control/web/"

(cd "$here/core" && cargo test --release --target-dir "$target" &&
  cargo build --release --target-dir "$target")

# Stage files embedded into the single gsb-gateway binary. embedded/gsb-core
# is shared with the Linux build and committed empty, so put the placeholder
# back afterwards: a later plain `go build` must not embed a stale binary.
embedded="$here/control/embedded"
mkdir -p "$embedded"
trap ': > "$embedded/gsb-core"; chmod 644 "$embedded/gsb-core"' EXIT
install -m 755 "$target/release/gsb-core" "$embedded/gsb-core"
cp "$root/list.txt" "$embedded/list.txt"

# CGO on: fyne.io/systray draws the menu bar item with Cocoa.
(cd "$here/control" && go test ./... &&
  CGO_ENABLED=1 go build -trimpath -ldflags '-s -w' -o bin/gsb-gateway .)

rm -rf "$dist"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
install -m 755 "$here/control/bin/gsb-gateway" "$app/Contents/MacOS/gsb-gateway"
cp "$here/macos/BeniOku-macOS.txt" "$dist/BeniOku.txt"

# App icon: tray.png scaled into an .icns.
iconset="$(mktemp -d)/AppIcon.iconset"
mkdir -p "$iconset"
for size in 16 32 128 256; do
  sips -z "$size" "$size" "$here/control/tray.png" --out "$iconset/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size * 2))" "$((size * 2))" "$here/control/tray.png" --out "$iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/AppIcon.icns"
rm -rf "$(dirname "$iconset")"

# LSUIElement: a menu bar app, no Dock icon.
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>GSB Gateway</string>
  <key>CFBundleDisplayName</key><string>GSB Gateway</string>
  <key>CFBundleIdentifier</key><string>com.gsb.gateway</string>
  <key>CFBundleExecutable</key><string>gsb-gateway</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

# Ad-hoc signature: enough to run on the Mac that built it. A copy sent to
# another Mac is quarantined by Gatekeeper (see BeniOku.txt).
codesign --force --sign - "$app"
echo "dist hazir: $app"

zip="$root/GSB_Gateway-macos-$arch.zip"
rm -f "$zip"
(cd "$dist" && ditto -c -k --keepParent "GSB Gateway.app" "$zip")
echo "zip hazir: $zip"
