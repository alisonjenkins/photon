#!/usr/bin/env bash
# Keeps the desktop client (photon-iced) running on the latest main, so every PR the merge
# queue lands reaches the running app without anyone restarting it by hand (spec 017, T080).
#
# Builds photon-iced in FOLLOW_WORKTREE, runs it, and fetches main every FOLLOW_INTERVAL
# seconds. When main moves, the worktree is checked out (detached) at the new main and:
#   - nothing the iced app is built from changed (docs, specs, CI, the Bevy and browser
#     crates): nothing else happens;
#   - anything else: the new app is built while the old one keeps running, then takes its
#     place. A build that fails leaves the old app running until main moves again. While the
#     app is in a call (it is recording from a microphone), the swap waits, checking again
#     every FOLLOW_INTERVAL, so a merge never drops a call.
# A worktree with uncommitted changes to tracked files is left alone until it is clean.
# An app that crashed is started again; one that was closed stays closed until the next update.
#
# Each change prints one line to stdout, and a desktop notification when notify-send exists:
#   event=update mode=none|restart|build-failed from=<sha> to=<sha> reason=<why>
#
# Usage, inside `nix develop` (`just dev-hot-follow`):
#   dev-hot-follow.sh                     build and start the app, and follow main
#   dev-hot-follow.sh --classify FROM TO  print how FROM..TO would be applied, and exit
#
#   FOLLOW_WORKTREE        worktree to build in (default: the repository this script is in)
#   FOLLOW_REMOTE          remote to fetch (default: origin)
#   FOLLOW_BRANCH          branch to follow (default: main)
#   FOLLOW_INTERVAL        seconds between fetches (default: 60)
#   FOLLOW_LOG             file the build and the app write to
#                          (default: <worktree>/target/dev-hot-follow.log)
#   FOLLOW_JOBS            cargo jobs for the builds (default: 2)
#   FOLLOW_OTLP_ENDPOINT   OTLP endpoint for the app (default: http://127.0.0.1:4318)
#   FOLLOW_WAIT_FOR_CALL   1 to hold restarts while the app is in a call (default: 1)
#   FOLLOW_PAUSE_FILE      while this file exists, each round only logs event=paused: no fetch,
#                          checkout or restart (default: $XDG_RUNTIME_DIR/photon-dev-hot-follow.pause,
#                          else /tmp/...). `touch` it to pause, `rm` it to resume.
set -euo pipefail

worktree="${FOLLOW_WORKTREE:-$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)}"
remote="${FOLLOW_REMOTE:-origin}"
branch="${FOLLOW_BRANCH:-main}"
interval="${FOLLOW_INTERVAL:-60}"
log="${FOLLOW_LOG:-$worktree/target/dev-hot-follow.log}"
jobs="${FOLLOW_JOBS:-2}"
otlp_endpoint="${FOLLOW_OTLP_ENDPOINT:-http://127.0.0.1:4318}"
wait_for_call="${FOLLOW_WAIT_FOR_CALL:-1}"
pause_file="${FOLLOW_PAUSE_FILE:-${XDG_RUNTIME_DIR:-/tmp}/photon-dev-hot-follow.pause}"

# The app runs from copies here, so a build never overwrites the file it is running from.
bin_dir="$worktree/target/dev-hot-follow"

app_pid=""      # the app; empty before its first start and once a clean exit was seen
running_sha=""  # the commit the app is at, counting commits that did not change it
ready_sha=""    # a newer commit that is built and waiting to take over, if any
failed_sha=""   # the last commit that did not build, so it is not tried again every round

say() { printf '%s %s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$*" >&2; }

# Prints "<mode> <reason>" for moving a running app from FROM to TO.
classify() {
    local from="$1" to="$2" path changed
    if ! changed="$(git -C "$worktree" diff --name-only "$from" "$to")"; then
        echo "restart unknown-changes"
        return
    fi
    while IFS= read -r path; do
        case "$path" in
            "") ;;
            *.md | specs/* | docs/* | crates/*/tests/* | crates/*/benches/* | crates/*/examples/*) ;;
            # Repo tooling and config the app is not built from.
            .github/* | .claude/* | .specify/* | scripts/* | test-env/* | frontend/* | justfile | renovate.json | .gitignore | .envrc) ;;
            # The other GUI and the browser builds.
            crates/photon-bevy/* | crates/photon-browser/* | crates/photon-web/* | vendor/bevy_winit/*) ;;
            *) echo "restart app-change:$path"; return ;;
        esac
    done <<<"$changed"
    echo "none no-app-change"
}

# Builds the checked-out worktree and copies the app to $bin_dir/photon-iced-<sha>.
build_app() {
    local sha="$1"
    mkdir -p "$(dirname "$log")" "$bin_dir"
    say "event=build sha=${sha:0:9} log=$log"
    (
        cd "$worktree"
        export CARGO_BUILD_JOBS="$jobs" CARGO_TARGET_DIR="$worktree/target"
        cargo build --release --locked -p photon-iced --features bin --bin photon-iced &&
            cp -- "$CARGO_TARGET_DIR/release/photon-iced" "$bin_dir/photon-iced-$sha"
    ) >>"$log" 2>&1
}

start_app() {
    local sha="$1" old
    (
        export OTEL_EXPORTER_OTLP_ENDPOINT="$otlp_endpoint"
        exec "$bin_dir/photon-iced-$sha"
    ) >>"$log" 2>&1 &
    app_pid=$!
    running_sha="$sha"
    say "event=app_start pid=$app_pid sha=${sha:0:9} log=$log"
    for old in "$bin_dir"/photon-iced-*; do
        [[ "$old" == "$bin_dir/photon-iced-$sha" ]] || rm -f -- "$old"
    done
}

stop_app() {
    [[ -n "$app_pid" ]] || return 0
    kill -TERM "$app_pid" 2>/dev/null || true
    for _ in $(seq 1 30); do
        kill -0 "$app_pid" 2>/dev/null || break
        sleep 1
    done
    kill -KILL "$app_pid" 2>/dev/null || true
    wait "$app_pid" 2>/dev/null || true
    say "event=app_stop pid=$app_pid"
    app_pid=""
}

# Whether the app is in a call, judged by whether it records from a microphone: a call keeps
# its microphone stream open, muted or not, and nothing else in the app opens one. A stream
# opened through PipeWire's ALSA plugin, as the app's is, names the process only on its client,
# so the stream is matched by its client's id as well as by its own process id. Without pactl
# (pipewire-pulse) this cannot tell, and says no; a pactl that fails counts as a call, so an
# unanswered question never drops one.
in_call() {
    [[ "$wait_for_call" == 1 && -n "$app_pid" ]] || return 1
    command -v pactl >/dev/null || return 1
    local clients streams
    if ! clients="$(LC_ALL=C pactl list clients 2>/dev/null)" ||
        ! streams="$(LC_ALL=C pactl list source-outputs 2>/dev/null)"; then
        say "event=call_check_failed assumed=in-call"
        return 0
    fi
    awk -v pid_line="application.process.id = \"$app_pid\"" '
        /^Client #/ { client = substr($2, 2) }
        /^Source Output #/ { client = "" }
        index($0, pid_line) { if (client == "") found = 1; else ours[client] = 1 }
        $1 == "Client:" && ($2 in ours) { found = 1 }
        END { exit !found }
    ' <<<"$clients"$'\n'"$streams"
}

report() {
    local mode="$1" from="$2" to="$3" reason="$4"
    printf 'event=update mode=%s from=%s to=%s reason=%q\n' \
        "$mode" "${from:0:9}" "${to:0:9}" "$reason"
    if [[ "$mode" != none ]] && command -v notify-send >/dev/null; then
        notify-send "Photon dev client (${mode})" \
            "$(git -C "$worktree" log --format='%s' "$from..$to" | head -5)" || true
    fi
}

# Starts the app again if it crashed. One that was closed is left closed.
check_app() {
    local code=0
    [[ -n "$app_pid" ]] || return 0
    kill -0 "$app_pid" 2>/dev/null && return 0
    wait "$app_pid" 2>/dev/null || code=$?
    app_pid=""
    if [[ $code -eq 0 ]]; then
        say "event=app_closed next_start=on-next-update"
        return 0
    fi
    say "event=app_crashed code=$code"
    # A newer build that is waiting starts below instead.
    [[ -n "$ready_sha" ]] || start_app "$running_sha"
}

# Checks out TO and builds it if the app changed since the build it runs or has waiting.
# Compared with that build, not the checked-out commit, so a failed build is not forgotten
# when only docs land after it.
prepare() {
    local to="$1" from mode reason
    from="${ready_sha:-$running_sha}"
    git -C "$worktree" checkout -q --detach "$to"
    read -r mode reason < <(classify "$from" "$to")
    if [[ "$mode" == none ]]; then
        report none "$from" "$to" "$reason"
        return
    fi
    if build_app "$to"; then
        ready_sha="$to"
    else
        failed_sha="$to"
        report build-failed "$from" "$to" "see-$log"
    fi
}

# Puts the built app in the running one's place, unless a call is on.
swap() {
    local from="$running_sha" to="$ready_sha"
    if in_call; then
        say "event=skip reason=in-call to=${to:0:9} wanted=restart"
        return
    fi
    stop_app
    start_app "$to"
    ready_sha=""
    report restart "$from" "$to" new-build
}

# One pass of the follow loop: restart a crashed app, build a moved main, swap in a finished
# build. Does nothing while the pause file exists.
follow_round() {
    local head target
    if [[ -e "$pause_file" ]]; then
        say "event=paused file=$pause_file"
        return
    fi
    check_app
    if git -C "$worktree" fetch -q "$remote" "$branch"; then
        head="$(git -C "$worktree" rev-parse HEAD)"
        target="$(git -C "$worktree" rev-parse "$remote/$branch")"
        if [[ "$head" == "$target" || "$target" == "$failed_sha" ]]; then
            :
        elif [[ -n "$(git -C "$worktree" status --porcelain --untracked-files=no)" ]]; then
            say "event=skip reason=uncommitted-changes worktree=$worktree"
        else
            prepare "$target"
        fi
    else
        say "event=fetch_failed remote=$remote branch=$branch"
    fi
    [[ -z "$ready_sha" ]] || swap
}

main() {
    local head
    if [[ "${1:-}" == "--classify" ]]; then
        [[ $# -eq 3 ]] || { echo "usage: $0 --classify FROM TO" >&2; exit 2; }
        classify "$2" "$3"
        exit 0
    elif [[ $# -ne 0 ]]; then
        echo "usage: $0 [--classify FROM TO]" >&2
        exit 2
    fi

    # Checking out main rewrites this file under the running shell; run from a copy.
    if [[ -z "${FOLLOW_RUNNING_COPY:-}" ]]; then
        local copy
        copy="$(mktemp -t dev-hot-follow.XXXXXX.sh)"
        cp "${BASH_SOURCE[0]}" "$copy"
        FOLLOW_RUNNING_COPY=1 FOLLOW_WORKTREE="$worktree" exec bash "$copy"
    fi

    trap 'stop_app; exit 0' INT TERM
    git -C "$worktree" fetch -q "$remote" "$branch"
    git -C "$worktree" checkout -q --detach "$remote/$branch"
    head="$(git -C "$worktree" rev-parse HEAD)"
    if ! build_app "$head"; then
        echo "the first build failed; the last lines of $log:" >&2
        tail -n 20 "$log" >&2
        exit 1
    fi
    start_app "$head"

    while true; do
        sleep "$interval"
        follow_round
    done
}

[[ "${BASH_SOURCE[0]}" != "$0" ]] || main "$@"
