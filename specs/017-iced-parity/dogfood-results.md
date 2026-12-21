# Dogfood Parity Check Results: iced on ali-desktop (spec 017 T058)

Results for [dogfood-check.md](dogfood-check.md). The check runs in two parts, at times
Alison picked: chat first, the call part later with a peer.

## Run

| | |
|---|---|
| Binary | `photon-iced-5b5308bb0`, from `scripts/build-iced-release.sh` |
| Commit | `5b5308bb00ae1b3ae22716364c82562d02f05e9e` (main) |
| Machine | ali-desktop, niri (Wayland), Vulkan on RADV |
| Chat part | 2026-12-21T10:59Z to 11:02Z, Alison driving, her own account |
| Call part | 2026-12-21T11:02:29Z to 11:09:18Z in the same iced, peer on her phone; iced closed 11:11:07Z |

Bevy Photon was closed before iced started, so the two clients never shared the store.
The binary ran under `nix develop`: started from a plain shell it panics with
`NoWaylandLib`, which PR #894 fixes.

## Chat part: pass

Alison's verdict, 2026-12-21T11:01Z: "all functionality seems to work, it is ugly but we
will fix that".

- Every chat and timeline item she tried worked. The log shows the session restored from
  the keyring with no SSO prompt, rooms opening, the emoji picker, a pasted picture removed
  and pasted again, the picture sent, and messages deleted.
- The look is not at parity with Bevy yet. That is styling work, not a failure of a
  function on this list.
- Items not tried in this run (no line in the log and none reported): network change and
  the sync-lost banner (6, 7), offline send and retry (26), invites (17), and create room
  or DM (18, 19).

## Log findings

The log is private; lines below are redacted.

1. **A delete failed once on an expired token.** At 11:01:13Z a redaction got
   `401 M_UNKNOWN_TOKEN "Token is not active"`. The client refreshed and saved the access
   token 0.2 s later, and the next delete at 11:01:18Z went through. So the refresh
   worked, but the request that hit the expired token was not retried after it: the user
   sees one failed delete. Another refresh had run at 11:01:08Z, 5 s earlier.
2. **Undecryptable history in one room.** 8 `Can't find the room key to decrypt the event`
   warnings, all for one Megolm session (message indexes 0 to 3), and 4 "failed to
   redecrypt" warnings at session restore. These are old events whose keys this device
   never got; the same history fails in Bevy, so this is not an iced fault.
3. **The same token problem hit once more during the call.** At 11:06:29Z two requests
   got the same 401 and were not retried. Nothing visible broke in the call.
4. No panics. The three 401s above are the only `ERROR` lines in the whole run.

## Measurements (SC-005)

From `scripts/measure-footprint.sh`, sampling every 10 s from 11:02:08Z until iced
closed. Alison started the call 20 s in, so there is no 10-minute idle run.

| Window | CPU (one core) | RSS |
|---|---|---|
| Idle before the call, 11:02:08Z to 11:02:28Z | 0.9% | 392 MiB |
| In the call, 11:02:38Z to 11:09:09Z | 70% | up to 499 MiB |
| Idle after leaving, 11:09:19Z to 11:10:49Z | 0.9% | 460 MiB |

- **Idle RSS fails SC-005**: about 392 MiB against the 150 MB target, and CPU at 0.9%
  against 0.5%. Both idle windows are short, so treat them as a first reading.
- **In-call RSS fails SC-005**: up to 499 MiB against 300 MB, with one remote camera rather
  than two. CPU at 70% covers camera encode, decode, two screen shares and share audio.
- **About 68 MiB is not given back** after leaving: RSS stays at 460 MiB.
- GPU use was not measured.

## Call part: pass

Alison drove the call in the release iced. The peer was her phone in the same room.
She confirmed each step in the project chat as she went.

| Time (UTC) | Step | Result |
|---|---|---|
| 11:02:29 | Join | Membership sent, LiveKit connected, E2EE on. The delegated SFU grant returned 404 and the legacy grant worked. |
| 11:02:31 | Own camera | H264 through VAAPI, about 29 fps over the call. |
| 11:04:02 | Peer joins | Key arrived, first frame decrypted in 44 ms. The peer left after 4 s and rejoined at 11:04:28; first frame in 1 ms. |
| 11:04:56 | Audio both ways | "I can hear and it can hear me". |
| 11:05:12 | Video both ways | "I can see its webcam and it can see mine too". |
| 11:05:39 to 11:06:32 | Mic mute and unmute, camera off and on | Tracks unpublished and republished cleanly. |
| 11:06:39 to 11:06:55 | Share a window | Portal picker, GPU encode at 1920x1058, keyframe requests answered, clean stop. |
| 11:07:17 | Share a window with audio | App-only audio from the shared window; Alison: "sharing audio works". |
| 11:08:36 | Shared app replaced its audio stream | iced followed the app to its new stream in 256 ms; audio kept going. |
| 11:09:18 | Leave | Share, camera and mic stopped; leave membership sent; no errors. |

Final call counters: 5,010 of 5,017 inbound video frames decrypted (7 failed at a join),
no packet loss, no reconnects, screen shares at 11 fps on average.

Not tried: Bevy as the peer, the device picker mid-call (62), grid and focused views (65),
the tile menu (66), the other side sharing (67), a whole-screen share (68 covered a window
only), OBS (WHIP) share (70), and the watch party items (74 to 79).

## Call findings

Ranked by what a user would notice first.

1. **Own camera is not mirrored.** Alison: "my webcam image looks flipped horizontally".
   Bevy mirrors the own camera tile; iced draws it as sent.
2. **Post-join decrypt failures.** At each peer join a few frames fail to decrypt
   (`no_key` for 3 audio frames, 7 video frames `bad_key`) until the new key lands.
   One key at index 1 arrived as 16 bytes rather than 32.
3. **OBS virtual camera fails.** Opening it gives `set output format: -22`; iced falls
   back to the next camera. Seen at the start and at each camera restart.
4. **The mic warns on silence.** `only zero samples` repeats while the mic is open and the
   room is quiet (the input goes through a noise gate). Audio worked, so this is noise in
   the log, not a fault.
5. **Diagnostics counters are wrong.** `inbound_audio frames_received` stays 0 although
   audio played, and `keys_sent` and `keys_received` stay 0 although keys were exchanged.
6. **A stopped share keeps reporting.** After a share stops, its `outbound_video` line
   keeps printing every 10 s, and each later share adds another line.
7. **Own changes are logged as a join.** iced logs "participant joined" for its own
   participant on every own track change.
8. **`set output format: -22` after a share ends.** The screencast capture tries the next
   source after the portal node is removed, which logs a warning for nothing.
9. **Delegated SFU grant 404.** The call fell back to the legacy grant, which worked.
