#!/bin/bash
# Builds (unless told not to) and starts nosblox on a Mac as its own app.
# This is the one start path (docs/design/session-lifecycle.md SL1 rule 6): a Mac's own
# start script only sets the variables below and calls this file.
#
# Read docs/design/session-lifecycle.md section 3 before changing it: every permission
# the app holds belongs to a program identity, so this script
#   - keeps one bundle path (~/Applications/nosblox-dev.app),
#   - keeps one signature (identifier dev.nosblox.desktop, one Apple Development
#     identity; sign-macos.sh), and never starts a copy without it,
#   - starts the app with `open`, never by exec, so macOS charges the game's local
#     network traffic to nosblox,
#   - stops a running game first and ends older copies of the app, because a game
#     whose app is gone cannot join anyone on macOS until it is restarted.
#
# Settings (environment):
#   NOSBLOX_SKIP_BUILD=1       do not build; start what the target folder holds
#   NOSBLOX_TARGET_DIR         shared Cargo target folder (default: <repo>/target)
#   NOSBLOX_APP_BUNDLE         the app bundle (default: ~/Applications/nosblox-dev.app)
#   NOSBLOX_STEAM_ROOT         passed on to the app when set
#   NOSBLOX_DATA_DIR           the app's data folder, when it is not the default
set -euo pipefail

# Finder's Terminal session may not have Homebrew or rustup on its PATH.
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export CARGO_NET_OFFLINE=true

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd -P)"
desktop_dir="$repo_dir/apps/desktop"
target_dir="${NOSBLOX_TARGET_DIR:-$repo_dir/target}"
cli="$target_dir/debug/nosblox"
build="$target_dir/debug/nosblox-desktop"
bundle="${NOSBLOX_APP_BUNDLE:-$HOME/Applications/nosblox-dev.app}"
plist="$bundle/Contents/Info.plist"
data_dir="${NOSBLOX_DATA_DIR:-$HOME/Library/Application Support/nosblox}"
log="$HOME/Library/Logs/nosblox-dev.log"
# What the app and the games it starts get as PATH. Fixed, so the Info.plist below is
# the same on every start.
app_path="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin"

# 1. Stop a running game first (SL1 rule 6). The game's local network access on macOS
#    lasts only while the app that started it runs, and step 3 ends that app. The CLI
#    that is on disk now does the stopping, before any build replaces it. Not covered:
#    a game of a pinned release (its own session record), and a Play that is still
#    starting.
stop_games() {
    [ -x "$cli" ] && [ -d "$data_dir/ports" ] || return 0
    local pointer package out
    for pointer in "$data_dir"/ports/*/current-session.json; do
        [ -f "$pointer" ] || continue
        package="$(basename "$(dirname "$pointer")")"
        if out="$("$cli" --data-dir "$data_dir" --catalog-dir "$repo_dir" stop "$package" --json 2>&1)"; then
            echo "A $package game was running; stopped it before replacing nosblox."
            continue
        fi
        case "$out" in
            *SESSION_NOT_RUNNING*) ;;
            *)
                echo "Could not stop the running $package game; not replacing nosblox:" >&2
                printf '%s\n' "$out" | tail -n 5 >&2
                echo "Stop the game in nosblox (Stop on its page), then run this again." >&2
                exit 1
                ;;
        esac
    done
}
stop_games

# 2. Build, unless the caller already did.
if [ "${NOSBLOX_SKIP_BUILD:-0}" != 1 ]; then
    cd "$repo_dir"
    cargo build --locked --offline --target-dir "$target_dir" -p nosblox-cli
    cd "$desktop_dir"
    npm run build
    cargo build --locked --offline --target-dir "$target_dir" \
        --manifest-path src-tauri/Cargo.toml --features tauri/custom-protocol
fi
if [ ! -x "$cli" ] || [ ! -x "$build" ]; then
    echo "No build found ($cli, $build); not starting." >&2
    exit 1
fi

# 3. Only one nosblox app at a time: quit any other copy (the bundle or a bare build)
#    and wait until it is gone. `open` returns at once, so a slow quit would leave two
#    copies running. Matched from the start of the command line, so only the app itself
#    is found: a bare path would also match (and pkill would stop) any shell, editor or
#    agent whose command line merely mentions it.
running="^($bundle/Contents/MacOS/nosblox-desktop|$build)( |\$)"
# A build takes minutes: a game started meanwhile is stopped now.
stop_games
pkill -TERM -f "$running" 2>/dev/null || true
for _ in $(seq 1 50); do
    pgrep -f "$running" >/dev/null || break
    sleep 0.2
done
if pgrep -f "$running" >/dev/null; then
    echo "An older nosblox is still running; not starting a second copy." >&2
    exit 1
fi

# 4. The bundle. Info.plist is written from here on every start and replaced only when
#    it differs: a changed plist breaks the signature, and step 5 signs again.
#    LSEnvironment gives a start from Finder or the Dock the same settings as this
#    script.
mkdir -p "$bundle/Contents/MacOS"
steam_entry=""
if [ -n "${NOSBLOX_STEAM_ROOT:-}" ]; then
    steam_entry="    <key>NOSBLOX_STEAM_ROOT</key><string>$NOSBLOX_STEAM_ROOT</string>
"
fi
data_entry=""
if [ -n "${NOSBLOX_DATA_DIR:-}" ]; then
    data_entry="    <key>NOSBLOX_DATA_DIR</key><string>$NOSBLOX_DATA_DIR</string>
"
fi
new_plist="$(mktemp)"
cat > "$new_plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>dev.nosblox.desktop</string>
  <key>CFBundleName</key><string>nosblox</string>
  <key>CFBundleDisplayName</key><string>nosblox</string>
  <key>CFBundleExecutable</key><string>nosblox-desktop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>nosblox and the games it starts use your local network to host lobbies and to join friends' lobbies.</string>
  <key>LSEnvironment</key><dict>
    <key>NOSBLOX_CLI</key><string>$cli</string>
    <key>NOSBLOX_CATALOG_DIR</key><string>$repo_dir</string>
${steam_entry}${data_entry}    <key>PATH</key><string>$app_path</string>
  </dict>
</dict></plist>
PLIST
cmp -s "$new_plist" "$plist" || cp -f "$new_plist" "$plist"
rm -f "$new_plist"

# Copy the build in only when it changed, so an unchanged build keeps its signature.
# The bundle's own binary cannot be compared (signing rewrites it), so the hash of the
# build it came from is kept beside the bundle.
stamp="$(dirname "$bundle")/.$(basename "$bundle").source.sha256"
build_hash="$(shasum -a 256 "$build" | cut -d' ' -f1)"
if [ ! -f "$bundle/Contents/MacOS/nosblox-desktop" ] || [ "$(cat "$stamp" 2>/dev/null)" != "$build_hash" ]; then
    cp -f "$build" "$bundle/Contents/MacOS/nosblox-desktop"
    printf '%s\n' "$build_hash" > "$stamp"
fi

# 5. One fixed signature, so the keychain's "Always Allow" and the Local Network
#    permission survive rebuilds (sign-macos.sh says why). codesign needs the desktop
#    session. sign-macos.sh exits 0 when it finds no identity, so the result is checked
#    here: a copy that is unsigned or ad-hoc never starts and never reads the nosblox
#    Keychain item.
if ! "$desktop_dir/scripts/sign-macos.sh" "$bundle"; then
    echo "Signing failed; not starting an unsigned build (the keychain would ask again)." >&2
    exit 1
fi
if ! codesign --verify --strict -R '=identifier "dev.nosblox.desktop" and anchor apple generic' "$bundle"; then
    echo "The bundle is not signed with the fixed identity; not starting it." >&2
    exit 1
fi
touch "$bundle"

# 6. Start it as its own app with `open`, not by exec (Emma, 2026-11-30: "Yes, change
#    it"). Run by exec from Terminal, macOS charged the game's local network traffic to
#    Terminal: it asked "Allow 'Terminal' to find devices on local networks?" and a
#    join failed with "No route to host" until that was allowed. Started by `open`,
#    nosblox is its own app to macOS, and the CLI and the game it starts count as
#    nosblox: macOS asks once for "nosblox" and the answer stays with it.
open_args=(-n "$bundle"
    --env "NOSBLOX_CLI=$cli"
    --env "NOSBLOX_CATALOG_DIR=$repo_dir"
    --env "PATH=$app_path"
    --stdout "$log" --stderr "$log")
if [ -n "${NOSBLOX_STEAM_ROOT:-}" ]; then
    open_args+=(--env "NOSBLOX_STEAM_ROOT=$NOSBLOX_STEAM_ROOT")
fi
if [ -n "${NOSBLOX_DATA_DIR:-}" ]; then
    open_args+=(--env "NOSBLOX_DATA_DIR=$NOSBLOX_DATA_DIR")
fi
open "${open_args[@]}"

pid=""
for _ in $(seq 1 50); do
    pid="$(pgrep -f "^$bundle/Contents/MacOS/nosblox-desktop( |\$)" | head -1 || true)"
    [ -n "$pid" ] && break
    sleep 0.2
done
echo "nosblox started: pid ${pid:-none}; output in $log"
