# Feature Specification: Close the Everyday UX Gaps

**Feature Branch**: `spec/015-ux-gaps`

**Created**: 2026-12-14

**Status**: Draft

**Input**: Alison, 2026-12-14: "create a speckit spec for these improvements", after the UX
review of `main` at `af08ed1` ("Photon UX review: gaps and priorities",
https://claude.ai/artifact/GqEFhUKFZtpEwBexiKHsdW). The review found 30 gaps against what
Element, Discord and Slack users expect. Gap numbers from the review are given as (G1) etc.

## Fixed decisions this spec keeps

- The floating islands glass design (direction B) stays; fixes work within it.
- Call UI is event driven: nothing here polls, and an idle window draws nothing new.
- Remote screen shares stay opt-in, with the prominent "X is sharing, Watch" prompt.
- The battery and memory targets (near-zero idle CPU and GPU; 300 MB hard, 150 MB stretch)
  apply to every story. A story that costs idle work or memory must say how much.
- Pure-Rust dependencies are preferred, new `unsafe` is avoided, and remote media is only
  decoded inside the decoder sandbox (spec 010).
- Each story lands as its own small PRs; none waits for another unless listed under
  Dependencies.

## Clarifications

### Session 2026-12-15

- Q: Keep the encrypted-room search index on disk or only in memory? -> A: Either or a
  hybrid, whichever makes sense. Chosen: hybrid, an encrypted on-disk index plus a small
  in-memory cache (FR-014, SC-010).
- Q: Is QR sign-in part of this spec or deferred to the Steam Frame work? -> A: In this
  spec (FR-024, US15, SC-009).

## User Scenarios & Testing *(mandatory)*

Priorities: **P1** blocks friends using Photon as their daily client; **P2** is what users
of the reference apps look for within a week; **P3** is polish.

### User Story 1 - Calls ring (Priority: P1) (G1)

A friend starts a call in a direct chat with me. My Photon plays a ringtone and shows a call
card naming them, with Join and Decline, wherever I am in the app. When I start a call in a
direct chat, their phone or desktop rings in Element X or another current client.

**Why this priority**: A direct call is how friends reach each other. Today Photon's calls
are only a line in the timeline, so calls are missed both ways.

**Independent Test**: Call a Photon user from Element X in a DM, and Element X from Photon;
each side rings and can answer or decline.

**Acceptance Scenarios**:

1. **Given** I am reading another room, **When** someone starts a call in our DM, **Then** a
   call card with their name and avatar, Join and Decline appears, a ringtone plays, and a
   desktop notification is shown if the window is not focused.
2. **Given** the call card is showing, **When** I press Decline, **Then** the ringing stops
   on all my devices and the caller's client is told the call was declined.
3. **Given** nobody answers, **When** the ring time runs out, **Then** the card goes away and
   a missed call shows in the DM and the room list.
4. **Given** I start a call in a DM, **When** the other person uses a current MatrixRTC
   client, **Then** their client rings.
5. **Given** a group room, **When** someone starts a call, **Then** I get a notification
   without a ringtone (no ringing in groups).

---

### User Story 2 - Manage a room I am in (Priority: P1) (G2, G19)

From the room header I open a room card that shows the room's name, topic, picture,
encryption state and members. I can invite someone, leave the room, and, if I have the
right, change the name, topic and picture.

**Why this priority**: Today a room cannot be left, nobody can be added after it is made,
and there is no way to see who is in it.

**Independent Test**: Join a room, see its members, invite a friend, rename it as admin,
then leave it; the room disappears from the list.

**Acceptance Scenarios**:

1. **Given** a room is open, **When** I look at the header, **Then** I see its topic, member
   count with a few avatars, and whether it is encrypted.
2. **Given** the room card is open, **When** I choose Leave and confirm, **Then** I leave
   the room and it leaves the room list; a DM or last-admin case warns first.
3. **Given** the room card, **When** I choose Invite and pick a person, **Then** they are
   invited and shown as invited in the member list.
4. **Given** I lack the power to rename, **When** I open the card, **Then** the name and
   topic are read-only, not hidden.

---

### User Story 3 - Formatted messages (Priority: P1) (G3)

Bold, italics, inline code, code blocks, quotes, lists, links and spoilers sent from other
clients look formatted in Photon. When I type Markdown, it is sent formatted, so other
clients show it formatted too.

**Why this priority**: Messages from Element users arrive flat, and Markdown typed by habit
is sent as raw symbols.

**Independent Test**: Send a message with each format from Element Web and from Photon;
both clients show the same formatting.

**Acceptance Scenarios**:

1. **Given** a message with a fenced code block, **When** it shows in the timeline,
   **Then** the code is in a monospace block that keeps its line breaks and can be copied.
2. **Given** I type `**bold**` and send, **Then** the message has a formatted body and a
   plain-text fallback, and Element shows it bold.
3. **Given** a message with HTML outside the allowed set (scripts, styles, images from other
   hosts), **When** it shows, **Then** that part is dropped or shown as plain text.
4. **Given** a spoiler, **When** it shows, **Then** it is hidden until pressed.

---

### User Story 4 - Find people and rooms by name (Priority: P1) (G4, G5)

I find a friend by typing their name, not their full Matrix ID. I can join a room from a
`#room:server` address or a `matrix.to` link, browse public rooms, and see the rooms of a
space I have not joined yet.

**Why this priority**: Friends rarely know each other's full IDs, and today a linked room
can only be joined from another client.

**Independent Test**: Start a DM by typing part of a friend's name; join a public room from
its link; join an unjoined room from a space.

**Acceptance Scenarios**:

1. **Given** the Start chat or Invite field, **When** I type part of a name, **Then**
   matching people from the server's user directory appear with avatars as I type.
2. **Given** a link to a room I am not in, **When** I press it, **Then** a card previews the
   room (name, topic, member count) with Join.
3. **Given** a space, **When** I open it in the rail, **Then** its rooms I have not joined
   show greyed with Join.
4. **Given** the rail's "+", **When** I choose Explore, **Then** I can search the server's
   public room directory and join a room.

---

### User Story 5 - Check my microphone and camera before a call (Priority: P1) (G6)

Before joining, I can pick my microphone, camera and speaker, see my microphone's level and
a preview of my camera, and those choices are used when I join.

**Why this priority**: People find out their microphone is wrong only after joining.

**Independent Test**: With no call running, open Settings, Calls, pick a device, speak and
see the meter move; join a call and the chosen device is used.

**Acceptance Scenarios**:

1. **Given** no call, **When** I open Settings, Calls, **Then** I can choose microphone,
   camera and speaker, with a live level meter and a camera preview.
2. **Given** I press Join, **When** the pre-join card is on, **Then** it shows the same
   checks with Join and a "don't show again" switch.
3. **Given** the settings screen closes, **Then** the meter and preview stop and release the
   devices at once.

---

### User Story 6 - Touch and headset pointing (Priority: P1) (G7)

On a touch screen or a phone, I can tap, scroll, and long-press for message actions and a
call tile's menu. On the Steam Frame, I can point at the flat window with a controller.

**Why this priority**: Phones and the Steam Frame are stated targets; today only mouse and
keyboard work.

**Independent Test**: On a touch screen, open a room, scroll, react to a message and open a
tile menu without a mouse.

**Acceptance Scenarios**:

1. **Given** a touch screen, **When** I tap a room, a button or a field, **Then** it acts as
   a click does.
2. **Given** a message, **When** I long-press it, **Then** its actions show (the hover bar).
3. **Given** a call tile, **When** I long-press it, **Then** its menu opens.
4. **Given** the Steam Frame flat window, **When** I point a controller at it and pull the
   trigger, **Then** it acts as a click where the ray hits.

---

### User Story 7 - Voice for gaming (Priority: P2) (G8, G18)

While gaming, I can use push-to-talk with a key of my choice, background noise is removed
from my microphone, and I can change any shortcut that clashes with a game.

**Why this priority**: The main use is gaming together; Discord users expect these.

**Independent Test**: Bind push-to-talk to a key, hold it in a game window, and be heard
only while it is held; type with noise suppression on and others do not hear keys.

**Acceptance Scenarios**:

1. **Given** push-to-talk is on, **When** I hold its key, even with another window focused
   where the platform allows, **Then** my microphone is live, and muted when released.
2. **Given** noise suppression is on, **Then** steady background noise and key clicks are
   reduced for others, and I can turn it off.
3. **Given** the Keyboard shortcuts page, **When** I pick a row and press a new chord,
   **Then** it is saved, and a clash with another shortcut is shown before it is saved.
4. **Given** global keys are not available on this platform, **Then** the setting says so
   and push-to-talk works while Photon is focused.

---

### User Story 8 - Control notifications per room (Priority: P2) (G9, G17)

I can set each room to all messages, mentions only, or mute, and mark a room as read.
Notifications work on every desktop platform and open the room when clicked, and the
taskbar shows that I have unread mentions.

**Why this priority**: Without per-room control, people turn notifications off entirely.

**Independent Test**: Mute a busy room; new messages there no longer notify, while a DM
still does; the same setting shows in Element.

**Acceptance Scenarios**:

1. **Given** a room, **When** I choose Mute from its right-click menu or room card,
   **Then** it no longer notifies and the choice is shared with my other clients.
2. **Given** Windows or macOS, **When** a notification is clicked, **Then** the room opens.
3. **Given** I have unread mentions and Photon is minimised, **Then** its taskbar or dock
   entry shows it.

---

### User Story 9 - Profile and sessions (Priority: P2) (G10)

I can set my display name and picture, see my signed-in sessions, verify them and sign
them out.

**Independent Test**: Change name and picture in Photon and see them in Element; sign out
an old session from Photon.

**Acceptance Scenarios**:

1. **Given** Settings, Account, **When** I change my name or picture, **Then** others see it.
2. **Given** the Sessions list, **When** I sign out an old session, **Then** it is removed,
   with the server's own account page used where the server requires it.

---

### User Story 10 - Accessibility (Priority: P2) (G11, G20, G26)

I can make text larger, turn off motion, read every dialog without text showing through
it, and use Photon with a screen reader.

**Independent Test**: Set text size to 150% and reduced motion on; every screen still fits
and the backdrop is still. With a screen reader, move through the room list, a timeline and
the composer.

**Acceptance Scenarios**:

1. **Given** text size is raised, **Then** every panel lays out again without clipping.
2. **Given** reduced motion is on, or the OS asks for it, **Then** the backdrop and
   transitions stop moving.
3. **Given** a dialog over the timeline, **Then** no timeline text can be read through it.
4. **Given** a screen reader, **When** I move through the room list, timeline and composer,
   **Then** each item is announced with its name and state.
5. **Given** my own reaction, **Then** it is visibly highlighted, not greyed.

---

### User Story 11 - Search messages (Priority: P2) (G12)

I can search the open room's messages and jump to a result, in unencrypted and encrypted
rooms.

**Acceptance Scenarios**:

1. **Given** a room, **When** I press Ctrl+F and type, **Then** matching messages are
   listed, and choosing one opens the timeline at it.
2. **Given** an encrypted room, **Then** search covers messages this device has decrypted.

---

### User Story 12 - Rich media plays in the timeline (Priority: P2) (G13)

Voice messages play inline, GIFs and animated pictures animate, videos play, polls show
with their results and can be voted on, and stickers show as pictures.

**Acceptance Scenarios**:

1. **Given** a voice message from Element X, **When** I press play, **Then** it plays with
   a waveform or progress bar.
2. **Given** a poll, **Then** I see its question, answers and results, and can vote.
3. **Given** an animated GIF, **Then** it animates while on screen and stops when scrolled
   away or the window is hidden.

---

### User Story 13 - More message actions and moderation (Priority: P2) (G14)

From a message I can start a thread, forward, pin, view its source or report it. As a
moderator I can remove others' messages and kick or ban from the member list.

**Acceptance Scenarios**:

1. **Given** a message, **When** I choose Reply in thread, **Then** a new thread opens.
2. **Given** I am a moderator, **When** I remove another person's message, **Then** it is
   redacted for everyone.

---

### User Story 14 - Receipts and presence (Priority: P2) (G15)

I can see who has read up to which message, and who is online, and choose not to send
public read receipts.

**Acceptance Scenarios**:

1. **Given** a DM, **Then** the other person's avatar sits under the last message they read.
2. **Given** private receipts are on, **Then** others no longer see where I have read to.

---

### User Story 15 - Sign-in that fits the server (Priority: P2) (G16, G25)

I enter my user ID or server first, and Photon shows only the sign-in ways that server
offers. A new friend without an account is sent to the server's sign-up. On a headset or a
phone I can sign in by showing a code that my phone scans, without typing a password. After first sign-in, a short
welcome helps me set up recovery and join or start a room.

**Acceptance Scenarios**:

1. **Given** a server that only offers SSO, **Then** no password fields are shown.
2. **Given** I type `@me:example.org`, **Then** the server is found from it.
3. **Given** an empty room list, **Then** it offers Start a chat, Join a room and Create a
   room.
4. **Given** a homeserver that offers QR sign-in, **When** I choose "Sign in with another
   device" on the Steam Frame, **Then** it shows a code, my phone's Element X scans it, both
   show a matching check, and the Frame signs in already verified with my message keys.
5. **Given** a homeserver without QR sign-in, **Then** the option is not shown.

---

### User Story 16 - Layout and polish (Priority: P3) (G21-G24, G27-G29)

A portrait or phone window shows the room list or the room, not both. The composer has send
and emoji buttons. Scrolling back shows a "Jump to latest" pill. In a watch party the Watch
prompt does not cover a face. Rail icons have labels and a space without a picture shows its
initial. Rooms can be favourited, sorted and acted on from a right-click menu. Link previews
can be turned on, and calls have emoji reactions and raise hand.

**Acceptance Scenarios**:

1. **Given** a window narrower than the two-pane threshold, **When** I open a room, **Then**
   the room fills the window with a Back button to the list.
2. **Given** I scroll up and new messages arrive, **Then** a pill shows their count and
   jumps to them.
3. **Given** link previews are on in an unencrypted room, **Then** a link shows a preview
   card; in encrypted rooms they are off unless I turn them on.

---

### User Story 17 - Other languages and high contrast (Priority: P3) (G30)

Photon's strings can be translated, and a high-contrast variant of the theme exists.

---

### Edge Cases

- A call rings on several of my devices: answering or declining on one stops the rest.
- A call notification arrives late (after a reconnect) for a call that has ended: no ring.
- Leaving the last admin seat or a DM: warn before leaving.
- Inviting someone already in or banned from the room: say so instead of failing silently.
- Malformed or hostile HTML in a message: never runs, never loads remote content, never
  breaks the timeline layout.
- The user directory returns nothing (servers may limit it to shared rooms): say so and
  allow a full Matrix ID.
- A room address that does not resolve, or a room that refuses joins: show why.
- No microphone or camera present, or permission denied: the device page says so.
- Push-to-talk key held when the call ends or Photon loses focus without global keys.
- Text size at its largest on the smallest supported window.
- Search in an encrypted room before history has been decrypted: say how far back the
  index reaches, and offer to index older history.
- A QR code scanned by the wrong device, expired, or refused by the server: the new device
  says why and returns to the code or the other sign-in methods; nothing is half signed in.
- A voice message or video that fails to decode in the sandbox: show a file card instead.
- Notifications for a muted room still arrive for direct mentions only if the user's
  push rules say so.

## Requirements *(mandatory)*

### Functional Requirements

**Calls (US1)**

- **FR-001**: Starting a call in a DM MUST notify the room so current clients ring; in a
  group room it MUST notify without ringing.
- **FR-002**: An incoming ringing call MUST show a call card with the caller, Join and
  Decline, play a ringtone (covered by the Sounds settings) and show a desktop notification
  when the window is not focused.
- **FR-003**: Declining MUST stop ringing on the user's other devices and tell the caller.
- **FR-004**: An unanswered call MUST stop ringing after the ring time and show as missed.

**Rooms and people (US2, US4)**

- **FR-005**: The room header MUST show topic, member count and encryption state, and open
  a room card.
- **FR-006**: The room card MUST list members with avatars and roles, and offer Invite and
  Leave; name, topic and picture MUST be editable by those with the power to change them.
- **FR-007**: Users MUST be able to search people by name when starting a chat or inviting.
- **FR-008**: Users MUST be able to join a room from an address or link after a preview,
  browse the server's public room directory, and join unjoined rooms of a space.

**Messages (US3, US12, US13, US14)**

- **FR-009**: Incoming formatted messages MUST render the allowed formatting set (bold,
  italic, strikethrough, inline code, code blocks, quotes, lists, links, spoilers,
  mentions); anything else MUST be dropped or shown as text.
- **FR-010**: Outgoing messages written in Markdown MUST be sent with a formatted body and
  a plain-text fallback.
- **FR-011**: Voice messages, animated pictures, videos, polls and stickers MUST render in
  the timeline; remote media MUST only be decoded in the decoder sandbox.
- **FR-012**: Message actions MUST include Reply in thread, Forward, Pin, View source and
  Report; moderators MUST be able to remove others' messages, kick and ban.
- **FR-013**: Read receipts of others MUST be shown, and users MUST be able to send private
  receipts instead of public ones.
- **FR-014**: Users MUST be able to search the open room's messages, including decrypted
  messages of encrypted rooms. The index is hybrid: an on-disk index, encrypted at rest with
  the same protection as the message store, holds what this device has decrypted, so search
  works after a restart without decrypting history again; only a small cache of recent
  results and the open room's newest messages is kept in memory. The index MUST stay within
  a size the user can see and clear in Settings, MUST be built in the background without
  idle cost, and MUST be deleted with the store on sign-out.

**Calls setup and gaming (US5, US7)**

- **FR-015**: Users MUST be able to choose microphone, camera and speaker outside a call,
  with a live microphone level and camera preview, and the choice MUST be used on join.
- **FR-016**: A skippable pre-join check MUST be offered.
- **FR-017**: Users MUST be able to use push-to-talk with a key of their choice, global
  where the platform allows it.
- **FR-018**: Microphone noise suppression MUST be available and switchable.
- **FR-019**: Every shortcut MUST be rebindable, with clash detection.

**Notifications and account (US8, US9, US15)**

- **FR-020**: Each room MUST offer All, Mentions and keywords, and Mute, stored on the
  homeserver so other clients share it; Mark as read MUST be offered.
- **FR-021**: Desktop notifications MUST work and open the room on Linux, the BSDs,
  Windows and macOS; unread mentions MUST be shown on the taskbar or dock where supported.
- **FR-022**: Users MUST be able to set display name and avatar, list sessions, verify and
  sign them out.
- **FR-023**: Sign-in MUST discover the server from a user ID and show only the methods the
  server offers, and MUST link to the server's sign-up when it has one.
- **FR-024**: Users MUST be able to sign in a new Photon device by scanning a code shown on
  it with an already signed-in device (Element X, or Photon with a camera), and a signed-in
  Photon MUST be able to approve another device's code. The option MUST only show when the
  homeserver offers QR sign-in, and MUST fall back to the normal sign-in otherwise. The new
  device MUST arrive verified, with its keys, as a cross-signed session.

**Input, accessibility and layout (US6, US10, US16, US17)**

- **FR-025**: Touch MUST work as pointer input, with long-press for message actions and
  tile menus; the Steam Frame flat window MUST accept controller pointing.
- **FR-026**: A text size setting MUST scale all panels; a reduced motion setting, also
  following the OS, MUST still the backdrop and transitions.
- **FR-027**: Modal dialogs MUST not let underlying text be read through them.
- **FR-028**: The room list, timeline, composer, dialogs and call controls MUST expose names
  and states to screen readers.
- **FR-029**: Below a width threshold the layout MUST show the room list or the room, not
  both, with Back.
- **FR-030**: The composer MUST have Send and emoji buttons; the timeline MUST offer Jump to
  latest with the unseen count when scrolled up.
- **FR-031**: Empty states MUST offer the next action; rail icons MUST have labels; spaces
  without pictures MUST show their initial; own reactions MUST be highlighted.
- **FR-032**: Rooms MUST support favourites, low priority, sort order and a right-click menu.
- **FR-033**: Link previews MUST be available, off by default in encrypted rooms.
- **FR-034**: Calls MUST support emoji reactions and raise hand, interoperable with current
  Element Call.
- **FR-035**: User-facing strings MUST be translatable, and a high-contrast theme MUST exist.

**Cross-cutting**

- **FR-036**: Every new protocol use MUST follow constitution VII (current spec, unstable
  prefixes as named, interop confirmed against Element X and Element Call by captured
  fixtures).
- **FR-037**: No story may add per-frame work while idle; animations, meters and previews
  MUST stop when hidden.

### Key Entities

- **Call invitation**: a ringing or notifying call notice for a room, with caller, kind
  (ring or notify), lifetime, and its answered, declined or missed state.
- **Room card**: a room's name, topic, picture, encryption, members with roles, the user's
  powers, and its notification mode.
- **Formatted message**: a message's plain body plus its sanitised formatted body.
- **Device choice**: preferred microphone, camera and speaker, and push-to-talk and noise
  settings, kept per device.
- **Search index**: per-device, encrypted at rest, built from decrypted messages; its size,
  how far back it reaches, and a clear action.
- **QR sign-in session**: a short-lived pairing between a new and a signed-in device, with
  its check code, expiry and outcome.
- **Shortcut binding**: an action and its chord, user-overridable.
- **Room notification mode**: All, Mentions and keywords, or Mute, held on the homeserver.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: A DM call between Photon and Element X rings on the other side in 100% of
  test calls, and the callee sees the call within 3 seconds of it starting.
- **SC-002**: A new user can find a friend by name and start a chat in under 30 seconds,
  without knowing their Matrix ID.
- **SC-003**: A user can leave, invite to and rename a room without another client.
- **SC-004**: Every formatting in the allowed set sent from Element Web renders the same in
  Photon, and the reverse, in a fixture test of each.
- **SC-005**: A user can confirm their microphone works before joining a call in under 15
  seconds.
- **SC-006**: Every action reachable by mouse is reachable by touch on a touch screen.
- **SC-007**: At 150% text size no panel clips text at the smallest supported window.
- **SC-008**: With Photon idle and no animation on screen, idle CPU and GPU use is
  unchanged from before this feature, and memory stays within the 300 MB target.
- **SC-009**: The Steam Frame can be signed in by QR in under a minute without typing,
  where the homeserver offers it.
- **SC-010**: Searching an encrypted room returns results in under a second for 10,000
  indexed messages, and the index adds no more than 20 MB to resident memory.
- **SC-011**: Alison's friends can use Photon for a week as their only Matrix client
  without needing another client for any task.

## Assumptions

- The homeserver is a current Synapse with MAS, LiveKit and lk-jwt-service, as Alison's is;
  user directory search may be limited to users who share a room, per server settings.
- Ringing follows the current MatrixRTC call notification proposal as Element X and
  Element Call use it; legacy one-to-one VoIP stays out of scope (spec 009).
- Noise suppression, Markdown and HTML handling use pure-Rust components.
- Voice and video decoding reuse the sandboxed decode path; nothing decodes remote media
  in-process.
- Global push-to-talk on Wayland depends on the desktop's global shortcuts portal; where it
  is missing, push-to-talk works only while Photon is focused.
- QR sign-in uses the Matrix QR login proposal as Element X and the Matrix Rust SDK
  implement it; the SDK's QR support is already built into Photon. It needs a homeserver
  using next-generation (OAuth) authentication with the rendezvous endpoint enabled, as MAS
  provides; checking that Alison's server has it enabled is part of the plan.
- Logic for these stories goes into the headless core and its contracts from spec 016 once
  that is ready, so each frontend gets it; frontend-specific work (touch, layout) is done in
  the frontend that ships on that device.
- Translations: the string catalogue is in scope; translating into other languages is not.
- Known items from the 2026-12 bug audit (keyboard access to timeline controls, multi-SFU,
  keyed timeline diffing, unsent messages after restart, delayed leave) are tracked
  elsewhere and are not part of this spec.

## Dependencies

- US2's member list is reused by US4 (invite), US13 (kick, ban) and US14 (presence).
- US4's people search is reused by US2 (invite).
- US6 (touch) is needed before the phone layout of US16 is useful.
- US5's device choices feed US7 (push-to-talk, noise suppression).
