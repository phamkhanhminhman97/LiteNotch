#!/bin/sh
# Builds dist/LiteNotch.app from a release build and signs it for this Mac only.
set -eu
cd "$(dirname "$0")/.."

cargo build --release --workspace
target="$(cargo metadata --format-version 1 --no-deps | /usr/bin/python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')/release"

app=dist/LiteNotch.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks"
cp "$target/lite-notch" "$app/Contents/MacOS/lite-notch"
cp "$target/libnow_playing_helper.dylib" "$app/Contents/Frameworks/libnow_playing_helper.dylib"
cp packaging/Info.plist "$app/Contents/Info.plist"

# An ad-hoc signature changes with every build, so macOS asks again for the Accessibility permission.
codesign --force --sign - "$app/Contents/Frameworks/libnow_playing_helper.dylib"
codesign --force --sign - "$app"
echo "built $app"
