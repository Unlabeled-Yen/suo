#!/bin/bash
# 安裝 Suo.app 到 /Applications 並設定開機自啟（登入項目）。
set -e
cd "$(dirname "$0")/.."

SRC="dist/Suo.app"
DST="/Applications/Suo.app"

if [ ! -d "$SRC" ]; then
    echo "找不到 $SRC，先跑 packaging/package-macos.sh"
    exit 1
fi

echo "→ 安裝到 /Applications"
# ditto 直接覆寫，免 rm
ditto "$SRC" "$DST"

echo "→ 清除 Gatekeeper quarantine"
xattr -dr com.apple.quarantine "$DST" 2>/dev/null || true

echo "→ 註冊登入項目（開機自啟）"
osascript -e 'tell application "System Events" to delete (every login item whose name is "Suo")' 2>/dev/null || true
osascript -e 'tell application "System Events" to make login item at end with properties {path:"/Applications/Suo.app", hidden:true}'

echo "✅ 已安裝 + 開機自啟。"
echo "   立即啟動：open /Applications/Suo.app"
echo "   取消自啟：系統設定 > 一般 > 登入項目 → 移除 Suo"
