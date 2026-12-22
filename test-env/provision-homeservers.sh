#!/usr/bin/env bash
# Create one participant on each of the two test homeservers and an encrypted call room on the
# first that both are in. Needs docker-compose.far.yml's stack up.
#
# Prints a JSON blob: the room id, and each participant's homeserver, user name and password.
# The accounts exist only on these throwaway homeservers. Idempotent apart from the room, which
# is new each time.
set -euo pipefail

NEAR="${NEAR:-http://localhost:8008}"
FAR="${FAR:-http://localhost:8009}"
PASSWORD=test-password-span

field() { python3 -c 'import sys,json; print(json.load(sys.stdin)[sys.argv[1]])' "$1"; }

# account <homeserver> <user>: prints an access token.
account() {
    local body
    body=$(curl -s -X POST "$1/_matrix/client/v3/register" -H 'Content-Type: application/json' \
        -d "{\"username\":\"$2\",\"password\":\"$PASSWORD\",\"auth\":{\"type\":\"m.login.dummy\"}}")
    if grep -q M_USER_IN_USE <<<"$body"; then
        body=$(curl -s -X POST "$1/_matrix/client/v3/login" -H 'Content-Type: application/json' \
            -d "{\"type\":\"m.login.password\",\"identifier\":{\"type\":\"m.id.user\",\"user\":\"$2\"},\"password\":\"$PASSWORD\"}")
    fi
    field access_token <<<"$body"
}

near_token=$(account "$NEAR" spannear)
far_token=$(account "$FAR" spanfar)

# Encrypted, and open to every member's call membership: see provision.sh for why both.
room=$(curl -sf -X POST "$NEAR/_matrix/client/v3/createRoom" \
    -H "Authorization: Bearer $near_token" -H 'Content-Type: application/json' \
    -d '{"preset":"public_chat","name":"Photon call across homeservers",
         "initial_state":[{"type":"m.room.encryption","state_key":"",
                           "content":{"algorithm":"m.megolm.v1.aes-sha2"}}],
         "power_level_content_override":{"events":{
           "org.matrix.msc3401.call.member":0,"m.call.member":0,"m.rtc.member":0}}}' \
    | field room_id)

# The join goes over federation, so this fails if the homeservers cannot reach each other.
curl -sf -o /dev/null -X POST "$FAR/_matrix/client/v3/join/$room?server_name=localhost" \
    -H "Authorization: Bearer $far_token" -H 'Content-Type: application/json' -d '{}'

python3 - "$room" "$NEAR" "$FAR" "$PASSWORD" <<'PY'
import json, sys
room, near, far, password = sys.argv[1:]
print(json.dumps({
    "room_id": room,
    "near": {"homeserver": near, "user": "spannear", "password": password},
    "far": {"homeserver": far, "user": "spanfar", "password": password},
}, indent=2))
PY
