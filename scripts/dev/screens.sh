#!/bin/sh
# Draws every page, notice and settings page with made-up data into PNG files. Nothing appears on
# screen, and the same code gives the same files.
#
#   sh scripts/dev/screens.sh <folder>            draws into the folder
#   sh scripts/dev/screens.sh <folder> <before>   also names what differs from an older folder
#   sh scripts/dev/screens.sh --docs              renews the pictures of the README
set -eu
root="$(cd "$(dirname "$0")/../.." && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/lite-notch/target}"
draw() {
    cargo run --quiet --manifest-path "$root/Cargo.toml" --features render -- render "$1"
}

if [ "${1:?give a folder or --docs}" = "--docs" ]; then
    work="$(mktemp -d)"
    draw "$work"
    for name in clipboard shelf agents focus system; do
        cp "$work/$name.png" "$root/docs/$name.png"
    done
    cp "$work/notice-agent-waits.png" "$root/docs/notice.png"
    cp "$work/settings-general.png" "$root/docs/settings.png"
    rm -r "$work"
    exit
fi

draw "$1"
if [ $# -gt 1 ]; then
    for file in "$1"/*.png; do
        name="$(basename "$file")"
        if [ ! -e "$2/$name" ]; then
            echo "new: $name"
        elif ! cmp -s "$file" "$2/$name"; then
            echo "changed: $name"
        fi
    done
    for file in "$2"/*.png; do
        [ -e "$1/$(basename "$file")" ] || echo "gone: $(basename "$file")"
    done
fi
