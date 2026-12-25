#!/bin/sh
# Builds LiteNotch, puts it in /Applications and opens it. Run it again to update.
set -eu
cd "$(dirname "$0")/.."
app=/Applications/LiteNotch.app

if ! xcode-select -p >/dev/null 2>&1; then
    echo "Missing the Command Line Tools. Run: xcode-select --install" >&2
    exit 1
fi
if ! command -v cargo >/dev/null 2>&1; then
    echo "Missing Rust. Run: brew install rust   (or see https://rustup.rs)" >&2
    exit 1
fi

# Building before quitting keeps the installed app running if the build fails.
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/lite-notch/target}"
cargo build --release --workspace

while pgrep -f "^$app/Contents/MacOS/lite-notch" >/dev/null; do
    pkill -f "^$app/Contents/MacOS/lite-notch" || true
    sleep 0.3
done

sh scripts/bundle.sh "$app"
# Finder shows the new icon once the modification date changes.
touch "$app"
open "$app"
echo "LiteNotch is running. Move the pointer to the notch or press Command Shift V."
