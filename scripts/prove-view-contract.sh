#!/usr/bin/env bash
# Prove that a contract change breaks every GUI at compile time (spec 016 SC-004).
#
# Each case edits photon-api in place, then checks that every GUI crate fails with the
# expected error in its own source and with none in photon-api (an edit that breaks
# photon-api itself would prove nothing). The edited files are put back on exit.
#
#   view-method     a new required method on `TimelineView` (and on `Unsupported`, which
#                   lives in photon-api): every GUI must fail with E0046 (T043).
#   status-variant  a new `CallStatus` variant: every GUI must fail with E0004, because a
#                   GUI draws the status with an exhaustive match (T044).
#   row-part        a new required method on `RowParts`: every GUI must fail with E0046,
#                   because each draws timeline rows through it (spec 017 SC-002, T006).
#   user-action     a new `UserAction`: every GUI must fail with E0004, because each
#                   `Frontend::way_in` names every action (spec 017 SC-002, T006).
#
# Needs no git, so it also runs from the Nix store copy CI builds in.
#
# Usage: prove-view-contract.sh [case...]   (default: every case)
#        prove-view-contract.sh --part I/N  (the I-th of N shares of every case, so CI can
#                                            run the shares at once)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"

# The crates that implement `photon_api::Frontend`, each with its `cargo check` arguments
# (the client fake, as `just lint` and CI's compiled dependencies use).
GUI_CRATES=(photon-bevy photon-iced)
gui_args() {
    case "$1" in
        photon-bevy | photon-iced) echo "--features fake" ;;
    esac
}

DEFAULT_CASES=(view-method status-variant row-part user-action)
ALL_CASES=(view-method status-variant row-part user-action)
api_src=crates/photon-api/src

work="$(mktemp -d)"
saved=()
restore() {
    local file
    for file in "${saved[@]}"; do
        cp "$work/saved/$file" "$file"
    done
    saved=()
}
trap 'restore; rm -rf "$work"' EXIT

# Replace the one occurrence of $2 in file $1 with $3, keeping the original to put back. An
# edit that no longer matches the source exactly once is an error, not a silent pass.
edit_once() {
    local file="$1" old="$2" new="$3" text rest
    text="$(<"$file")"
    rest="${text#*"$old"}"
    if [[ "$rest" == "$text" || "$rest" == *"$old"* ]]; then
        echo "prove-view-contract: expected exactly one match in $file for: $old" >&2
        exit 2
    fi
    if [[ ! -e "$work/saved/$file" ]]; then
        mkdir -p "$(dirname "$work/saved/$file")"
        cp "$file" "$work/saved/$file"
        saved+=("$file")
    fi
    printf '%s\n' "${text/"$old"/"$new"}" >"$file"
}

apply_case() {
    case "$1" in
        view-method)
            edit_once "$api_src/frontend.rs" \
                $'    fn show_timeline(&mut self, timeline: &TimelineVm);\n}' \
                $'    fn show_timeline(&mut self, timeline: &TimelineVm);\n\n    fn prove_view_contract(&mut self);\n}'
            edit_once "$api_src/frontend.rs" \
                $'    fn show_timeline(&mut self, _: &TimelineVm) {}\n}' \
                $'    fn show_timeline(&mut self, _: &TimelineVm) {}\n\n    fn prove_view_contract(&mut self) {}\n}'
            ;;
        status-variant)
            edit_once "$api_src/calls.rs" \
                $'    Failed(CallFailure),\n    Leaving,\n}' \
                $'    Failed(CallFailure),\n    Leaving,\n    ProveViewContract,\n}'
            ;;
        row-part)
            edit_once "$api_src/parts.rs" \
                $'    fn row(&mut self, id: &str, kind: RowKind);\n' \
                $'    fn row(&mut self, id: &str, kind: RowKind);\n    fn prove_view_contract(&mut self);\n'
            ;;
        user-action)
            edit_once "$api_src/actions.rs" \
                $'    SignOut,\n    // Rooms.' \
                $'    SignOut,\n    ProveViewContract,\n    // Rooms.'
            ;;
        *)
            echo "prove-view-contract: unknown case '$1' (cases: ${ALL_CASES[*]})" >&2
            exit 2
            ;;
    esac
}

expected_code() {
    case "$1" in
        view-method) echo E0046 ;;
        status-variant | user-action) echo E0004 ;;
        row-part) echo E0046 ;;
    esac
}

check() {
    local crate="$1"
    # shellcheck disable=SC2046 # gui_args is a word list on purpose
    cargo check --locked --quiet --message-format short -p "$crate" $(gui_args "$crate") --lib
}

cases=("$@")
if [[ "${1:-}" == --part ]]; then
    if [[ $# -ne 2 || ! "$2" =~ ^([1-9][0-9]*)/([1-9][0-9]*)$ ]] ||
        ((BASH_REMATCH[1] > BASH_REMATCH[2] || BASH_REMATCH[2] > ${#DEFAULT_CASES[@]})); then
        echo "prove-view-contract: --part needs I/N, with I <= N <= ${#DEFAULT_CASES[@]}" >&2
        exit 2
    fi
    part="${BASH_REMATCH[1]}" parts="${BASH_REMATCH[2]}"
    cases=()
    for ((i = part - 1; i < ${#DEFAULT_CASES[@]}; i += parts)); do
        cases+=("${DEFAULT_CASES[i]}")
    done
fi
[[ ${#cases[@]} -eq 0 ]] && cases=("${DEFAULT_CASES[@]}")

# Positive control: before any edit, every GUI compiles. Without it a tree that was already
# broken would read as proof.
for crate in "${GUI_CRATES[@]}"; do
    if ! check "$crate" >"$work/control-$crate" 2>&1; then
        cat "$work/control-$crate" >&2
        echo "prove-view-contract: $crate does not compile before any edit" >&2
        exit 1
    fi
done

failed=0
for name in "${cases[@]}"; do
    apply_case "$name"
    code="$(expected_code "$name")"
    for crate in "${GUI_CRATES[@]}"; do
        log="$work/$name-$crate"
        if check "$crate" >"$log" 2>&1; then
            echo "FAIL $name: $crate still compiles, so it does not depend on this part of the contract" >&2
            failed=1
        elif grep -q "^crates/photon-api/.*error" "$log"; then
            cat "$log" >&2
            echo "FAIL $name: the edit breaks photon-api itself, so it proves nothing" >&2
            failed=1
        elif grep -q "^crates/$crate/.*error\[$code\]" "$log"; then
            echo "ok   $name: $crate fails with $code"
        else
            cat "$log" >&2
            echo "FAIL $name: $crate fails, but not with $code in its own source" >&2
            failed=1
        fi
    done
    restore
done

exit "$failed"
