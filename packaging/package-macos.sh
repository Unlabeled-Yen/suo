#!/bin/bash
# 把 suo-app binary 打包成 macOS .app（選單列 app，隱藏 dock）。
# 產物：dist/Suo.app
set -e
cd "$(dirname "$0")/.."

VERSION="0.1.0"
BUNDLE_ID="com.yen.suo"
APP="dist/Suo.app"

echo "→ build release"
cargo build --release --bin suo-app

echo "→ 組 .app 結構"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
cp target/release/suo-app "$APP/Contents/MacOS/suo-app"
cp packaging/Suo.icns "$APP/Contents/Resources/Suo.icns"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Suo</string>
    <key>CFBundleDisplayName</key><string>Suo</string>
    <key>CFBundleExecutable</key><string>suo-app</string>
    <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
    <key>CFBundleIconFile</key><string>Suo</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>${VERSION}</string>
    <key>CFBundleVersion</key><string>${VERSION}</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <!-- 選單列 app：不在 Dock、不搶 focus -->
    <key>LSUIElement</key><true/>
    <key>NSMicrophoneUsageDescription</key><string>Suo 需要麥克風以轉錄你的語音指令。</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST

echo "→ ad-hoc 簽章"
codesign --force --deep --sign - "$APP"

echo "✅ 完成: $APP"
echo "   安裝：把 dist/Suo.app 拖進 /Applications"
echo "   首次打開若被 Gatekeeper 擋：右鍵 → 打開（或 xattr -dr com.apple.quarantine $APP）"
