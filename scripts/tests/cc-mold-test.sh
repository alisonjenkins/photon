#!/usr/bin/env bash
# rustc names lld on the linker command line itself, so a change of flags or of their order
# can bring lld back with nothing failing. Link a program the way cargo does and read which
# linker signed it.
set -euo pipefail

root=$(cd "$(dirname "$0")/../.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo 'fn main() {}' > "$work/main.rs"
rustc -C linker="$root/scripts/cc-mold.sh" -o "$work/main" "$work/main.rs"
"$work/main"

signed=$(readelf --string-dump=.comment "$work/main")
if ! grep -q 'mold ' <<<"$signed"; then
    echo "cc-mold-test: not linked by mold:" >&2
    echo "$signed" >&2
    exit 1
fi
echo "cc-mold-test: ok"
