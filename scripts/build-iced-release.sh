#!/usr/bin/env bash
# Build a release photon-iced from origin/main for the dogfood check (spec 017 T058).
#
# It checks out origin/main in a throwaway worktree, builds the native bin there through
# build-slot.sh (whose pooled target dirs can be emptied at any time), copies the binary
# out to a lasting path named after the commit, and removes the worktree. It never touches
# the main checkout's working tree.
#
# Usage: build-iced-release.sh [<ref>]   (default origin/main, fetched first; a ref such as
#        HEAD resolves in the main checkout, so pass a commit id to build a worktree's)
# Env:   PHOTON_DOGFOOD_DIR where the binary goes (default ~/.local/share/photon-dogfood)
# Prints the binary's path and the commit on the last two lines.
set -euo pipefail

ref=${1:-origin/main}
here=$(cd "$(dirname "$0")" && pwd)
common=$(git -C "$here" rev-parse --path-format=absolute --git-common-dir)
repo=$(dirname "$common")
out_dir=${PHOTON_DOGFOOD_DIR:-$HOME/.local/share/photon-dogfood}

if [ "$ref" = origin/main ]; then
  git -C "$repo" fetch --quiet origin main
fi
sha=$(git -C "$repo" rev-parse --verify "$ref^{commit}")
short=${sha:0:9}
out="$out_dir/photon-iced-$short"

if [ -x "$out" ]; then
  echo "already built: $out"
  echo "$out"
  echo "$sha"
  exit 0
fi

tree="$repo/.claude/worktrees/iced-release-$short"
git -C "$repo" worktree add --quiet --detach "$tree" "$sha"
cleanup() { git -C "$repo" worktree remove --force "$tree"; }
trap cleanup EXIT

log="$out_dir/build-$short.log"
mkdir -p "$out_dir"
cd "$tree"
# build-slot.sh exports the slot's CARGO_TARGET_DIR to the command, so the copy has to run
# inside it, before another build can empty the slot.
# shellcheck disable=SC2016 # expanded by the inner bash
if ! OUT="$out" nix develop -c scripts/build-slot.sh "$log" bash -c '
    cargo build --profile dist --locked -p photon-iced --features bin --bin photon-iced &&
    install -m 0755 "$CARGO_TARGET_DIR/dist/photon-iced" "$OUT.part" &&
    scripts/add-runtime-rpath.sh "$OUT.part" &&
    mv "$OUT.part" "$OUT"'; then
  echo "build failed at $sha; the last lines of $log:" >&2
  tail -n 20 "$log" >&2
  exit 1
fi

echo "$out"
echo "$sha"
