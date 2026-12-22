#!/usr/bin/env bash
# Tests for measure-call-load.sh with a stand-in for the benchmark and for Xvfb.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }

mkdir "$tmp/path"
cat >"$tmp/path/Xvfb" <<'SH'
#!/usr/bin/env bash
echo 42 >&3
exec 3>&-
exec sleep 30
SH
# Prints 30, 10 and 20 for its first, second and third run.
cat >"$tmp/bench" <<'SH'
#!/usr/bin/env bash
echo "$DISPLAY $*" >>"$CALLS"
n=$(wc -l <"$CALLS")
echo "2026-01-01 INFO a log line"
printf 'cpu window\t%s\n' "$(((n * 10 + 10) % 30 + 10))"
printf 'cpu idle\t0.10\n'
printf 'frames_per_second\t29.9\n'
SH
printf '#!/usr/bin/env bash\necho broken >&2\nexit 1\n' >"$tmp/broken"
printf '#!/usr/bin/env bash\necho nothing here\n' >"$tmp/silent"
chmod +x "$tmp/path/Xvfb" "$tmp/bench" "$tmp/broken" "$tmp/silent"
export CALLS=$tmp/calls PATH=$tmp/path:$PATH

CALL_LOAD_BIN=$tmp/bench CALL_LOAD_SECONDS=7 CALL_LOAD_ARGS="--messages 5" \
  "$here/measure-call-load.sh" 2 >"$tmp/out"
grep -Eq '^ +cpu window +20\.00 +\(10\.00 to 30\.00\)$' "$tmp/out" || fail "median: $(cat "$tmp/out")"
grep -Eq '^ +frames_per_second +29\.90 ' "$tmp/out" || fail "frames: $(cat "$tmp/out")"
! grep -q 'idle' "$tmp/out" || fail "a thread that did nothing is listed"
[ "$(wc -l <"$CALLS")" -eq 3 ] || fail "want 3 runs, got $(wc -l <"$CALLS")"
grep -qx ':42 --cameras 2 --seconds 7 --messages 5' "$CALLS" || fail "arguments: $(cat "$CALLS")"

for bad in broken silent; do
  if CALL_LOAD_BIN=$tmp/$bad "$here/measure-call-load.sh" 2 >/dev/null 2>"$tmp/err"; then
    fail "a $bad benchmark exited 0"
  fi
done
if CALL_LOAD_BIN=$tmp/bench "$here/measure-call-load.sh" two >/dev/null 2>&1; then
  fail "a camera count that is no number was accepted"
fi

[ "$failures" -eq 0 ] && echo "measure-call-load tests: all passed"
exit "$failures"
