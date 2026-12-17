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
    "elementium-client|$core|")" "elementium-client depends on photon-core"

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

echo
if [[ $failures -ne 0 ]]; then
    echo "$failures case(s) failed"
    exit 1
fi
echo "all cases passed"
