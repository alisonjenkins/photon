#!/usr/bin/env bash
# Fail if the workspace crosses a crate boundary constitution VI draws.
#
#  - Only photon-bevy may depend on bevy (or any bevy_* crate).
#  - photon-bevy must not depend on matrix-sdk (or matrix-sdk-*) directly; the SDK is
#    reached through elementium-client.
#  - photon-api and photon-core (spec 016) name no GUI toolkit: no bevy, winit, iced or wgpu.
#  - photon-native, the native call back-end every binary wires the same way (R17, T065),
#    names no GUI toolkit either: no bevy, winit, iced or wgpu.
#  - photon-headless, the bin that measures the core with no renderer (R18), names no GUI
#    toolkit either: no bevy, winit, iced or wgpu.
#  - Only GUI binaries, photon-headless and photon-native (gui_crates below) may depend on
#    photon-core; a GUI otherwise reaches the core through photon-api's traits.
#  - photon-core may depend on elementium-matrixrtc and elementium-platform, but not on the
#    concrete call back-ends elementium-webrtc, elementium-media or elementium-codec: each
#    binary's wiring point injects those through the elementium-platform traits (R17).
#  - Only photon-core enables photon-api's `implementor` feature, directly or by forwarding
#    it from a feature of its own: it is what lets a crate implement the sealed PhotonCore.
#
# Reads `cargo metadata --no-deps`, so it sees every dependency table (normal, dev, build
# and target-specific). Pass a manifest path to check another workspace.
#
# Usage: check-crate-boundaries.sh [path/to/Cargo.toml]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
manifest="${1:-$root/Cargo.toml}"

metadata="$(cargo metadata --format-version 1 --no-deps --manifest-path "$manifest")"

# The crates that may name photon-core: each GUI binary and the headless bin is a wiring
# point, and photon-native is the back-end the wiring points share.
gui_crates='["photon-bevy", "photon-iced", "photon-headless", "photon-native"]'

violations="$(
    jq -r --argjson gui "$gui_crates" '
        .packages[] as $pkg
        | (
            $pkg.dependencies[]
            | select(
                (.name | test("^bevy(_|$)") and ($pkg.name != "photon-bevy"))
                or (.name | test("^matrix-sdk(-|$)") and ($pkg.name == "photon-bevy"))
              )
            | "\($pkg.name) depends on \(.name) (\(.kind // "normal"))"
          ),
          (
            $pkg.dependencies[]
            | select(
                ($pkg.name | IN("photon-api", "photon-core", "photon-native", "photon-headless"))
                and (.name | test("^(bevy|iced|wgpu)(_|-|$)|^winit(-|$)"))
              )
            | "\($pkg.name) depends on \(.name) (\(.kind // "normal")); photon-api, photon-core, photon-native and photon-headless name no GUI toolkit"
          ),
          (
            $pkg.dependencies[]
            | select(
                $pkg.name == "photon-core"
                and (.name | IN("elementium-webrtc", "elementium-media", "elementium-codec"))
              )
            | "\($pkg.name) depends on \(.name) (\(.kind // "normal")); the core takes call back-ends through elementium-platform traits"
          ),
          (
            $pkg.dependencies[]
            | select(.name == "photon-core" and ($pkg.name | IN($gui[]) | not) and $pkg.name != "photon-core")
            | "\($pkg.name) depends on photon-core; only GUI binaries, photon-headless and photon-native (\($gui | join(", "))) may"
          ),
          (
            $pkg.dependencies[]
            | select(.name == "photon-api" and (.features | index("implementor")) and $pkg.name != "photon-core")
            | "\($pkg.name) enables photon-api/implementor; only photon-core may"
          ),
          (
            ($pkg.features | to_entries[]) as $feature
            | $feature.value[]
            | select(test("^photon-api\\??/implementor$") and $pkg.name != "photon-core")
            | "\($pkg.name) enables photon-api/implementor through feature `\($feature.key)`; only photon-core may"
          )
    ' <<<"$metadata" | sort -u
)"

if [[ -n "$violations" ]]; then
    while IFS= read -r line; do
        echo "check-crate-boundaries: $line" >&2
    done <<<"$violations"
    echo "check-crate-boundaries: see the rules at the top of scripts/check-crate-boundaries.sh" >&2
    exit 1
fi

echo "check-crate-boundaries: bevy stays in photon-bevy, matrix-sdk behind elementium-client, the core sealed to photon-core" >&2
