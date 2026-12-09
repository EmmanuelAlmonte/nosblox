#!/bin/bash
# One command for every check (docs/design/session-lifecycle.md SL6 item 1).
# Run it before each batch of commits: scripts/check.sh
#
# The Windows firewall audit brackets the suite. The suite stops at the first failure:
#   root workspace:  cargo fmt --check, clippy -D warnings, tests
#   desktop crate:   cargo fmt --check, clippy -D warnings, tests
#   front end:       type check, lint, tests
#   diagnostics:    portable trace fixtures (Python standard library)
# Cargo runs --offline --locked. Node runs the tools from the installed workspace
# dependencies without going through a platform-specific npm command shim.
# One line is printed per step. A failing step prints the end of its output and the
# path of its full log.
#
# Options: --no-tests skips the test steps (a quick pre-check, not a pass).
set -uo pipefail

export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
export CARGO_NET_OFFLINE=true

tests=1
for arg in "$@"; do
    case "$arg" in
        --no-tests) tests=0 ;;
        *) echo "check.sh: unknown option $arg" >&2; exit 2 ;;
    esac
done

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd -P)"
desktop_dir="$repo_dir/apps/desktop"
target_dir="${CARGO_TARGET_DIR:-$repo_dir/target}"
temp_parent="${TMPDIR:-${TEMP:-/tmp}}"
python=(python3)
if [ "${OS:-}" = Windows_NT ]; then
    # Load native Windows PowerShell modules even when launched from PowerShell 7.
    windows_powershell=(env -u PSModulePath powershell.exe -NoProfile -NonInteractive)
    target_dir="$(cd "$repo_dir" && cygpath -am "$target_dir")" || exit 1
    temp_parent="$(cygpath -au "$temp_parent")" || exit 1
    if command -v py.exe >/dev/null 2>&1; then python=(py.exe -3); fi
    if [ -z "${LIB:-}" ] || [ -z "${VCToolsInstallDir:-}" ]; then
        msvc_env="$("${windows_powershell[@]}" -File "$(cygpath -aw "$repo_dir/scripts/windows-build-env.ps1")")" || exit 1
        while IFS='=' read -r name value; do
            value="${value%$'\r'}"
            case "$name" in
                INCLUDE|LIB|LIBPATH|VCToolsInstallDir) export "$name=$value" ;;
                Path|PATH) PATH="$PATH:$(cygpath -pu "$value")" ;;
            esac
        done <<< "$msvc_env"
    fi
    link_bin="$(cygpath -au "${VCToolsInstallDir:?Missing Visual C++ tool path}")/bin/Hostx64/x64"
    [ -f "$link_bin/link.exe" ] || { echo "check.sh: Visual C++ linker missing" >&2; exit 1; }
    export PATH="$link_bin:$PATH"
else
    case "$target_dir" in /*) ;; *) target_dir="$repo_dir/$target_dir" ;; esac
    if [ "$(uname -s)" = Darwin ]; then
        open_files="$(ulimit -Sn)"
        # The private-relay suite opens many simultaneous loopback connections.
        if [ "$open_files" != unlimited ] && [ "$open_files" -lt 4096 ]; then
            ulimit -Sn 4096 || exit 1
        fi
    fi
fi
export CARGO_TARGET_DIR="$target_dir"
TMPDIR="$(cd "$temp_parent" && pwd -P)" || exit 1
export TMPDIR
if [ "${OS:-}" = Windows_NT ]; then
    TEMP="$(cygpath -aw "$TMPDIR")" || exit 1
    export TEMP TMP="$TEMP"
fi
logs="$(mktemp -d "$TMPDIR/nosblox-check.XXXXXX")" || exit 1
count=0

# step <name> <directory> <command...>
step() {
    local name="$1" dir="$2"
    shift 2
    count=$((count + 1))
    local log="$logs/$count-$(echo "$name" | tr ' /' '--').log"
    local start=$SECONDS
    if (cd "$dir" && "$@") >"$log" 2>&1; then
        echo "ok    $name ($((SECONDS - start)) s)"
    else
        echo "FAIL  $name ($((SECONDS - start)) s)"
        echo "----- last 40 lines of $log"
        tail -n 40 "$log"
        echo "----- full log: $log"
        exit 1
    fi
}

finish() {
    local status="$1"
    if [ "${OS:-}" = Windows_NT ]; then
        step "Windows firewall after checks" "$repo_dir" "${firewall_check[@]}"
    fi
    if [ "$status" -ne 0 ]; then
        exit "$status"
    fi
    rm -rf "$logs"
    if [ "$tests" = 1 ]; then
        echo "All checks passed."
    else
        echo "Checks passed. Tests were skipped (--no-tests): this is not a full pass."
    fi
}

if [ "${OS:-}" = Windows_NT ]; then
    firewall_since="$("${windows_powershell[@]}" -Command 'Get-Date -Format o')" || exit 1
    firewall_script="$(cygpath -aw "$desktop_dir/scripts/firewall-path-check.ps1")" || exit 1
    firewall_check=("${windows_powershell[@]}" -File "$firewall_script"
        -Since "${firewall_since%$'\r'}")
    step "Windows firewall before checks" "$repo_dir" "${firewall_check[@]}"
else
    echo "skip  Windows firewall (requires Windows)"
fi
trap 'finish "$?"' EXIT

step "root fmt" "$repo_dir" cargo fmt --all --check
step "root clippy" "$repo_dir" cargo clippy --workspace --all-targets --locked --offline -- -D warnings
if [ "$tests" = 1 ]; then
    step "root tests" "$repo_dir" cargo test --workspace --locked --offline
fi

step "desktop fmt" "$desktop_dir/src-tauri" cargo fmt --check
step "desktop clippy" "$desktop_dir/src-tauri" cargo clippy --all-targets --locked --offline -- -D warnings
if [ "$tests" = 1 ]; then
    step "desktop tests" "$desktop_dir/src-tauri" cargo test --locked --offline
fi

step "front end types" "$desktop_dir" node node_modules/typescript/bin/tsc --noEmit
step "front end lint" "$desktop_dir" node node_modules/eslint/bin/eslint.js src tests '*.ts'
if [ "$tests" = 1 ]; then
    step "front end tests" "$desktop_dir" node node_modules/vitest/vitest.mjs run
    step "diagnostics tests" "$desktop_dir/scripts" "${python[@]}" -B test_diag_trace.py
fi
