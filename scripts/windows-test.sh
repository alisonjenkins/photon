#!/usr/bin/env bash
# Does Photon work on Windows? Builds it here, runs it in the Windows test machine, and
# exits 0 only when every check passed there. The results folder keeps the logs and pictures.
#
# Usage: nix develop .#windows -c scripts/windows-test.sh <results-dir>
#
# The test machine must exist: see scripts/windows-vm/windows-vm.sh, which also needs qemu.
# Env: see scripts/windows-build.sh, scripts/build-slot.sh and scripts/windows-vm/windows-vm.sh
#      WINDOWS_TEST_TMP  where the programs are gathered (about 1 GB; default: the results dir)
set -euo pipefail

[ $# -eq 1 ] || { echo "usage: $0 <results-dir>" >&2; exit 2; }
mkdir -p "$1"
results=$(cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)

payload=$(mktemp -d "${WINDOWS_TEST_TMP:-$results}/payload.XXXXXX")
trap 'rm -rf -- "$payload"' EXIT

if ! "$here/build-slot.sh" "$results/build.log" "$here/windows-payload.sh" "$payload"; then
  echo "windows-test: the build failed, log=$results/build.log" >&2
  exit 1
fi
"$here/windows-vm/windows-vm.sh" run "$payload" "$results"
