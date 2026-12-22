#!/usr/bin/env bash
# shellcheck disable=SC1091,SC2034,SC2329
# (the sourced script is not followed; its variables and the faked functions are used there)
# Tests for dev-hot-follow.sh: classify() and the follow round, driven with fake pactl/git on
# PATH, a fake build and app, and throwaway git repos. Never builds or starts Photon.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
sleeper=""
cleanup() {
  [[ -z "$sleeper" ]] || kill "$sleeper" 2>/dev/null || true
  rm -rf -- "$tmp"
}
trap cleanup EXIT

failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }

export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null
export GIT_AUTHOR_NAME=t GIT_AUTHOR_EMAIL=t@t GIT_COMMITTER_NAME=t GIT_COMMITTER_EMAIL=t@t

real_git=$(command -v git)
mkdir -p "$tmp/bin"
# Logs every git call, then runs the real one.
cat >"$tmp/bin/git" <<SH
#!$(command -v bash)
echo "\$*" >>"$tmp/git-calls"
exec "$real_git" "\$@"
SH
# Reports a microphone stream for FAKE_MIC_PID as pactl does. PipeWire's ALSA plugin puts the
# process id on the client only; FAKE_MIC_NATIVE=1 puts it on the stream only. Another program
# always records, and the app always has a client, as it does while it only plays sounds.
cat >"$tmp/bin/pactl" <<'SH'
#!/usr/bin/env bash
[[ -z "${FAKE_PACTL_FAILS:-}" ]] || exit 1
client() { printf 'Client #%s\n\tDriver: PipeWire\n\tProperties:\n\t\tapplication.process.id = "%s"\n\n' "$1" "$2"; }
stream() { printf 'Source Output #%s\n\tDriver: PipeWire\n\tClient: %s\n\tProperties:\n\t\tmedia.class = "Stream/Input/Audio"\n' "$1" "$2"; }
case "$2" in
  clients)
    client 70 1
    client 71 "$FAKE_APP_PID"
    [[ -z "${FAKE_MIC_PID:-}" || -n "${FAKE_MIC_NATIVE:-}" ]] || client 72 "$FAKE_MIC_PID"
    ;;
  source-outputs)
    stream 90 70
    if [[ -n "${FAKE_MIC_PID:-}" ]]; then
      stream 91 72
      [[ -z "${FAKE_MIC_NATIVE:-}" ]] || printf '\t\tapplication.process.id = "%s"\n' "$FAKE_MIC_PID"
    fi
    ;;
esac
SH
# No desktop notifications from a test run.
printf '#!%s\nexit 0\n' "$(command -v bash)" >"$tmp/bin/notify-send"
chmod +x "$tmp/bin/git" "$tmp/bin/pactl" "$tmp/bin/notify-send"
export PATH="$tmp/bin:$PATH"

sleep 300 &
sleeper=$!
export FAKE_APP_PID=$sleeper

# Commits `path` to origin and fetches it into the clone. Sets $to.
land() {
  mkdir -p "$tmp/origin/$(dirname "$1")"
  echo "$RANDOM$RANDOM" >"$tmp/origin/$1"
  "$real_git" -C "$tmp/origin" add -A
  "$real_git" -C "$tmp/origin" -c commit.gpgsign=false commit -qm "change $1"
  "$real_git" -C "$tmp/wt" fetch -q origin main
  to=$("$real_git" -C "$tmp/wt" rev-parse origin/main)
}

# Builds origin plus a clone that is level with it. Sets $from.
fresh_repos() {
  rm -rf -- "$tmp/origin" "$tmp/wt" "$tmp/pause"
  "$real_git" init -q -b main "$tmp/origin"
  mkdir -p "$tmp/origin/crates/photon-iced/src"
  echo 'fn a() {}' >"$tmp/origin/crates/photon-iced/src/lib.rs"
  "$real_git" -C "$tmp/origin" add -A
  "$real_git" -C "$tmp/origin" -c commit.gpgsign=false commit -qm base
  "$real_git" clone -q "$tmp/origin" "$tmp/wt"
  from=$("$real_git" -C "$tmp/wt" rev-parse HEAD)
  : >"$tmp/git-calls"
}

head_of() { "$real_git" -C "$tmp/wt" rev-parse HEAD; }

# Runs "$@" in a subshell with the script sourced, the app running at $from, and building,
# starting and stopping faked. Prints what happened; the script's stderr goes to $tmp/stderr.
# BUILD_FAILS_AT names a commit whose build fails.
drive() {
  (
    export FOLLOW_WORKTREE="$tmp/wt" FOLLOW_LOG="$tmp/follow.log" FOLLOW_INTERVAL=0
    export FOLLOW_PAUSE_FILE="$tmp/pause"
    # shellcheck source=../dev-hot-follow.sh
    source "$here/dev-hot-follow.sh"
    app_pid=$sleeper running_sha=$from
    builds=0 stops=0 starts=0
    build_app() { builds=$((builds + 1)); [[ "$1" != "${BUILD_FAILS_AT:-}" ]]; }
    stop_app() { stops=$((stops + 1)); app_pid=""; }
    start_app() { starts=$((starts + 1)); app_pid=$sleeper running_sha=$1; }
    "$@"
    echo "builds=$builds stops=$stops starts=$starts running=$running_sha"
  ) 2>"$tmp/stderr"
}
rounds() { local i; for ((i = 0; i < $1; i++)); do follow_round; done; }

expect() { [[ "$2" == *"$3"* ]] || fail "$1: want '$3', got '$2' ($(cat "$tmp/stderr"))"; }

# (a) An app change is built and swapped in, once.
fresh_repos
land crates/photon-core/src/lib.rs
out=$(drive rounds 2)
expect "(a)" "$out" "builds=1 stops=1 starts=1 running=$to"
[[ "$(head_of)" == "$to" ]] || fail "(a) worktree not at main"

# (b) Docs, the Bevy GUI and the browser build leave the app alone, but the worktree follows.
fresh_repos
land docs/a.md
land crates/photon-bevy/src/lib.rs
land crates/photon-web/src/lib.rs
out=$(drive rounds 2)
expect "(b)" "$out" "builds=0 stops=0 starts=0 running=$from"
expect "(b)" "$out" "mode=none"
[[ "$(head_of)" == "$to" ]] || fail "(b) worktree not at main"

# (c) In a call: the new app is built but does not take over.
fresh_repos
land Cargo.lock
out=$(FAKE_MIC_PID=$sleeper drive rounds 2)
expect "(c)" "$out" "builds=1 stops=0 starts=0 running=$from"
grep -q 'event=skip reason=in-call .*wanted=restart' "$tmp/stderr" || fail "(c) no in-call skip logged"

# (c2) The same when the stream itself names the process, and when pactl cannot answer.
fresh_repos
land Cargo.lock
out=$(FAKE_MIC_PID=$sleeper FAKE_MIC_NATIVE=1 drive rounds 2)
expect "(c2) native" "$out" "builds=1 stops=0 starts=0 running=$from"
fresh_repos
land Cargo.lock
out=$(FAKE_PACTL_FAILS=1 drive rounds 2)
expect "(c2) pactl fails" "$out" "builds=1 stops=0 starts=0 running=$from"
grep -q 'event=call_check_failed' "$tmp/stderr" || fail "(c2) no failed check logged"

# (d) ... and takes over once the call ends, without a second build.
fresh_repos
land Cargo.lock
call_then_end() { FAKE_MIC_PID=$sleeper follow_round; unset FAKE_MIC_PID; follow_round; }
export FAKE_MIC_PID=""
out=$(drive call_then_end)
expect "(d)" "$out" "builds=1 stops=1 starts=1 running=$to"

# (e) A failed build leaves the old app running and is not retried every round.
fresh_repos
land crates/photon-iced/src/lib.rs
out=$(BUILD_FAILS_AT=$to drive rounds 3)
expect "(e)" "$out" "builds=1 stops=0 starts=0 running=$from"
expect "(e)" "$out" "mode=build-failed"

# (f) After a failed build, a docs-only commit still builds: the app is behind.
fresh_repos
land crates/photon-iced/src/lib.rs
broken=$to
docs_then_round() { follow_round; land docs/a.md; follow_round; }
out=$(BUILD_FAILS_AT=$broken drive docs_then_round)
expect "(f)" "$out" "builds=2 stops=1 starts=1"

# (g) Paused: a round fetches and checks out nothing, and says so. Removing the file resumes.
fresh_repos
land crates/photon-iced/src/lib.rs
touch "$tmp/pause"
: >"$tmp/git-calls"
out=$(drive follow_round)
expect "(g)" "$out" "builds=0 stops=0 starts=0"
grep -qE '^(-C [^ ]+ )?(fetch|checkout)' "$tmp/git-calls" && fail "(g) fetch or checkout ran while paused"
grep -q 'event=paused' "$tmp/stderr" || fail "(g) no paused event logged"
rm "$tmp/pause"
out=$(drive follow_round)
expect "(g2)" "$out" "builds=1 stops=1 starts=1"

# (h) A worktree with edits is left alone.
fresh_repos
land crates/photon-iced/src/lib.rs
echo edited >"$tmp/wt/crates/photon-iced/src/lib.rs"
out=$(drive follow_round)
expect "(h)" "$out" "builds=0 stops=0 starts=0"
[[ "$(head_of)" == "$from" ]] || fail "(h) worktree moved under local edits"

# (i) A crashed app starts again; a closed one does not, until the next update.
fresh_repos
crashed() { bash -c 'exit 3' & app_pid=$!; sleep 0.2; follow_round; }
closed() { true & app_pid=$!; sleep 0.2; rounds 2; }
out=$(drive crashed)
expect "(i) crash" "$out" "starts=1 running=$from"
out=$(drive closed)
expect "(i) close" "$out" "starts=0"
land crates/photon-iced/src/lib.rs
out=$(drive closed)
expect "(i) update after close" "$out" "starts=1 running=$to"

# (j) Changes git cannot list count as an app change, not as none.
out=$(drive classify 0000000000000000000000000000000000000001 "$to")
expect "(j)" "$out" "restart unknown-changes"

if [[ $failures -gt 0 ]]; then
  echo "$failures failure(s)" >&2
  exit 1
fi
echo "dev-hot-follow-test: all passed"
