#!/usr/bin/env bash
# Run a build command in one of BUILD_SLOTS slots, so parallel agents and
# worktrees do not run more cargo builds than the machine can hold.
#
# Before taking a slot it waits for:
#   - RAM: at least BUILD_MIN_RAM_GB available (a chosen margin, not a
#     measured per-build peak);
#   - disk: if the drive that holds the target dirs has under
#     BUILD_MIN_FREE_GB free it first empties idle
#     pooled target dirs, then deletes merged worktrees (unless
#     BUILD_CLEAN_WORKTREES=0), and it only waits if free space is still
#     under BUILD_HARD_FREE_GB.
# While the command runs, it kills the command's process group if free space on
# that drive or on /home drops below BUILD_KILL_FREE_MB, so one build cannot
# fill either.
#
# Each slot owns a pooled target dir, BUILD_TARGET_ROOT/slot-<n>, exported as
# CARGO_TARGET_DIR for the command (unless the caller set one). Worktrees share
# these few dirs instead of each growing its own target/, and a slot's lock
# means only one build writes its dir at a time. A slot dir over
# BUILD_TARGET_MAX_GB is emptied before the build starts.
#
# The command runs at idle priority, so calls and the desktop go first when the
# processor is busy.
#
# Usage: build-slot.sh <log> <cmd...>   (<log> is truncated, gets the command's
#        output, and ends with "EXIT <status>"; the exit status is passed on)
# Env:   BUILD_SLOTS (3), BUILD_TARGET_ROOT ($HOME/.cache/photon-targets),
#        BUILD_TARGET_MAX_GB (25), BUILD_MIN_RAM_GB (12), BUILD_MIN_FREE_GB (40),
#        BUILD_HARD_FREE_GB (15), BUILD_KILL_FREE_MB (1536),
#        BUILD_SLOT_DIR (lock directory, default $XDG_RUNTIME_DIR/photon-build-slots)
set -uo pipefail

[ $# -ge 2 ] || { echo "usage: $0 <log> <cmd...>" >&2; exit 2; }
log=$1; shift
: >"$log"

here=$(cd "$(dirname "$0")" && pwd)
slots=${BUILD_SLOTS:-3}
target_root=${BUILD_TARGET_ROOT:-$HOME/.cache/photon-targets}
target_max_gb=${BUILD_TARGET_MAX_GB:-25}
min_ram_gb=${BUILD_MIN_RAM_GB:-12}
min_free_gb=${BUILD_MIN_FREE_GB:-40}
hard_free_gb=${BUILD_HARD_FREE_GB:-15}
kill_free_mb=${BUILD_KILL_FREE_MB:-1536}
slot_dir=${BUILD_SLOT_DIR:-${XDG_RUNTIME_DIR:-/tmp}/photon-build-slots}
mkdir -p "$slot_dir"

note() { echo "build-slot: $* $(date -u +%FT%TZ)" >>"$log"; }
target_dir=${CARGO_TARGET_DIR:-$target_root}
mkdir -p -- "$target_dir"
drive=$(df --output=target -- "$target_dir" | tail -1)
free_gb() { df --output=avail -BG -- "$drive" | tail -1 | tr -dc 0-9; }
free_mb() { df --output=avail -BM -- "$1" | tail -1 | tr -dc 0-9; }
dir_gb() { du -s --block-size=1G -- "$1" 2>/dev/null | cut -f1; }
ram_gb() { awk '/^MemAvailable:/ { print int($2 / 1048576) }' /proc/meminfo; }

# sccache caches dependency builds across worktrees. Builds that isolate HOME
# no longer read ~/.cargo/config.toml, so name the wrapper here too.
if [ -z "${RUSTC_WRAPPER:-}" ] && command -v sccache >/dev/null; then
  export RUSTC_WRAPPER=sccache
fi

# The sccache server starts the compilers, and keeps the priority of whoever
# started it, so it is lowered as well as the command.
lower_sccache() {
  command -v chrt >/dev/null || return 0
  local pid
  for pid in $(pgrep -x -u "$(id -u)" sccache); do
    chrt --all-tasks --idle --pid 0 "$pid" 2>>"$log" || note "cannot lower the priority of sccache $pid"
  done
}

# Idle pooled target dirs (their slot lock is free) are rebuildable, so they go
# first; merged worktrees only if that was not enough.
if [ "$(free_gb)" -lt "$min_free_gb" ] && [ -d "$target_root" ]; then
  for n in $(seq 1 "$slots"); do
    [ "$(free_gb)" -lt "$min_free_gb" ] || break
    dir=$target_root/slot-$n
    [ -n "$(ls -A -- "$dir" 2>/dev/null)" ] || continue
    exec {pfd}>"$slot_dir/slot-$n.lock"
    if flock -n "$pfd"; then
      note "$drive has $(free_gb)G free, under ${min_free_gb}G; emptying idle $dir ($(dir_gb "$dir")G)"
      find "$dir" -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +
      flock -u "$pfd"
    fi
    exec {pfd}>&-
  done
fi
if [ "$(free_gb)" -lt "$min_free_gb" ] && [ "${BUILD_CLEAN_WORKTREES:-1}" = 1 ]; then
  note "$drive has $(free_gb)G free, under ${min_free_gb}G; cleaning merged worktrees"
  "$here/clean-merged-worktrees.sh" >>"$log" 2>&1 || note "cleanup failed, continuing"
fi

waited=""
while true; do
  free=$(free_gb) ram=$(ram_gb)
  if [ "$free" -lt "$hard_free_gb" ]; then
    reason="$drive ${free}G free < ${hard_free_gb}G"
  elif [ "$ram" -lt "$min_ram_gb" ]; then
    reason="RAM ${ram}G available < ${min_ram_gb}G"
  else
    for n in $(seq 1 "$slots"); do
      exec {fd}>"$slot_dir/slot-$n.lock"
      if flock -n "$fd"; then
        note "slot $n/$slots acquired ($drive ${free}G free, RAM ${ram}G available)"
        if [ -z "${CARGO_TARGET_DIR:-}" ]; then
          target=$target_root/slot-$n
          mkdir -p -- "$target"
          size=$(dir_gb "$target")
          if [ "${size:-0}" -gt "$target_max_gb" ]; then
            note "target $target is ${size}G, over the ${target_max_gb}G cap; emptying it"
            find "$target" -mindepth 1 -maxdepth 1 -exec rm -rf -- {} +
          fi
          export CARGO_TARGET_DIR=$target
          note "CARGO_TARGET_DIR=$target"
        fi
        # setsid gives the command its own process group for the disk guard;
        # {fd}>&- keeps long-lived children (sccache server) off the lock.
        # It lowers itself before it starts the command, so that nothing escapes.
        lower_sccache
        # shellcheck disable=SC2016
        setsid bash -c 'chrt --idle --pid 0 $$ 2>/dev/null; "$@" >>"$0" 2>&1; rc=$?; echo "EXIT $rc" >>"$0"; exit "$rc"' "$log" "$@" {fd}>&- &
        pid=$!
        while kill -0 "$pid" 2>/dev/null; do
          for full in "$drive" /home; do
            mb=$(free_mb "$full")
            if [ "$mb" -lt "$kill_free_mb" ]; then
              kill -TERM -- "-$pid"
              note "KILLED: $full ${mb}M free < ${kill_free_mb}M"
              break 2
            fi
          done
          sleep 5
        done
        wait "$pid"
        rc=$?
        flock -u "$fd"
        exit "$rc"
      fi
      exec {fd}>&-
    done
    reason="all $slots slots busy"
  fi
  [ "$reason" = "$waited" ] || note "waiting: $reason"
  waited=$reason
  sleep 10
done
