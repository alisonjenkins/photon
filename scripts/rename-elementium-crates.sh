#!/usr/bin/env bash
# Renames the workspace's elementium-* crates to photon-* (the product is Photon now).
#
# Moves each crate directory and rewrites every reference to it: package names, paths,
# `elementium_x::` Rust paths, docs and specs. elementium-web becomes photon-browser,
# because photon-web already exists. vendor/ and recorded measurement logs are left as
# they are.
#
# It is idempotent, so a branch that conflicts with the rename can take main's side,
# run this again, and commit what it changes:
#   scripts/rename-elementium-crates.sh && cargo metadata --format-version 1 >/dev/null
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# old suffix -> new crate name, in no particular order: no suffix is a prefix of another's
# full name once the trailing guard below is applied.
renames=(
    "client:photon-client"
    "codec:photon-codec"
    "e2ee:photon-e2ee"
    "keyring:photon-keyring"
    "matrixrtc:photon-matrixrtc"
    "media:photon-media"
    "network:photon-network"
    "observability-test:photon-observability-test"
    "platform:photon-platform"
    "screen:photon-screen"
    "types:photon-types"
    "web:photon-browser"
    "webrtc:photon-webrtc"
)

for pair in "${renames[@]}"; do
    old="crates/elementium-${pair%%:*}"
    new="crates/${pair#*:}"
    if [ -d "$old" ]; then
        if [ -e "$new" ]; then
            echo "rename-elementium-crates: $new already exists next to $old" >&2
            exit 1
        fi
        git mv "$old" "$new"
    fi
done

perl_expr=""
for pair in "${renames[@]}"; do
    suffix="${pair%%:*}"
    new="${pair#*:}"
    under_suffix="${suffix//-/_}"
    under_new="${new//-/_}"
    # A crate name ends where a word does and no further `-word` follows, so
    # `elementium-web` matches but `elementium-web-fonts` and `elementium-webrtc` do not.
    perl_expr+="s/\\belementium-${suffix}(?![-\\w])/${new}/g;"
    perl_expr+="s/\\belementium_${under_suffix}(?!\\w)/${under_new}/g;"
done

git ls-files -z -- . ':!:vendor/**' ':!:specs/**/measurements/**' ':!:scripts/rename-elementium-crates.sh' \
    | xargs -0 grep -lIZ -e 'elementium[-_]' -- 2>/dev/null \
    | xargs -0 -r perl -pi -e "$perl_expr"
