#!/usr/bin/env bash
# Can two people hold a call with Photon on Windows? Starts the local homeserver and call
# service, builds the client here, runs two of them in the Windows test machine, and exits 0
# only when each decoded the other's microphone and camera. The results folder keeps the logs.
#
# Usage: nix develop .#windows -c scripts/windows-call-test.sh <results-dir>
#
# Needs docker, and the test machine: see scripts/windows-vm/windows-vm.sh.
# Leaves the homeserver running, like the other call tests: `just test-env-down` stops it.
# Env: as scripts/windows-test.sh, and LK_JWT_IMAGE as in test-env/docker-compose.yml
set -euo pipefail

die() { echo "windows-call-test: $*" >&2; exit 2; }

[ $# -eq 1 ] || { echo "usage: $0 <results-dir>" >&2; exit 2; }
for tool in curl docker jq pasta python3; do
  command -v "$tool" >/dev/null || die "missing tool: $tool"
done
mkdir -p "$1"
results=$(cd "$1" && pwd)
here=$(cd "$(dirname "$0")" && pwd)
test_env=$here/../test-env

# The homeserver, the call service's tokens, its signalling, and its media.
tcp=(8008 8090 7880)
signalling=7880
udp=7882

payload=$(mktemp -d "${WINDOWS_TEST_TMP:-$results}/payload.XXXXXX")
trap 'rm -rf -- "$payload"' EXIT

if ! "$here/build-slot.sh" "$results/build.log" "$here/windows-payload.sh" "$payload" call; then
  echo "windows-call-test: the build failed, log=$results/build.log" >&2
  exit 1
fi

"$test_env/configure-synapse.sh" >&2
docker compose -f "$test_env/docker-compose.yml" up -d --wait >&2
# Two rooms, so that the check without media cannot meet anyone from the call before it.
room=$(COUNT=2 "$test_env/provision.sh" | jq -er .room_id)
silent_room=$(COUNT=2 "$test_env/provision.sh" | jq -er .room_id)
# The app finds its room by name, among the rooms of every earlier run.
app_room_name="app call $(date -u +%Y%m%dT%H%M%SZ)"
app_room=$(ROOM_NAME=$app_room_name COUNT=2 "$test_env/provision.sh" | jq -er .room_id)
jq -n --arg room "$room" --arg silent_room "$silent_room" \
  --arg app_room "$app_room" --arg app_room_name "$app_room_name" \
  --argjson signalling "$signalling" --argjson udp "$udp" \
  '{homeserver: "http://localhost:8008", $room, $silent_room, $signalling, $udp,
    app_room: {id: $app_room, name: $app_room_name},
    tcp: ($ARGS.positional | map(tonumber)),
    people: [1, 2 | {user: "tester\(.)", password: "test-password-\(.)"}]}' \
  --args "${tcp[@]}" >"$payload/call.json"

# pasta gives the test machine a network that holds these ports of this machine and nothing
# else: no internet, and none of the other programs listening here.
tcp_list=$(IFS=,; echo "${tcp[*]}")
WINDOWS_VM_NIC=user,model=e1000e pasta --splice-only -t none -u none -T "$tcp_list" -U "$udp" -- \
  "$here/windows-vm/windows-vm.sh" run "$payload" "$results"
