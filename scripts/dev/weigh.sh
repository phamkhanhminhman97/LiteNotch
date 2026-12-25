#!/bin/sh
# Checks a release build against weight-budget.toml: the size of the app, a minute at rest, then
# the memory after every page was drawn once.
# A second LiteNotch with settings and data of its own runs in front of the real one meanwhile.
set -eu
cd "$(dirname "$0")/../.."
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/Library/Caches/lite-notch/target}"

work="$(mktemp -d)"
app="$work/LiteNotch.app"
clean_up() {
    LITENOTCH_DIR="$work/data" "$app/Contents/MacOS/lite-notch" ctl quit || true
    sleep 1
    rm -r "$work"
}
sh scripts/bundle.sh "$app" >/dev/null
cargo build --release --quiet --example usage
trap clean_up EXIT

result=0
size="$(du -sk "$app" | awk '{ printf "%.1f", $1 / 1024 }')"
limit="$(awk -F ' *= *' '$1 == "app_mb" { print $2 }' weight-budget.toml)"
echo "app: $size MB, limit $limit MB"
awk -v size="$size" -v limit="$limit" 'BEGIN { exit size > limit }' || result=1

open -n -g --env "LITENOTCH_DIR=$work/data" "$app"
sleep 10
pid="$(pgrep -f "$(basename "$work")/LiteNotch.app/Contents/MacOS")"
"$CARGO_TARGET_DIR/release/examples/usage" --budget weight-budget.toml 60 "$pid" || result=1

for page in clipboard shelf agents media focus system; do
    LITENOTCH_DIR="$work/data" "$app/Contents/MacOS/lite-notch" ctl snapshot "$work/$page.png" "$page"
    sleep 1
done
memory="$("$CARGO_TARGET_DIR/release/examples/usage" 2 "$pid" | sed 's/.*footprint \([0-9.]*\) MB.*/\1/')"
limit="$(awk -F ' *= *' '$1 == "memory_after_use_mb" { print $2 }' weight-budget.toml)"
echo "memory after every page: $memory MB, limit $limit MB"
awk -v used="$memory" -v limit="$limit" 'BEGIN { exit used > limit }' || result=1
exit "$result"
