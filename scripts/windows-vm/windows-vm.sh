#!/usr/bin/env bash
# A Windows 10 machine for testing Photon, with no window, no sound and, unless
# asked for, no network: `build` installs it once from a Windows disc image, `run` starts a
# throwaway copy that does one job on its own desktop and turns itself off.
#
# Usage: windows-vm.sh build <windows.iso>
#        windows-vm.sh run <payload-dir> <results-dir>
#
# The payload directory holds a job.ps1 and whatever it needs. The job finds the
# payload in its working directory and writes files to $env:PHOTON_RESULTS; they
# come back in <results-dir> with job.log, job.err and a screenshot taken from
# outside every few seconds. `run` exits with the job's own status, 124 if it ran
# out of time and 125 if the machine never reported one.
#
# Env: WINDOWS_VM_DIR      where the installed machine lives (default
#                          $XDG_DATA_HOME/photon-windows-vm; about 15 GB)
#      WINDOWS_VM_TIMEOUT  seconds a run may take (default 900)
#      WINDOWS_VM_RAM      memory in MiB (default 6144)
#      WINDOWS_VM_CPUS     processors (default 8)
#      WINDOWS_VM_NIC      QEMU's -nic argument for `run` (default none). A user
#                          network reaches this whole machine and the internet, so
#                          fence it in: see scripts/windows-call-test.sh
set -euo pipefail

here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
vm_dir=${WINDOWS_VM_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/photon-windows-vm}
run_timeout=${WINDOWS_VM_TIMEOUT:-900}
# An install takes ~10 min here; this only ends one that is stuck on a question.
install_timeout=3600
ram=${WINDOWS_VM_RAM:-6144}
cpus=${WINDOWS_VM_CPUS:-8}
nic=none
# Room on the stick beyond the payload, for what the job writes back.
results_mb=512

log() { printf '%s %s\n' "$(date -u +%FT%TZ)" "$*" >&2; }
die() { log "$*"; exit 2; }

need() {
  local tool
  for tool in qemu-system-x86_64 qemu-img mformat mcopy; do
    command -v "$tool" >/dev/null || die "missing tool: $tool"
  done
  [ -w /dev/kvm ] || die "/dev/kvm is not writable: the machine would be far too slow without it"
}

# make_stick <image> <dir>: a FAT32 stick holding the directory's files.
make_stick() {
  local image=$1 dir=$2 mb
  mb=$(($(du -sm --apparent-size "$dir" | cut -f1) + results_mb))
  rm -f "$image"
  truncate -s "${mb}M" "$image"
  mformat -i "$image" -F -v PHOTONJOB ::
  mcopy -i "$image" -s "$dir"/* ::/
}

# tell <fd> <command>: a QEMU monitor command; the machine may be gone already.
tell() { { printf '%s\n' "$2" >&"$1"; } 2>/dev/null || true; }

# boot <disk> <vars> <stick> <screens-dir> <timeout> [qemu args...]
# The arguments must attach the drive called "stick".
# Returns 0 when Windows turned itself off, 124 when time ran out.
boot() {
  local disk=$1 vars=$2 stick=$3 screens=$4 limit=$5 qemu_share status=0 start shot=0
  shift 5
  qemu_share=$(dirname "$(dirname "$(readlink -f "$(command -v qemu-system-x86_64)")")")/share/qemu
  # shellcheck disable=SC2054 # the commas belong to QEMU
  local args=(
    -name photon-windows -machine q35 -accel kvm -m "$ram" -smp "$cpus,sockets=1"
    -cpu host,hv_relaxed,hv_spinlocks=0x1fff,hv_vapic,hv_time,hv_vpindex,hv_synic,hv_stimer
    -rtc base=utc
    -drive "if=pflash,format=raw,unit=0,readonly=on,file=$qemu_share/edk2-x86_64-code.fd"
    -drive "if=pflash,format=raw,unit=1,file=$vars"
    # Every device here has its driver in Windows itself, so none needs installing.
    -drive "if=none,id=disk,format=qcow2,cache=unsafe,discard=unmap,file=$disk"
    -device nvme,drive=disk,serial=photon,bootindex=1
    -drive "if=none,id=stick,format=raw,file=$stick"
    -audiodev none,id=silent -device ich9-intel-hda -device hda-duplex,audiodev=silent
    -nic "$nic" -display none -device VGA,edid=on,xres=1280,yres=800
    -monitor stdio
  )
  mkdir -p "$screens"
  # A library path set for another program breaks QEMU's own.
  coproc QEMU { exec env -u LD_LIBRARY_PATH nice qemu-system-x86_64 "${args[@]}" "$@" 2>"$screens/qemu.err" >"$screens/monitor.log"; }
  local pid=$QEMU_PID to=${QEMU[1]}
  # shellcheck disable=SC2064 # the pid is wanted as it is now
  trap "kill $pid 2>/dev/null || true" EXIT
  start=$SECONDS
  while kill -0 "$pid" 2>/dev/null; do
    if ((SECONDS - start >= limit)); then
      log "event=timeout seconds=$limit"
      status=124
      kill "$pid" 2>/dev/null || true
      break
    fi
    # The disc asks for a key before it will start; harmless at any other boot.
    if ((SECONDS - start < ${press_key_for:-0})); then
      tell "$to" "sendkey ret"
      sleep 1
      continue
    fi
    tell "$to" "screendump $screens/$(printf '%04d' "$shot").png -f png"
    shot=$((shot + 1))
    sleep "${shot_every:-5}"
  done
  wait "$pid" 2>/dev/null || { [ "$status" -ne 0 ] || { log "event=qemu_failed"; cat "$screens/qemu.err" >&2; status=125; }; }
  trap - EXIT
  return "$status"
}

# take_results <stick> <dir>: copies the results out and prints the job's status.
take_results() {
  local stick=$1 dir=$2
  mcopy -i "$stick" -s -n -o '::/results/*' "$dir/" 2>/dev/null || true
  if [ -s "$dir/exit" ]; then cat "$dir/exit"; else echo 125; fi
}

build() {
  local iso=$1 work job status=0
  [ -r "$iso" ] || die "cannot read the disc image: $iso"
  [ ! -e "$vm_dir/base.qcow2" ] || die "already installed: $vm_dir/base.qcow2 (delete it to install again)"
  mkdir -p "$vm_dir"
  work=$vm_dir/install
  rm -rf "$work"
  mkdir -p "$work/files"
  cp "$here"/base/* "$work/files/"
  # cmd.exe misreads labels and blocks in files with Unix line ends.
  sed -i 's/$/\r/' "$work/files/specialize.cmd"
  make_stick "$work/stick.img" "$work/files"
  cp "$(dirname "$(dirname "$(readlink -f "$(command -v qemu-system-x86_64)")")")/share/qemu/edk2-i386-vars.fd" "$work/vars.fd"
  chmod u+w "$work/vars.fd"
  qemu-img create -q -f qcow2 "$work/disk.qcow2" 64G
  log "event=install_start dir=$work"
  # Windows Setup looks for its answers on removable disks.
  press_key_for=20 shot_every=15 boot "$work/disk.qcow2" "$work/vars.fd" "$work/stick.img" "$work/screens" "$install_timeout" \
    -device qemu-xhci -device usb-storage,drive=stick,removable=on \
    -drive "if=none,id=disc,media=cdrom,readonly=on,file=$iso" -device ide-cd,drive=disc,bootindex=2 || status=$?
  mkdir -p "$work/results"
  job=$(take_results "$work/stick.img" "$work/results")
  [ "$status" -eq 0 ] && [ "$job" = 0 ] || die "install failed: machine=$status job=$job; look at $work/screens"
  chmod a-w "$work/disk.qcow2" "$work/vars.fd"
  mv "$work/vars.fd" "$vm_dir/vars.fd"
  mv "$work/disk.qcow2" "$vm_dir/base.qcow2"
  log "event=install_done image=$vm_dir/base.qcow2"
  cat "$work/results/job.log"
}

run() {
  local payload=$1 results=$2 work status=0 job
  [ -r "$payload/job.ps1" ] || die "no job.ps1 in $payload"
  [ -r "$vm_dir/base.qcow2" ] || die "no Windows machine in $vm_dir: run '$0 build <windows.iso>' first"
  nic=${WINDOWS_VM_NIC:-none}
  mkdir -p "$results"
  work=$(mktemp -d "$vm_dir/run.XXXXXX")
  make_stick "$work/stick.img" "$payload"
  cp "$vm_dir/vars.fd" "$work/vars.fd"
  chmod u+w "$work/vars.fd"
  qemu-img create -q -f qcow2 -F qcow2 -b "$vm_dir/base.qcow2" "$work/disk.qcow2"
  log "event=run_start payload=$payload"
  # Not USB: a read from an emulated USB disk now and then goes missing, and Windows waits
  # half a minute or more before it asks again, with the program that needed it frozen.
  boot "$work/disk.qcow2" "$work/vars.fd" "$work/stick.img" "$results/screens" "$run_timeout" \
    -device nvme,drive=stick,serial=photonjob || status=$?
  job=$(take_results "$work/stick.img" "$results")
  rm -rf "$work"
  [ "$status" -eq 0 ] || job=$status
  log "event=run_done status=$job seconds=$SECONDS"
  return "$job"
}

# Writing to a machine that just turned itself off must not end this script.
trap '' PIPE
need
case "${1:-} $#" in
  "build 2") build "$2" ;;
  "run 3") run "$2" "$3" ;;
  *) sed -n '2,/^set -/{/^set -/d;s/^# \{0,1\}//;p}' "$0" >&2; exit 2 ;;
esac
