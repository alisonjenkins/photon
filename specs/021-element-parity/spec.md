# Feature Specification: Parity with Element

**Feature Branch**: `spec/021-element-parity`

**Created**: 2026-12-22

**Status**: Accepted (Alison, 2026-12-22: "Start, iced only")

**Input**: Alison, 2026-12-22: "please audit the latest Element code and look for features it has
that we do not and create a plan to bring us up to parity." The audit is
https://claude.ai/artifact/NUn3zwdPWyLKs4NNrafSDF; its 58 gaps are in [parity.md](parity.md).

Spec 015 already describes much of the list and is still its spec. This one adds the stories no
spec covers, one table for all 58, and the order.

## Decisions

- **Desktop client only** (Alison, 2026-12-22). New features are built in `photon-iced`. Bevy is
  the VR GUI and may decline them with `VrOnly`. Its flat views stay until the hosted browser copy
  moves to iced (spec 017, T075).
- **The compiler is the todo list** (Alison, 2026-12-22). Logic goes in `photon-core` behind a
  `photon-api` trait. Every core call a user asks for names its `UserAction`, and `photon-iced`
  does not build while it declines an action or leaves an area undrawn. So a branch adds the
  action first, and its build errors list the screens still to draw. The core call and its iced
  screen land in the same PR.
- **Left out**: the list at the end of [parity.md](parity.md).
- Spec 015's fixed decisions apply here too: event driven, nothing new drawn while idle, pure
  Rust preferred, remote media decoded only in the sandbox.

## User Scenarios & Testing *(mandatory)*

Each story is tested against Element Web or Element Call in both directions where it touches the
protocol. The phase of each part is in [parity.md](parity.md).

### S1 - Call options (C6, C8 to C11)

1. **Given** a room, **When** I start a voice call, **Then** my camera stays off and Element Call
   shows it as a voice call.
2. **Given** a call on a slow connection, **When** I turn on low bandwidth, **Then** other
   people's cameras stop arriving and mine is sent small, while audio and a watched share go on.
3. **Given** the call settings, **When** I choose a resolution, frame rate, bitrate or codec for
   the camera or the share, **Then** the next publish uses it, and a value this machine cannot
   encode is not offered.
4. **Given** a call, **When** I pop it out, **Then** a small window shows who speaks with mute and
   leave, and closing it does not end the call.
5. **Given** a room whose people use Matrix 2.0 calls (sticky events), **When** I join, **Then** we
   see and hear each other; the older membership stays the default while Element Call's does.

### S2 - Calls that connect and end cleanly (C2, C3; blockers)

1. **Given** a call with people whose homeserver uses another media server, **When** I join,
   **Then** I see and hear everyone, publishing to one server and subscribing on each.
2. **Given** one of those servers fails, **Then** only its people drop out, and the call says so.
3. **Given** I am in a call, **When** Photon is killed or loses its network, **Then** others see
   me leave within a minute, by a delayed leave the homeserver sends for me.
4. **Given** a homeserver without delayed events, **Then** the call works as it does today.

### S3 - Failed messages (M2; blocker)

1. **Given** a message that could not be sent, **Then** its row says why and offers Retry and
   Delete.
2. **When** I press Retry, **Then** it is sent once, in its place in the order I wrote them.
3. **When** I press Delete, **Then** it is gone here and was never sent. Both still work after a
   restart, and for files.

### S4 - Threads list and edit history (M3, M5)

1. **Given** a room with threads, **When** I open Threads, **Then** I see each with its newest
   reply and unread mark, and can show only those I took part in.
2. **Given** an edited message, **When** I press "edited", **Then** I see each version with its
   time.

### S5 - Sending files and voice (M6, M12, M18)

1. **When** I drop files on a room, **Then** a card shows them all, with a caption field, and
   sends them in order.
2. **When** I record a voice message, **Then** I can listen to it, send it or throw it away, and
   Element shows it as a voice message with its waveform.
3. **Given** a photo with location data, **When** I send it, **Then** the location is removed
   unless I turned that off.

### S6 - Trust warnings (M14, A4)

1. **Given** a message from a device its owner has not verified, or whose sender cannot be
   confirmed, **Then** its row carries a mark that says which.
2. **Given** a person's identity changed, **Then** the room says so and offers to verify them;
   if I had verified them, sending waits until I confirm or withdraw that.

### S7 - Typing help and polls (M9, M15)

1. **When** I type `:` or `#` and a few letters, **Then** matching emoji or rooms are offered as
   people are for `@`.
2. **When** I type `/`, **Then** the commands I may use here are offered; an unknown one is not
   sent as a message without asking.
3. **When** I create a poll, **Then** Element shows it, people vote, and I can end it.

### S8 - Looking back (M17, M19, M20)

1. **Given** a room, **When** I open Files, **Then** I see its pictures and files, newest first,
   and can step between pictures.
2. **When** I export a chat, **Then** I choose the range and format and get a file that opens
   without Photon; I can stop it, and it warns that the export is not encrypted.
3. **When** I pick a date, **Then** the timeline opens there and can go back to now.

### S9 - Unwanted contact (R9)

1. **When** I ignore someone, **Then** their messages and invites disappear everywhere I am
   signed in, and I can undo it in Settings.
2. **Given** "Block invites" is on, **Then** new invites are refused.
3. **Given** "Hide media from people I don't share a chat with", **Then** their pictures show as a
   press-to-show card and are not fetched before that.

### S10 - Room administration (R10, R11, R13)

1. **Given** I have the power, **When** I open a room's settings, **Then** I can set who may join,
   who can read history, its addresses, its directory listing and the power each action needs;
   without the power the same page is read-only.
2. **Given** an upgraded room, **Then** its notice opens the new room.
3. **Given** a room that takes requests, **When** I ask to join, **Then** its admins can accept or
   refuse, and I see the answer.

### S11 - Spaces and filters (R6, R12)

1. **When** I create a space, **Then** I can add, remove and order its rooms and invite people.
2. **Given** the room list, **When** I pick Unread, People, Favourites or Mentions, **Then** only
   those show, and the choice is kept.

### S12 - Recovering an account (A3, A7)

1. **Given** I lost my recovery key and my other devices, **When** I reset my identity, **Then**
   I am told what I lose, confirm with the server, and end up verified with a new key.
2. **When** I change my recovery key or export my room keys to a file, **Then** Element can use
   the result.
3. **Given** the server manages accounts on a web page, **Then** password, email and closing the
   account link to it.

### S13 - Part of the desktop (D4, D5)

1. **Given** the tray setting, **When** I close the window, **Then** Photon stays in the tray with
   an unread mark, and can start at login.
2. **When** I open a `matrix:` link in another app, **Then** Photon shows that room or person.
3. **Given** a new release, **Then** Photon says so; it installs nothing without being asked.
4. **When** I misspell a word, **Then** it is underlined with suggestions, checked on this
   machine.

### S14 - Appearance (D2, D7)

1. I can choose a light look, a compact layout, a 12 or 24 hour clock, and whether joins and
   leaves show.

### Edge Cases

- The homeserver lacks a feature (delayed events, authenticated media, QR sign-in, reporting): the
  control is not shown, or says why, and nothing else breaks.
- An action the user has no power for is shown disabled with the reason, or not at all, by the
  core's capability types; a GUI never works powers out itself.
- A room is left, or the session ends, while one of its panels or dialogs is open: it closes.

## Requirements *(mandatory)*

- **FR-001**: Every row of [parity.md](parity.md) MUST end **done**, or move to "Left out" with a
  reason Alison agreed to.
- **FR-002**: Every feature's logic MUST be in `photon-core` behind a `photon-api` trait, with a
  `UserAction` for each thing a user asks, and MUST NOT be repeated in a GUI crate.
- **FR-003**: `photon-iced` MUST fail to build while it declines a `UserAction` or leaves an area
  of the contract undrawn, and `photon-api`'s tests MUST fail for a core call that names no action.
- **FR-004**: A row MUST NOT be marked done before it was checked against Element.
- **FR-005**: Settings Matrix keeps on the server (notification modes, ignored people, media
  previews, marked unread, favourites) MUST use the events Element uses, so both agree.
- **FR-006**: Nothing here may add work while idle.

## Success Criteria *(mandatory)*

- **SC-001**: After Phase 1, Alison and her friends use Photon for a week as their only client on
  desktop without opening Element to ring someone, invite, leave, find or join.
- **SC-002**: A call between people on two homeservers connects in both directions.
- **SC-003**: Adding a core call without its iced screen fails CI, shown by the check's own tests.
- **SC-004**: Every row of parity.md is done or left out by agreement.

## Assumptions

- Alison's homeserver is a current Synapse with MAS. Whether it allows delayed events is checked
  before C3 starts. C2 needs a second homeserver with its own media server, which `test-env` can
  provide.
- Element X is not covered by the survey.
