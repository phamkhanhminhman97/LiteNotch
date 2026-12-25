#!/bin/sh
# Builds the app from a release build and signs it for this Mac only.
#
#   sh scripts/bundle.sh [path]     the path defaults to dist/LiteNotch.app
set -eu
cd "$(dirname "$0")/.."

# .cargo/config.toml holds a relative path that is only right inside the author's workspace.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/lite-notch/target}"
cargo build --release --workspace
target="$CARGO_TARGET_DIR/release"

app="${1:-dist/LiteNotch.app}"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
cp "$target/lite-notch" "$app/Contents/MacOS/lite-notch"
cp "$target/libnow_playing_helper.dylib" "$app/Contents/Frameworks/libnow_playing_helper.dylib"
cp packaging/Info.plist "$app/Contents/Info.plist"
# The version is written down once, in Cargo.toml.
version="$(awk -F '"' '/^version = / { print $2; exit }' Cargo.toml)"
for key in CFBundleShortVersionString CFBundleVersion; do
    plutil -replace "$key" -string "$version" "$app/Contents/Info.plist"
done
cp packaging/AppIcon.icns "$app/Contents/Resources/AppIcon.icns"

# An ad-hoc signature changes with every build, so macOS asks again for the Accessibility permission.
codesign --force --sign - "$app/Contents/Frameworks/libnow_playing_helper.dylib"
codesign --force --sign - "$app"
echo "built $app"
