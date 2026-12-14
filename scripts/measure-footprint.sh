#!/usr/bin/env bash
# Sample a process's memory, threads and CPU from /proc as CSV on stdout
# (spec 016 research R11): RSS and PSS in KiB, thread count, and cumulative
# user/system CPU in clock ticks (getconf CLK_TCK per second).
#
# Usage: measure-footprint.sh <pid> <seconds>
# Env:   MEASURE_INTERVAL seconds between samples (default 10)
# Exits non-zero, naming the pid, if the process is gone before the end.
set -euo pipefail

[ $# -eq 2 ] || { echo "usage: $0 <pid> <seconds>" >&2; exit 2; }
pid=$1 secs=$2
interval=${MEASURE_INTERVAL:-10}

sample() {
  local rss threads pss stat ut st
  rss=$(awk '/^VmRSS:/ { print $2 }' "/proc/$pid/status") || return 1
  threads=$(awk '/^Threads:/ { print $2 }' "/proc/$pid/status") || return 1
  pss=$(awk '/^Pss:/ { print $2 }' "/proc/$pid/smaps_rollup") || return 1
  stat=$(<"/proc/$pid/stat") || return 1
  # Fields after the parenthesised comm, which may itself contain spaces.
  read -r -a rest <<<"${stat##*) }"
  ut=${rest[11]} st=${rest[12]}
  printf '%s,%s,%s,%s,%s,%s\n' "$(date -u +%FT%TZ)" "$rss" "$pss" "$threads" "$ut" "$st"
}

echo "time_utc,rss_kb,pss_kb,threads,utime_ticks,stime_ticks"
start=$SECONDS
while [ $((SECONDS - start)) -lt "$secs" ]; do
  if ! sample 2>/dev/null; then
    echo "measure-footprint: pid $pid is gone or unreadable after $((SECONDS - start)) s" >&2
    exit 1
  fi
  sleep "$interval"
done
