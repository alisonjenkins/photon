#!/usr/bin/env bash
# Fail if a `*View` or `*Parts` trait or `FrameSink` in photon-api (or any GUI crate that defines view
# traits) gives a method a default body. Only `const SUPPORTED` may be defaulted: a default
# would let a GUI skip a feature without saying so (spec 016 R5, FR-009).
#
# The checker is photon-api's `check_view_traits` example, which reads the source with `syn`.
#
# Usage: check-view-traits.sh [path...]   (default: crates/photon-api/src)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

if [[ $# -eq 0 ]]; then
    set -- crates/photon-api/src
fi

exec cargo run --quiet -p photon-api --example check_view_traits -- "$@"
