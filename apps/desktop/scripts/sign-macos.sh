#!/bin/bash
# Gives a Mac dev build of nosblox one fixed code identity, so the keychain's
# "Always Allow" for the nosblox identity key survives rebuilds.
#
# Why: macOS keeps "Always Allow" as the app's designated requirement. cargo
# leaves an ad-hoc signature whose requirement is the binary's cdhash, which
# changes with every rebuild, so the keychain asked for the login password again
# after each build. Signed with one Apple Development identity and the fixed
# identifier dev.nosblox.desktop, every rebuild has the same requirement:
#   identifier "dev.nosblox.desktop" and anchor apple generic and
#   certificate leaf[subject.CN] = "<identity>" and certificate 1[...] exists
# One "Always Allow" then covers all later builds (until that certificate is
# replaced).
#
# Run it in the desktop session (Terminal), not over SSH: there the login keychain
# holding the signing key is locked and codesign fails with errSecInternalComponent.
# Idempotent: a binary that already has the fixed identity is left alone.
#
# Usage: sign-macos.sh <binary>. Identity: $NOSBLOX_SIGN_IDENTITY, else the first
# valid "Apple Development" code-signing identity in the login keychain.
set -euo pipefail
binary="$1"
identifier="dev.nosblox.desktop"
identity="${NOSBLOX_SIGN_IDENTITY:-$(security find-identity -v -p codesigning | awk -F'"' '/Apple Development/ { print $2; exit }')}"
if [ -z "$identity" ]; then
    echo "sign-macos: no Apple Development identity; this build stays ad-hoc and the keychain will ask again." >&2
    exit 0
fi
requirement="=identifier \"$identifier\" and anchor apple generic and certificate leaf[subject.CN] = \"$identity\""
if codesign --verify --strict -R "$requirement" "$binary" 2>/dev/null; then
    exit 0
fi
codesign --force --sign "$identity" --identifier "$identifier" "$binary"
codesign --verify --strict -R "$requirement" "$binary"
