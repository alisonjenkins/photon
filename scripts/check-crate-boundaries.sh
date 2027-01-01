#!/usr/bin/env bash
# Fail if the workspace crosses a crate boundary constitution VI draws.
#
#  - Only photon-bevy may depend on bevy (or any bevy_* crate).
#  - photon-bevy must not depend on matrix-sdk (or matrix-sdk-*) directly; the SDK is
#    reached through photon-client.
#  - photon-api and photon-core (spec 016) name no GUI toolkit: no bevy, winit, iced or wgpu.
#  - photon-native, the native call back-end every binary wires the same way (R17, T065),
#    names no GUI toolkit either: no bevy, winit, iced or wgpu.
#  - photon-web, its browser counterpart (spec 017, T075), names no GUI toolkit either: no
#    bevy, winit, iced or wgpu.
#  - photon-headless, the bin that measures the core with no renderer (R18), names no GUI
#    toolkit either: no bevy, winit, iced or wgpu.
#  - Only GUI binaries, photon-headless, photon-native, photon-weak-network and photon-web
#    (gui_crates below) may depend on photon-core; a GUI otherwise reaches the core through
#    photon-api's traits.
#  - photon-core may depend on photon-matrixrtc and photon-platform, but not on the
#    concrete call back-ends photon-webrtc, photon-media or photon-codec: each
#    binary's wiring point injects those through the photon-platform traits (R17).
#  - photon-decoder, whose child process decodes other people's media (spec 010), depends on
#    no Photon crate but photon-codec, photon-platform and photon-types.
#  - Nothing enables photon-codec's `in-process-decode` outside [dev-dependencies]: it decodes
#    other people's media in the process that holds the account.
#  - Only photon-core enables photon-api's `implementor` feature, directly or by forwarding
#    it from a feature of its own: it is what lets a crate implement the sealed PhotonCore.
#  - The source ratchet (spec 017, FR-002): in photon-bevy and photon-iced, only the wiring
#    files directly under src/ (wiring_files below) may name photon_core or the client port
#    (ClientPort, ClientPortError, client_port). Every other file that does must be listed in
#    scripts/core-imports.allow, and a listed file that no longer does fails too, so the list
#    only shrinks. Doc comments count: they name the same things. Test code (tests/) is not
#    scanned. The Bevy-side ClientHandle is not matched; it goes when its callers do.
#
# Reads `cargo metadata --no-deps`, so it sees every dependency table (normal, dev, build
# and target-specific). Pass a manifest path to check another workspace.
#
# Usage: check-crate-boundaries.sh [path/to/Cargo.toml]
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
manifest="${1:-$root/Cargo.toml}"
root_dir="$(cd "$(dirname "$manifest")" && pwd)"

metadata="$(cargo metadata --format-version 1 --no-deps --manifest-path "$manifest")"

# The crates that may name photon-core: each GUI binary and the headless bin is a wiring
# point, and photon-native is the back-end the wiring points share.
gui_crates='["photon-bevy", "photon-iced", "photon-headless", "photon-native", "photon-weak-network", "photon-web"]'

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
                ($pkg.name | IN("photon-api", "photon-core", "photon-native", "photon-web", "photon-headless"))
                and (.name | test("^(bevy|iced|wgpu)(_|-|$)|^winit(-|$)"))
              )
            | "\($pkg.name) depends on \(.name) (\(.kind // "normal")); photon-api, photon-core, photon-native, photon-web and photon-headless name no GUI toolkit"
          ),
          (
            $pkg.dependencies[]
            | select(
                $pkg.name == "photon-core"
                and (.name | IN("photon-webrtc", "photon-media", "photon-codec"))
              )
            | "\($pkg.name) depends on \(.name) (\(.kind // "normal")); the core takes call back-ends through photon-platform traits"
          ),
          (
            $pkg.dependencies[]
            | select(
                $pkg.name == "photon-decoder"
                and (.name | test("^(photon-|matrix-sdk)"))
                and (.name | IN("photon-codec", "photon-platform", "photon-types") | not)
              )
            | "\($pkg.name) depends on \(.name) (\(.kind // "normal")); the decoder child reaches only photon-codec, photon-platform and photon-types"
          ),
          (
            $pkg.dependencies[]
            | select(.name == "photon-codec" and (.features | index("in-process-decode")) and .kind != "dev")
            | "\($pkg.name) enables photon-codec/in-process-decode (\(.kind // "normal")); only tests may decode in process"
          ),
          (
            ($pkg.features | to_entries[]) as $feature
            | $feature.value[]
            | select(test("^photon-codec\\??/in-process-decode$") or ($pkg.name == "photon-codec" and . == "in-process-decode"))
            | "\($pkg.name) enables photon-codec/in-process-decode through feature `\($feature.key)`; only tests may decode in process"
          ),
          (
            $pkg.dependencies[]
            | select(.name == "photon-core" and ($pkg.name | IN($gui[]) | not) and $pkg.name != "photon-core")
            | "\($pkg.name) depends on photon-core; only GUI binaries, photon-headless, photon-native, photon-weak-network and photon-web (\($gui | join(", "))) may"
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

# The source ratchet. Paths are relative to the workspace root, as scripts/core-imports.allow
# lists them. A missing allowlist is an empty one.
ratchet_crates=(photon-bevy photon-iced)
wiring_files='main.rs assembly.rs platform.rs launch.rs test_account.rs runtime.rs web.rs'
names_core='photon_core|\bclient_port\b|\bClientPort(Error)?\b'
allowlist="$root_dir/scripts/core-imports.allow"
listed=""
if [[ -f "$allowlist" ]]; then
    listed="$(sed -e 's/#.*//' -e 's/[[:space:]]*$//' -e '/^$/d' "$allowlist" | sort -u)"
fi

naming=""
for crate_name in "${ratchet_crates[@]}"; do
    crate_dir="$(jq -r --arg name "$crate_name" \
        '.packages[] | select(.name == $name) | .manifest_path | sub("/Cargo.toml$"; "")' <<<"$metadata")"
    [[ -n "$crate_dir" && -d "$crate_dir/src" ]] || continue
    while IFS= read -r file; do
        rel="${file#"$root_dir"/}"
        base="${file#"$crate_dir/src/"}"
        [[ " $wiring_files " == *" $base "* ]] && continue
        naming+="$rel"$'\n'
    done < <(grep -rlE --include='*.rs' "$names_core" "$crate_dir/src" | sort || true)
done
naming="$(sort -u <<<"$naming" | sed '/^$/d')"

ratchet="$(
    {
        comm -23 <(echo "$naming") <(echo "$listed") | sed '/^$/d' | while IFS= read -r f; do
            echo "$f names photon_core or the client port; reach it through photon-api, or move the code to a wiring file"
        done
        comm -13 <(echo "$naming") <(echo "$listed") | sed '/^$/d' | while IFS= read -r f; do
            echo "$f is listed in scripts/core-imports.allow but no longer names photon_core or the client port; remove it from the list"
        done
    }
)"
if [[ -n "$ratchet" ]]; then
    violations="${violations:+$violations$'\n'}$ratchet"
fi

if [[ -n "$violations" ]]; then
    while IFS= read -r line; do
        echo "check-crate-boundaries: $line" >&2
    done <<<"$violations"
    echo "check-crate-boundaries: see the rules at the top of scripts/check-crate-boundaries.sh" >&2
    exit 1
fi

echo "check-crate-boundaries: bevy stays in photon-bevy, matrix-sdk behind photon-client, the core sealed to photon-core" >&2
