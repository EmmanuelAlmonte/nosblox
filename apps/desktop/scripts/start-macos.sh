#!/bin/bash
set -euo pipefail

# Finder's Terminal session may not have Homebrew or rustup on its PATH.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export CARGO_NET_OFFLINE=true

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd -P)"
desktop_dir="$repo_dir/apps/desktop"
cli_target="${NOSBLOX_CLI_TARGET_DIR:-$repo_dir/target}"
app_target="${NOSBLOX_APP_TARGET_DIR:-$desktop_dir/src-tauri/target}"

cd "$repo_dir"
cargo build --locked --offline --target-dir "$cli_target" -p nosblox-cli

cd "$desktop_dir"
npm run build
cargo build --locked --offline --target-dir "$app_target" \
    --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol

# Run the build from one app bundle, ~/Applications/nosblox-dev.app, refreshed
# from this build every start: macOS, Finder and an agent's computer use then know
# exactly one "nosblox" app, and it is the current build (2026-11-30: an older
# bundle kept running beside a new bare build and took the test's clicks).
bundle="${NOSBLOX_APP_BUNDLE:-$HOME/Applications/nosblox-dev.app}"
pkill -TERM -f "nosblox-dev.app/Contents/MacOS/nosblox-desktop" 2>/dev/null || true
pkill -TERM -f "$app_target/debug/nosblox-desktop" 2>/dev/null || true
mkdir -p "$bundle/Contents/MacOS"
if [ ! -f "$bundle/Contents/Info.plist" ]; then
    cat > "$bundle/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.nosblox.desktop</string>
  <key>CFBundleName</key><string>nosblox</string>
  <key>CFBundleDisplayName</key><string>nosblox</string>
  <key>CFBundleExecutable</key><string>nosblox-desktop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
</dict></plist>
PLIST
fi
cp -f "$app_target/debug/nosblox-desktop" "$bundle/Contents/MacOS/nosblox-desktop"

# One fixed signature, so the keychain's "Always Allow" survives rebuilds
# (sign-macos.sh says why). Never start an app that lost it.
"$desktop_dir/scripts/sign-macos.sh" "$bundle"

cd "$repo_dir"
export NOSBLOX_CLI="$cli_target/debug/nosblox"
export NOSBLOX_CATALOG_DIR="$repo_dir"
exec "$bundle/Contents/MacOS/nosblox-desktop"
