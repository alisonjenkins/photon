#!/usr/bin/env bash
# Tests for build-slot.sh: which pooled CARGO_TARGET_DIR each leased slot gets,
# and the pool size cap. No cargo; each case runs a shell command in a slot.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT

export BUILD_SLOT_DIR=$tmp/locks BUILD_TARGET_ROOT=$tmp/targets
export BUILD_MIN_RAM_GB=0 BUILD_MIN_FREE_GB=0 BUILD_HARD_FREE_GB=0 BUILD_KILL_FREE_MB=0
unset CARGO_TARGET_DIR
failures=0

fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }

# The command prints the target dir it was given, read back from the log.
# shellcheck disable=SC2016
target_of_run() {
  "$here/build-slot.sh" "$tmp/log" bash -c 'echo "target=$CARGO_TARGET_DIR"' >/dev/null
  sed -n 's/^target=//p' "$tmp/log"
}

got=$(target_of_run)
[ "$got" = "$BUILD_TARGET_ROOT/slot-1" ] || fail "free pool: want slot-1, got '$got'"
[ -d "$BUILD_TARGET_ROOT/slot-1" ] || fail "slot-1 target dir not created"

# Hold slot 1's lock; the next run must lease slot 2 and its own dir.
mkdir -p "$BUILD_SLOT_DIR"
exec {held}>"$BUILD_SLOT_DIR/slot-1.lock"
flock -n "$held"
got=$(target_of_run)
[ "$got" = "$BUILD_TARGET_ROOT/slot-2" ] || fail "slot 1 held: want slot-2, got '$got'"
exec {held}>&-

# BUILD_SLOTS defaults to 3: with all three held the run waits, so it is cut off.
for n in 1 2 3; do exec {h}>"$BUILD_SLOT_DIR/slot-$n.lock"; flock -n "$h"; eval "h$n=$h"; done
if timeout 3 "$here/build-slot.sh" "$tmp/log" true; then
  fail "ran with all 3 default slots held"
fi
grep -q "all 3 slots busy" "$tmp/log" || fail "log does not say all 3 slots busy: $(cat "$tmp/log")"
# shellcheck disable=SC2154
exec {h1}>&- {h2}>&- {h3}>&-

# A slot dir over BUILD_TARGET_MAX_GB is emptied before the build, and the log says so.
mkdir -p "$BUILD_TARGET_ROOT/slot-1/debug"
head -c 2097152 /dev/zero >"$BUILD_TARGET_ROOT/slot-1/debug/big"
BUILD_TARGET_MAX_GB=0 target_of_run >/dev/null
[ ! -e "$BUILD_TARGET_ROOT/slot-1/debug/big" ] || fail "oversized slot dir not emptied"
grep -q "over the 0G cap" "$tmp/log" || fail "log does not report the cap reset: $(cat "$tmp/log")"

# A caller's own CARGO_TARGET_DIR wins over the pool.
got=$(CARGO_TARGET_DIR=$tmp/mine target_of_run)
[ "$got" = "$tmp/mine" ] || fail "caller CARGO_TARGET_DIR: want $tmp/mine, got '$got'"

# Under BUILD_MIN_FREE_GB, idle slot dirs are emptied; a slot in use keeps its dir.
mkdir -p "$BUILD_TARGET_ROOT/slot-2" "$BUILD_TARGET_ROOT/slot-3"
echo x >"$BUILD_TARGET_ROOT/slot-2/idle"
echo x >"$BUILD_TARGET_ROOT/slot-3/busy"
exec {h3}>"$BUILD_SLOT_DIR/slot-3.lock"
flock -n "$h3"
BUILD_MIN_FREE_GB=1000000 BUILD_CLEAN_WORKTREES=0 target_of_run >/dev/null
[ ! -e "$BUILD_TARGET_ROOT/slot-2/idle" ] || fail "idle slot-2 not emptied under the free-space floor"
[ -e "$BUILD_TARGET_ROOT/slot-3/busy" ] || fail "busy slot-3 emptied while its lock was held"
grep -q "emptying idle $BUILD_TARGET_ROOT/slot-2" "$tmp/log" \
  || fail "log does not report emptying slot-2: $(cat "$tmp/log")"
exec {h3}>&-

# A build gives way to everything else, and so does the compiler server it hands work to.
if command -v chrt >/dev/null; then
  mkdir -p "$tmp/named"
  cp "$(readlink -f "$BASH")" "$tmp/named/sccache"
  "$tmp/named/sccache" -c 'sleep 30; :' &
  server=$!
  "$here/build-slot.sh" "$tmp/log" bash -c 'chrt -p $$'
  grep -q "policy: SCHED_IDLE" "$tmp/log" || fail "the build does not give way: $(cat "$tmp/log")"
  chrt -p "$server" | grep -q "policy: SCHED_IDLE" || fail "sccache does not give way: $(chrt -p "$server")"
  pkill -P "$server" || true
  wait "$server" || true
fi

# The floors look at the drive that holds the target dirs, and the kill floor at
# /home too. This df gives /home and the targets a drive each.
mkdir -p "$tmp/bin"
cat >"$tmp/bin/df" <<'EOF'
#!/usr/bin/env bash
path=${*: -1}
case "$*" in
  *--output=target*) echo Mounted; echo /targets ;;
  *-BG*) echo Avail; [ "$path" = /home ] && echo "${FAKE_HOME_GB}G" || echo "${FAKE_TARGETS_GB}G" ;;
  *-BM*) echo Avail; [ "$path" = /home ] && echo "$((FAKE_HOME_GB * 1024))M" || echo "$((FAKE_TARGETS_GB * 1024))M" ;;
esac
EOF
chmod +x "$tmp/bin/df"
with_drives() {
  FAKE_HOME_GB=$1 FAKE_TARGETS_GB=$2 PATH=$tmp/bin:$PATH BUILD_HARD_FREE_GB=10 BUILD_KILL_FREE_MB=1536 \
    timeout 20 "$here/build-slot.sh" "$tmp/log" "${@:3}"
}
with_drives 5 50 true || fail "a full-ish /home held up a build on a roomy drive: $(cat "$tmp/log")"
rc=0
with_drives 50 5 true || rc=$?
[ "$rc" -eq 124 ] || fail "a build started on a drive under the floor: exit $rc"
grep -q "waiting: /targets 5G free < 10G" "$tmp/log" || fail "log does not name the full drive: $(cat "$tmp/log")"
rc=0
with_drives 1 50 sleep 15 || rc=$?
[ "$rc" -eq 143 ] || fail "/home under the kill floor: want 143, got $rc"
grep -q "KILLED: /home 1024M" "$tmp/log" || fail "log does not say /home stopped the build: $(cat "$tmp/log")"

[ "$failures" -eq 0 ] && echo "build-slot tests: all passed"
exit "$failures"
