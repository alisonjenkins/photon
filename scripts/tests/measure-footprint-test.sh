#!/usr/bin/env bash
# Tests for measure-footprint.sh against a sleeping process of our own.
set -euo pipefail

here=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
sleep 30 &
pid=$!
trap 'kill "$pid" 2>/dev/null; rm -rf -- "$tmp"' EXIT
failures=0
fail() { echo "FAIL: $*" >&2; failures=$((failures + 1)); }

MEASURE_INTERVAL=1 "$here/measure-footprint.sh" "$pid" 3 >"$tmp/out.csv"

head -1 "$tmp/out.csv" | grep -qx 'time_utc,rss_kb,pss_kb,threads,utime_ticks,stime_ticks' \
  || fail "header: $(head -1 "$tmp/out.csv")"
rows=$(($(wc -l <"$tmp/out.csv") - 1))
[ "$rows" -ge 3 ] || fail "want at least 3 samples over 3 s at 1 s, got $rows"
tail -n +2 "$tmp/out.csv" | while IFS=, read -r t rss pss threads ut st; do
  [[ $t =~ ^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9:]{8}Z$ ]] || echo "bad time $t"
  for v in "$rss" "$pss" "$threads" "$ut" "$st"; do [[ $v =~ ^[0-9]+$ ]] || echo "bad number '$v'"; done
  [ "$rss" -gt 0 ] && [ "$threads" -ge 1 ] || echo "rss $rss threads $threads"
done >"$tmp/bad"
[ ! -s "$tmp/bad" ] || fail "rows: $(cat "$tmp/bad")"

# A process that exits ends the run with a non-zero status naming the pid.
if "$here/measure-footprint.sh" 999999999 2 >/dev/null 2>"$tmp/err"; then
  fail "missing pid exited 0"
fi
grep -q "999999999" "$tmp/err" || fail "error does not name the pid: $(cat "$tmp/err")"

[ "$failures" -eq 0 ] && echo "measure-footprint tests: all passed"
exit "$failures"
