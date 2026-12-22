#!/usr/bin/env bash
# Measure what the iced window costs during a call: run the `call_load` example
# (crates/photon-iced/examples/call_load.rs) several times under Xvfb on a software GPU and
# print the median of each number, with the lowest and highest run beside it.
#
# Compare two commits only on one machine, with nothing else running. The llvmpipe threads
# stand in for the GPU, so their time is not CPU a real GPU would leave behind; the `window`
# thread is the one the GUI's own work runs on.
#
# Usage: measure-call-load.sh [<cameras>...]   (default 2 6)
# Env:   CALL_LOAD_RUNS     runs per camera count (default 3)
#        CALL_LOAD_SECONDS  seconds measured in each run (default 20)
#        CALL_LOAD_ARGS     more flags for the example, such as "--messages 50"
#        CALL_LOAD_BIN      a built example to run, instead of building this checkout's
# Needs Xvfb and Mesa's lavapipe. Exits non-zero if any run fails.
set -euo pipefail

runs=${CALL_LOAD_RUNS:-3}
seconds=${CALL_LOAD_SECONDS:-20}
read -r -a extra <<<"${CALL_LOAD_ARGS:-}"
[ $# -gt 0 ] || set -- 2 6
for n in "$runs" "$seconds" "$@"; do
  [[ $n =~ ^[0-9]+$ ]] || { echo "measure-call-load: '$n' is not a whole number" >&2; exit 2; }
done
[ "$runs" -gt 0 ] || { echo "measure-call-load: CALL_LOAD_RUNS must be at least 1" >&2; exit 2; }

root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
xvfb=
cleanup() {
  [ -z "$xvfb" ] || kill "$xvfb" 2>/dev/null || true
  rm -rf -- "$tmp"
}
trap cleanup EXIT

bin=${CALL_LOAD_BIN:-}
if [ -z "$bin" ]; then
  # Incremental builds split the code up more and run slower, so they would not compare.
  (cd "$root" && CARGO_INCREMENTAL=0 cargo build --release -p photon-iced --features fake --example call_load) >&2
  target=$(cd "$root" && cargo metadata --format-version 1 --no-deps |
    grep -o '"target_directory":"[^"]*"' | cut -d'"' -f4)
  bin=$target/release/examples/call_load
fi

# Xvfb picks a free display itself and says which.
mkfifo "$tmp/display"
Xvfb -displayfd 3 -screen 0 1920x1080x24 -nolisten tcp 3>"$tmp/display" 2>"$tmp/xvfb.log" &
xvfb=$!
if ! read -r -t 20 display <"$tmp/display"; then
  echo "measure-call-load: Xvfb did not start: $(cat "$tmp/xvfb.log")" >&2
  exit 1
fi

# A home of its own, so a run reads and writes nothing of yours; no desktop, no telemetry.
run_once() {
  local home
  home=$(mktemp -d -p "$tmp")
  env -u WAYLAND_DISPLAY -u OTEL_EXPORTER_OTLP_ENDPOINT -u RUST_LOG \
    DISPLAY=":$display" WGPU_BACKEND=vulkan LIBGL_ALWAYS_SOFTWARE=1 \
    HOME="$home" XDG_CONFIG_HOME="$home" XDG_DATA_HOME="$home" XDG_STATE_HOME="$home" \
    DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent \
    "$bin" --cameras "$1" --seconds "$seconds" "${extra[@]}"
}

for cameras in "$@"; do
  : >"$tmp/all"
  for ((run = 1; run <= runs; run++)); do
    if ! run_once "$cameras" >"$tmp/out" 2>"$tmp/err"; then
      echo "measure-call-load: run $run with $cameras cameras failed:" >&2
      tail -n 20 "$tmp/err" "$tmp/out" >&2
      exit 1
    fi
    # The example's numbers; its log lines have no tab-separated number at the end.
    grep -E $'^[a-z][^\t]*\t[0-9.]+$' "$tmp/out" >>"$tmp/all" || {
      echo "measure-call-load: run $run with $cameras cameras printed no numbers" >&2
      exit 1
    }
  done
  echo "$cameras cameras, $runs runs of $seconds s: median (lowest to highest)"
  sort -t$'\t' -k1,1 -k2,2n "$tmp/all" | awk -F'\t' '
    function flush(   middle) {
      if (!count) return
      middle = (count % 2) ? value[(count + 1) / 2] : (value[count / 2] + value[count / 2 + 1]) / 2
      # A thread that did next to nothing in every run is noise.
      if (name !~ /^cpu / || value[count] >= 0.5)
        printf "  %-28s %10.2f  (%.2f to %.2f)\n", name, middle, value[1], value[count]
    }
    $1 != name { flush(); name = $1; count = 0 }
    { value[++count] = $2 }
    END { flush() }'
done
