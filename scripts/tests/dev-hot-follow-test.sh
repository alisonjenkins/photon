#!/usr/bin/env bash
# shellcheck disable=SC1091,SC2034,SC2329
# (the sourced script is not followed; its variables and the faked functions are used there)
# Tests for dev-hot-follow.sh: apply() and the follow round, driven with fake pactl/git on
# PATH, fake dx control functions and throwaway git repos. Never starts dx.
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
# Reports a microphone stream for FAKE_MIC_PID, as pipewire-pulse does for a call.
cat >"$tmp/bin/pactl" <<SH
#!$(command -v bash)
[[ -n "\${FAKE_MIC_PID:-}" ]] && echo "application.process.id = \"\$FAKE_MIC_PID\""
exit 0
SH
chmod +x "$tmp/bin/git" "$tmp/bin/pactl"
export PATH="$tmp/bin:$PATH"

sleep 300 &
sleeper=$!

# Builds origin plus a clone that is one patchable commit behind it. Sets $from and $to.
fresh_repos() {
  rm -rf -- "$tmp/origin" "$tmp/wt"
  : >"$tmp/git-calls"
  "$real_git" init -q -b main "$tmp/origin"
  mkdir -p "$tmp/origin/crates/photon-bevy/src"
  echo 'fn a() { 1 }' >"$tmp/origin/crates/photon-bevy/src/lib.rs"
  "$real_git" -C "$tmp/origin" add -A
  "$real_git" -C "$tmp/origin" -c commit.gpgsign=false commit -qm base
  "$real_git" clone -q "$tmp/origin" "$tmp/wt"
  echo 'fn a() { 2 }' >"$tmp/origin/crates/photon-bevy/src/lib.rs"
  "$real_git" -C "$tmp/origin" -c commit.gpgsign=false commit -qam body-edit
  "$real_git" -C "$tmp/wt" fetch -q origin main
  from=$("$real_git" -C "$tmp/wt" rev-parse HEAD)
  to=$("$real_git" -C "$tmp/wt" rev-parse origin/main)
  : >"$tmp/git-calls"
}

# Runs the body in a subshell with the script sourced and the dx side faked. Prints "stops=N
# starts=N" afterwards, then the script's stderr. Extra env goes in before the call.
drive() {
  (
    export FOLLOW_WORKTREE="$tmp/wt" FOLLOW_LOG="$tmp/follow.log" FOLLOW_INTERVAL=0
    export FOLLOW_PAUSE_FILE="$tmp/pause"
    : >"$tmp/follow.log"
    # shellcheck source=../dev-hot-follow.sh
    source "$here/dev-hot-follow.sh"
    dx_pid=$sleeper
    stops=0 starts=0
    stop_dx() { stops=$((stops + 1)); }
    start_dx() { starts=$((starts + 1)); }
    wait_for_patch() { return 1; }
    "$@" && rc=0 || rc=$?
    echo "rc=$rc stops=$stops starts=$starts"
  ) 2>"$tmp/stderr"
}

# (a) patch times out while the app is in a call: no restart, worktree back at FROM, return 1.
fresh_repos
out=$(FAKE_MIC_PID=$sleeper drive apply "$from" "$to")
[[ "$out" == *"rc=1 stops=0 starts=0"* ]] || fail "(a) want rc=1 and no dx restart, got '$out'"
[[ "$("$real_git" -C "$tmp/wt" rev-parse HEAD)" == "$from" ]] || fail "(a) worktree not left at FROM"
grep -q 'event=skip reason=in-call .*wanted=restart' "$tmp/stderr" ||
  fail "(a) no in-call skip logged: $(cat "$tmp/stderr")"

# (b) not in a call: the failed patch falls back to a restart, as before.
fresh_repos
out=$(FAKE_MIC_PID='' drive apply "$from" "$to")
[[ "$out" == *"rc=0 stops=1 starts=1"* ]] || fail "(b) want one restart, got '$out'"
[[ "$("$real_git" -C "$tmp/wt" rev-parse HEAD)" == "$to" ]] || fail "(b) worktree not at TO"

# (c) pause file present: a round fetches and checks out nothing, and says so.
fresh_repos
touch "$tmp/pause"
out=$(FAKE_MIC_PID='' drive follow_round)
[[ "$out" == *"stops=0 starts=0"* ]] || fail "(c) paused round touched dx: '$out'"
grep -qE '^(-C [^ ]+ )?(fetch|checkout)' "$tmp/git-calls" && fail "(c) git fetch/checkout ran while paused"
[[ "$("$real_git" -C "$tmp/wt" rev-parse HEAD)" == "$from" ]] || fail "(c) worktree moved while paused"
grep -q 'event=paused' "$tmp/stderr" || fail "(c) no paused event logged"

# (c2) removing the pause file lets the round proceed.
rm "$tmp/pause"
FAKE_MIC_PID='' drive follow_round >/dev/null
grep -q ' fetch ' "$tmp/git-calls" || fail "(c2) round did not fetch once unpaused"

if [[ $failures -gt 0 ]]; then
  echo "$failures failure(s)" >&2
  exit 1
fi
echo "dev-hot-follow-test: all passed"
