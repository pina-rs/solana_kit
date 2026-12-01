#!/usr/bin/env bash
# Pair the bumped workspace version with the pinned upstream reference, then
# render the compatibility tables. Release preparation runs this after the
# version bump so the published ledger never lags the crate manifest.
set -euo pipefail

directory="$(mktemp -d)"
trap 'rm -rf "$directory"' EXIT

rustc +1.99.1 --edition=2024 -D warnings tools/check_upstream.rs -o "$directory/check-upstream"
"$directory/check-upstream" record "$(date -u +%F)"
mdt update
"$directory/check-upstream"
mdt check
