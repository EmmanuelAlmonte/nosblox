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

# One fixed signature, so the keychain's "Always Allow" survives rebuilds
# (sign-macos.sh says why). Never start an app that lost it.
"$desktop_dir/scripts/sign-macos.sh" "$app_target/debug/nosblox-desktop"

cd "$repo_dir"
export NOSBLOX_CLI="$cli_target/debug/nosblox"
export NOSBLOX_CATALOG_DIR="$repo_dir"
exec "$app_target/debug/nosblox-desktop"
