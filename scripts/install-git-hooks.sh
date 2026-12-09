#!/bin/sh
set -eu

repo=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
git -C "$repo" config --local core.hooksPath .githooks
printf 'Installed NosBlox Git hooks from .githooks.\n'
