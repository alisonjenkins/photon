#!/usr/bin/env bash
# Tests for scripts/check-crate-boundaries.sh: builds a throwaway workspace per case and
# checks the script's verdict and the message that names the cause.
#
# Usage: scripts/tests/check-crate-boundaries-test.sh
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
script="$here/../check-crate-boundaries.sh"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

failures=0

# crate <dir> <name> [<dependency lines>] [<[features] lines>]
crate() {
    local dir="$1" name="$2" deps="${3:-}" features="${4:-}"
    mkdir -p "$dir/src"
    : >"$dir/src/lib.rs"
    {
        printf '[package]\nname = "%s"\nversion = "0.1.0"\nedition = "2024"\n' "$name"
        if [[ -n "$features" ]]; then printf '[features]\n%s\n' "$features"; fi
        printf '[dependencies]\n%s\n' "$deps"
    } >"$dir/Cargo.toml"
}

# workspace <case> <crate>... : each crate is "name|deps|features"; deps and features use \n.
workspace() {
    local case_dir="$work/$1"
    shift
    mkdir -p "$case_dir"
    local members=()
    local spec name deps features
    for spec in "$@"; do
        IFS='|' read -r name deps features <<<"$spec"
        crate "$case_dir/crates/$name" "$name" "$(printf '%b' "$deps")" "$(printf '%b' "$features")"
        members+=("\"crates/$name\"")
    done
    printf '[workspace]\nresolver = "2"\nmembers = [%s]\n' "$(IFS=,; echo "${members[*]}")" >"$case_dir/Cargo.toml"
    echo "$case_dir/Cargo.toml"
}

# expect <name> <pass|fail> <manifest> [<text the output must contain>]
expect() {
    local name="$1" verdict="$2" manifest="$3" needle="${4:-}" out status=0
    out="$("$script" "$manifest" 2>&1)" || status=$?
    if [[ "$verdict" == pass && $status -ne 0 ]] || [[ "$verdict" == fail && $status -eq 0 ]]; then
        echo "FAIL $name: expected $verdict, exit status was $status"
        echo "$out" | sed 's/^/    /'
        failures=$((failures + 1))
    elif [[ -n "$needle" && "$out" != *"$needle"* ]]; then
        echo "FAIL $name: output lacks '$needle'"
        echo "$out" | sed 's/^/    /'
        failures=$((failures + 1))
    else
        echo "ok   $name"
    fi
}

# src_file <manifest> <crate> <path under src/> <content> : add a source file to a fixture crate.
src_file() {
    local dir
    dir="$(dirname "$1")/crates/$2/src/$(dirname "$3")"
    mkdir -p "$dir"
    printf '%s\n' "$4" >"$dir/$(basename "$3")"
}

# allow <manifest> <path>... : write the fixture's scripts/core-imports.allow.
allow() {
    local file
    file="$(dirname "$1")/scripts/core-imports.allow"
    mkdir -p "$(dirname "$file")"
    shift
    { echo "# fixture allowlist"; printf '%s\n' "$@"; } >"$file"
}

api='photon-api = { path = "../photon-api" }'
core='photon-core = { path = "../photon-core" }'
core_with_seal='photon-api = { path = "../photon-api", features = ["implementor"] }'

expect "clean workspace" pass "$(workspace clean \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    "photon-bevy|$api\n$core|" \
    'other-crate||')"

expect "bevy in photon-api" fail "$(workspace bevy-api \
    'photon-api|bevy = "0.20"|')" "photon-api depends on bevy"

expect "wgpu in photon-core" fail "$(workspace wgpu-core \
    'photon-api||' \
    "photon-core|$core_with_seal\nwgpu = \"30\"|")" "photon-core depends on wgpu"

expect "winit in photon-api" fail "$(workspace winit-api \
    'photon-api|winit = "0.30"|')" "photon-api depends on winit"

expect "iced in photon-api" fail "$(workspace iced-api \
    'photon-api|iced = "0.14"|')" "photon-api depends on iced"

expect "library depends on photon-core" fail "$(workspace lib-core \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    "photon-client|$core|")" "photon-client depends on photon-core"

expect "GUI enables implementor" fail "$(workspace gui-seal \
    'photon-api||' \
    'photon-bevy|photon-api = { path = "../photon-api", features = ["implementor"] }|')" \
    "photon-bevy enables photon-api/implementor"

expect "GUI forwards implementor through a feature" fail "$(workspace gui-forward \
    'photon-api||' \
    "photon-bevy|$api|sneaky = [\"photon-api/implementor\"]")" \
    "photon-bevy enables photon-api/implementor"

expect "headless names photon-core and photon-native" pass "$(workspace headless-clean \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    'photon-native||' \
    "photon-headless|$core\nphoton-native = { path = \"../photon-native\" }|")"

expect "bevy in photon-headless" fail "$(workspace headless-bevy \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    'photon-headless|bevy = "0.20"|')" "photon-headless depends on bevy"

expect "iced in photon-headless" fail "$(workspace headless-iced \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    'photon-headless|iced = "0.14"|')" "photon-headless depends on iced"

expect "photon-web names photon-core" pass "$(workspace web-clean \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    "photon-web|$core|")"

expect "iced in photon-web" fail "$(workspace web-iced \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    'photon-web|iced = "0.14"|')" "photon-web depends on iced"

expect "wgpu in photon-web" fail "$(workspace web-wgpu \
    'photon-api||' \
    "photon-core|$core_with_seal|" \
    'photon-web|wgpu = "27"|')" "photon-web depends on wgpu"

# The source ratchet (spec 017, FR-002): GUI files outside the wiring files name neither
# photon_core nor the client port, except the files scripts/core-imports.allow lists.
gui_ws() { workspace "$1" 'photon-api||' "photon-core|$core_with_seal|" \
    "photon-bevy|$api\n$core|" "photon-iced|$api\n$core|"; }

m="$(gui_ws ratchet-wiring)"
for f in main assembly platform launch test_account runtime; do
    src_file "$m" photon-iced "$f.rs" 'use photon_core::Core;'
    src_file "$m" photon-bevy "$f.rs" 'use photon_core::client_port::RealPort;'
done
expect "wiring files may name the core and the port" pass "$m"

m="$(gui_ws ratchet-core-bevy)"
src_file "$m" photon-bevy ui/rail.rs 'use photon_core::rail::Rail;'
expect "bevy file names photon_core, unlisted" fail "$m" "photon-bevy/src/ui/rail.rs names photon_core"

m="$(gui_ws ratchet-core-iced)"
src_file "$m" photon-iced timeline.rs 'fn f() -> photon_core::Core { todo!() }'
expect "iced file names photon_core, unlisted" fail "$m" "photon-iced/src/timeline.rs names photon_core"

m="$(gui_ws ratchet-port)"
src_file "$m" photon-iced shell.rs 'use crate::client_port::ClientPortError;'
expect "iced file names the client port, unlisted" fail "$m" "photon-iced/src/shell.rs names"

m="$(gui_ws ratchet-port-trait)"
src_file "$m" photon-bevy ui/x.rs 'fn f(_: &dyn ClientPort) {}'
expect "file names the ClientPort trait, unlisted" fail "$m" "photon-bevy/src/ui/x.rs names"

m="$(gui_ws ratchet-nested-wiring-name)"
src_file "$m" photon-bevy ui/main.rs 'use photon_core::Core;'
expect "wiring names count only at the crate's src root" fail "$m" "photon-bevy/src/ui/main.rs names"

m="$(gui_ws ratchet-listed)"
src_file "$m" photon-bevy ui/rail.rs 'use photon_core::rail::Rail;'
allow "$m" crates/photon-bevy/src/ui/rail.rs
expect "listed file naming photon_core passes" pass "$m"

m="$(gui_ws ratchet-stale)"
src_file "$m" photon-bevy ui/rail.rs 'use photon_api::Rail;'
allow "$m" crates/photon-bevy/src/ui/rail.rs
expect "listed file that no longer names the core fails" fail "$m" "crates/photon-bevy/src/ui/rail.rs is listed in scripts/core-imports.allow"

m="$(gui_ws ratchet-gone)"
allow "$m" crates/photon-bevy/src/ui/gone.rs
expect "listed file that no longer exists fails" fail "$m" "crates/photon-bevy/src/ui/gone.rs is listed in scripts/core-imports.allow"

m="$(gui_ws ratchet-word)"
src_file "$m" photon-iced shell.rs 'struct WebClientPortable; // my_client_port_x'
expect "similar identifiers are not the client port" pass "$m"

m="$(gui_ws ratchet-other-crate)"
mkdir -p "$(dirname "$m")/crates/photon-api/src"
echo 'use photon_core::Core;' >"$(dirname "$m")/crates/photon-api/src/x.rs"
expect "non-GUI crates are outside the ratchet" pass "$m"

m="$(workspace decoder-reaches-client 'photon-client||' 'photon-decoder|photon-client = { path = "../photon-client" }|')"
expect "the decoder child may not reach the client" fail "$m" "photon-decoder depends on photon-client"

m="$(workspace decoder-reaches-codec 'photon-codec||' 'photon-decoder|photon-codec = { path = "../photon-codec" }|')"
expect "the decoder child reaches the codecs" pass "$m"

# photon-codec as the fixtures need it: with the feature that decodes in process.
codec='photon-codec||in-process-decode = []'
in_process='photon-codec = { path = "../photon-codec", features = ["in-process-decode"] }'

m="$(workspace in-process-normal "$codec" "photon-webrtc|$in_process|")"
expect "decoding in process outside tests" fail "$m" "photon-webrtc enables photon-codec/in-process-decode"

m="$(workspace in-process-forward "$codec" \
    'photon-webrtc|photon-codec = { path = "../photon-codec" }|sneaky = ["photon-codec/in-process-decode"]')"
expect "decoding in process through a feature" fail "$m" "through feature \`sneaky\`"

m="$(workspace in-process-default 'photon-codec||in-process-decode = []\ndefault = ["in-process-decode"]')"
expect "decoding in process by default" fail "$m" "through feature \`default\`"

m="$(workspace in-process-tests "$codec" 'photon-webrtc||')"
printf '\n[dev-dependencies]\n%s\n' "$in_process" >>"$(dirname "$m")/crates/photon-webrtc/Cargo.toml"
expect "tests may decode in process" pass "$m"

echo
if [[ $failures -ne 0 ]]; then
    echo "$failures case(s) failed"
    exit 1
fi
echo "all cases passed"
