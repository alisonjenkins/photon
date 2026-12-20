# Dogfood Parity Check: iced on ali-desktop (spec 017 T058)

T058 is a checkpoint, not a PR and not the switch: Alison runs iced as her chat and call
client for a session, and the results are posted. It needs Phases 3 and 5 merged. Switching
from Bevy waits for full parity (Alison, 2026-12-18).

This list is the chat and call part of the acceptance list (spec SC-004), one line per
parity matrix row that a person can try, plus the SC-005 measurements, then the chat and
call items of the exploratory testing plan (2026-12-03) that the rows do not already cover.
Row numbers are the parity matrix's. A row still marked **–** in the matrix when the check runs is recorded as
**not built**, not as a failure.

## Before the check

1. Build release iced from `main`: `scripts/build-iced-release.sh`. It prints the binary's
   path and the commit it was built from; note both in the results.
2. Close Bevy Photon, so both clients do not hold the same store at once.
3. Have a second person or device ready for the calls: one in Element Call, one in Bevy
   Photon on another machine or account.
4. Start iced with no flags: `RUST_LOG=info <binary> 2> iced-dogfood.log`. The log is
   private: share only redacted lines.

## Session

- [ ] (3) iced starts with no flags and restores the saved account from the keyring and
      store, with no sign-in screen and no test account file.
- [ ] (7) Network change (unplug or switch Wi-Fi for 10 s): sync resumes without a restart.
- [ ] (6) Sync-lost banner shows while offline and its retry works.

## Rooms and navigation

- [ ] (10, 11) Room list order, unread badges and mention counts match Bevy.
- [ ] (12) Room pictures show (after #745 lands).
- [ ] (13) A room with a live call shows who is in it on its row.
- [ ] (14) Spaces rail: People, Home and each space filter the list; badges match.
- [ ] (15) Ctrl+K opens the room switcher; typing and Enter open a room.
- [ ] (16) Next and previous room keys step through the list.
- [ ] (17) Accept and decline an invite.
- [ ] (18, 19) Create a room; start a DM.
- [ ] (20, 21) Resize panels, hide the room list, and a narrow window shows the rooms drawer.

## Timeline

- [ ] (22) Messages show sender, time and body in a busy room and a quiet one.
- [ ] (23, 24) Day dividers; joins and room setup notices fold.
- [ ] (25) A call row shows with Join, and Join joins.
- [ ] (26) With networking off, a sent message shows sending, then not sent; it sends on
      retry once the network is back.
- [ ] (27, 28) The "New messages" line and count; the room is marked read while reading,
      and not while the window is unfocused.
- [ ] (29) Scrolling up loads older history and keeps the place.
- [ ] (30) Who is typing shows when the other side types, and clears when they stop.
- [ ] (32, 33, 35) Mentions are lit; quoted replies show the quoted line; edits show edited.
- [ ] (34) Reaction chips show counts; pressing one toggles it.
- [ ] (36) Sender pictures show.
- [ ] (37) Text can be selected and copied.
- [ ] (38, 39) Links open in the browser; a matrix.to link opens the room; copy permalink.
- [ ] (40) The hover bar's react, reply, thread and more all work.
- [ ] (41) A sync failure shows its notice on the timeline.

## Composer and message actions

- [ ] (42) A draft is kept per room and per thread across room switches and a restart.
- [ ] (43, 50) Send text; the other side sees typing notices.
- [ ] (44) IME input (compose key or an input method), selection and paste work.
- [ ] (45) @ opens the mention picker; the pick sends a working mention.
- [ ] (46) Reply to a message.
- [ ] (47) Edit a message, and Up in an empty composer edits the last one.
- [ ] (48) Delete a message, after the question.
- [ ] (49) The emoji picker: search, each section tab, recent; Enter and a click react.
- [ ] (51) Open a thread, read it, answer it, close it.
- [ ] (52) Attach a file through the file chooser.
- [ ] (53) Paste a picture, see the preview, send it.
- [ ] (54, 55) Pictures show in messages; the viewer opens and zooms.
- [ ] (56) Save a file to Downloads and open it.

## Calls (once with Element Call, once with Bevy)

- [ ] (57, 73) The call status line and the open room's call presence are right before,
      during and after the call.
- [ ] (58) Join a room's call and leave it; the other side sees both within 5 s.
- [ ] (59, 60) Remote camera shows, smooth, both ways.
- [ ] (61) Control bar: mic, camera, share, share audio and leave each do what they say.
- [ ] (62) The device picker switches mic and camera mid-call.
- [ ] (63) Name pills, mute badges and the speaking glow follow who talks and who is muted.
- [ ] (64) A person with no camera shows as an avatar card.
- [ ] (65) Grid and focused speaker views switch.
- [ ] (66) Tile menu: per-person volume changes only that person; mute for me works.
- [ ] (67) When the other side shares, "X is sharing, Watch" shows, and Watch opens it.
- [ ] (68) Share a screen, then a single window, through the portal.
- [ ] (69) Share audio: the other side hears the shared app, not the mic; following the
      active tab keeps the audio when the browser tab changes.
- [ ] (70) Share from OBS (WHIP).
- [ ] (71) The what's-being-shared indicator shows while sharing.
- [ ] (72) Media that cannot be shown gets its notice, not a black tile.

## Watch party (if built by then)

- [ ] (74, 75, 76) While watching a share, chat folds, new messages arrive as cards, and the
      controls step aside when the mouse rests.
- [ ] (77, 78, 79) Zoom into the share; pop it out; full screen it.

## Measurements (SC-005)

Take the pid of the release iced (`pgrep -x photon-iced`) and run
`scripts/measure-footprint.sh <pid> <seconds>`, which prints CSV.

- [ ] Signed in and idle with about 200 rooms for 10 minutes: RSS under 150 MB, CPU under
      0.5% (utime plus stime ticks over the run, divided by `getconf CLK_TCK` and the
      seconds).
- [ ] In a call with two remote cameras for 10 minutes: RSS under 300 MB.
- [ ] For both runs, also note GPU use (`nvtop` or `radeontop`) and, on a laptop, battery
      draw, beside Bevy's numbers for the same runs.

## Exploratory plan items (2026-12-03)

From the exploratory testing plan's chat and call sections, adapted for iced: "the app" is
the binary from `scripts/build-iced-release.sh`. Items marked **(with Alison)** need a
second device or peer, a LiveKit restart or a blocked lk-jwt; run them only with her OK, at
a time she picks. No item here is run while preparing the check.

### Chat, timeline, UI

- [ ] Alt+Down steps through 10 rooms in order, without a stall.
- [ ] A draft stays in its room while a thread is open, and the thread's draft stays in the
      thread.
- [ ] Up-arrow edit, then switch rooms: the edit is kept or dropped as the composer says,
      never sent by accident.
- [ ] Paste a screenshot into a thread; it sends to the thread, not the room.
- [ ] Pictures load without moving the mouse over them.
- [ ] Every message action (react, reply, thread, edit, delete, copy link) by keyboard only.
- [ ] Scroll back 10 pages; note RSS and CPU before and after.
- [ ] A thread with 50+ replies opens, scrolls and answers.
- [ ] A picture with a caption: both show; Save puts it in Downloads; Open opens it.
- [ ] Two rooms with the same name are told apart in the list and the switcher.
- [ ] Long, emoji-only and right-to-left messages wrap and draw right.
- [ ] After a network loss, the read receipt still lands once back online.

### Sign-in, tokens, call membership

- [ ] Idle 15 minutes, then join a call: no stale-token failure.
- [ ] Restart the app: no SSO prompt.
- [ ] Suspend the PC 30 minutes, resume: sync and calls recover.
- [ ] kill -9 the app while the room list loads; restart is clean.
- [ ] Bring a VPN up mid-call; the call carries on or rejoins by itself.
- [ ] **(with Alison)** A new device of hers joins the same call.
- [ ] **(with Alison)** A 4-hour call.
- [ ] **(with Alison)** Block lk-jwt; the app says so and recovers when unblocked.
- [ ] **(with Alison)** A peer on a different homeserver joins.

### Calls: joining, hearing, seeing

All **(with Alison)**: they need a peer.

- [ ] Join with the peer's camera on, 5 times; picture and sound every time.
- [ ] The peer leaves and rejoins within about 2 s; the peer reloads.
- [ ] Leave and rejoin within 5 s, and again after 10 s.
- [ ] kill -9 the app mid-call, then rejoin.
- [ ] A peer with a brand-new login joins.
- [ ] Networking or VPN off for 10 s mid-call.
- [ ] Restart LiveKit mid-call.
- [ ] A 1080p share with 3 or more people.
- [ ] Camera and mute toggles during a rejoin.
- [ ] Two of her own devices in one call.

### Call encryption and audio devices

All **(with Alison)**: they need a peer, and they make sound.

- [ ] The peer reloads; keys are re-shared and their media comes back.
- [ ] Three-way call: keys swap when one person leaves and rejoins.
- [ ] `nmcli networking off`, then on, mid-call.
- [ ] No output device at all; the app still joins and says so.
- [ ] Unplug the mic mid-call; plug it back.
- [ ] Change the default device mid-call; the call follows it.
- [ ] Toggle mute rapidly; the final state is right on both ends.
- [ ] Afterwards, check the Loki queries for errors during the run.

## Results

Post one line per item: pass, fail (what happened), or not built. Add the commit, the
measurement CSVs' summary, and any redacted log lines for failures. Do not tick tasks.md
or the parity matrix from this list; the lane that owns them does.
