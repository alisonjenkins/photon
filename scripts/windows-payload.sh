#!/usr/bin/env bash
# Build everything the Windows test machine runs, and lay it out the way the job wants it:
# scripts/windows-vm/photon/job.ps1 for scripts/windows-test.sh, or, with `call`,
# scripts/windows-vm/call/job.ps1 for scripts/windows-call-test.sh.
#
# Usage: nix develop .#windows -c scripts/windows-payload.sh <empty-or-missing-dir> [call]
# Env: see scripts/windows-build.sh
#      WINDOWS_TESTS  the photon-iced test programs to take along, by name. There are about
#                     200 of 100 MB each, so CI runs them all and this takes those that
#                     touch the platform (default: "platform decoder_child action_coverage")
set -euo pipefail

die() { echo "windows-payload: $*" >&2; exit 2; }

case "${2-} $#" in
  " 1" | "call 2") ;;
  *) die "usage: $0 <payload-dir> [call]" ;;
esac
payload=$1
here=$(cd "$(dirname "$0")" && pwd)
if [ -e "$payload" ] && [ -n "$(ls -A "$payload")" ]; then die "not empty: $payload"; fi
command -v jq >/dev/null || die "missing tool: jq"
mkdir -p "$payload"

# Prints "<kind> <path>" for each program a build made; kind is "test" or "bin".
programs() {
  "$here/windows-build.sh" "$@" --message-format=json-render-diagnostics |
    jq -r 'select(.reason == "compiler-artifact" and .executable != null)
      | (if .profile.test then "test" else "bin" end) + " " + .executable'
}

copy() {
  local kind=$1 to=$2 list=$3 found=0 path
  while read -r found_kind path; do
    [ "$found_kind" = "$kind" ] || continue
    if [ "$kind" = test ]; then
      # Cargo ends the name with a hash, which changes from build to build.
      cp "$path" "$to/$(basename "$path" | sed -E 's/-[0-9a-f]{16}\.exe$/.exe/')"
    else
      cp "$path" "$to/"
    fi
    found=$((found + 1))
  done <<<"$list"
  [ "$found" -gt 0 ] || die "the build made no $kind program for $to"
}

decoder=$(programs build -p photon-decoder --bin photon-decoder)
copy bin "$payload" "$decoder"

if [ "${2-}" = call ]; then
  copy bin "$payload" "$(programs build -p photon-headless --features test-control --bin photon-headless)"
  copy bin "$payload" "$(programs build -p photon-iced --features bin --bin photon-iced)"
  cp "$here/../test-env/tone-440.wav" "$here/windows-vm/call/"{job.ps1,app.ps1,desk.cs,relay.cs} "$payload/"
  exit 0
fi

mkdir -p "$payload/tests" "$payload/shipped"
copy bin "$payload/shipped" "$decoder"

# Both builds of the app have the same file name, so each is copied before the next one.
read -ra names <<<"${WINDOWS_TESTS:-platform decoder_child action_coverage}"
tests=()
for name in "${names[@]}"; do tests+=(--test "$name"); done
fake=$(programs test --no-run -p photon-iced --features bin,fake --bin photon-iced "${tests[@]}")
copy bin "$payload" "$fake"
copy test "$payload/tests" "$fake"
# A sign-in is kept in the Windows Credential Manager, which only a real Windows has.
copy test "$payload/tests" "$(programs test --no-run -p photon-keyring)"
# Listing and capturing a screen or a window needs a real desktop too.
copy test "$payload/tests" "$(programs test --no-run -p photon-screen --test windows_capture --test windows_audio)"
# So does hearing what the speakers play.
copy test "$payload/tests" "$(programs test --no-run -p photon-media --test windows_computer_sound)"
shipped=$(programs build -p photon-iced --features bin --bin photon-iced)
copy bin "$payload/shipped" "$shipped"

cp "$here/windows-vm/photon/job.ps1" "$payload/"
