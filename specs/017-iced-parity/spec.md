# Feature Specification: The iced GUI Does Everything the Bevy GUI Does

**Feature Branch**: `spec/017-iced-parity`

**Created**: 2026-12-18

**Status**: Draft

**Input**: Alison, 2026-12-18: "Could we ask for like a design for parity with Bevy, to run in
parallel with everything that's going on at the moment?"

Builds on spec 016 (headless core with compiler-enforced frontend contracts), which ends with
an iced spike: sign-in (password and SSO), session restore, the room list, the timeline
(read only), a call status line and video tiles drawn from lent pictures, Tab focus, and a
signed-in idle footprint of 142 MB against Bevy's 746 MB on the same account
(`specs/016-gui-core-contracts/measurements.md`). Spec 016 decided Photon has two GUIs:
iced for desktop, laptop, browser and phone, and Bevy for VR only.

The feature-by-feature comparison is in [parity-matrix.md](parity-matrix.md).

## Why

The iced spike already beats the 150 MB stretch target that Bevy cannot reach, so it is the
GUI Photon's desktop, laptop, browser and phone users should get. It cannot replace Bevy for
Alison or her friends until it does everything Bevy does: today it can read a room but not
reply to it.

Two things stand in the way, and only the second is drawing:

1. **The contract does not yet cover everything Bevy draws.** 59 non-test files in
   `photon-bevy` import helpers straight from `photon_core` (the rail, the room switcher,
   recent emoji, avatars, pictures, saved files, sign-out, sync retry, links, zoom calm,
   call internals). Editing a message, sending a file, opening a thread and fetching a
   picture still go through the Bevy-side `ClientHandle` to the client port. None of that is
   on `photon-api`, so the compiler cannot make iced implement it, and iced is not allowed
   to reach it.
2. **iced draws few of the features yet.** Of 93 flat-screen features in Bevy, the spike
   draws 6 fully and 6 in part.

## Scope: what "parity" means

Parity is **functional parity for everything a person can do or see in the Bevy GUI on a
flat screen**, on every flat target spec 016 gave iced: Linux, Windows, macOS, the
BSDs, the browser, and later phones.

Out of scope:

- XR on the Steam Frame. It stays Bevy's (spec 016 FR-028).
- The 3D scene itself: the animated prism backdrop with bloom, panels as textured quads in
  3D space, and the Bevy workarounds that exist only because of it (`quiet_panels`,
  `panel_pointer`, `fit`, texture-backed panels). iced gets the same screens laid out in 2D.
- New features. Anything spec 015 (UX gaps) or later specs add is built core-first and drawn
  by whichever GUIs exist at the time (FR-016), but it is not part of this spec.

## User Scenarios & Testing *(mandatory)*

Priorities: **P1** is "dogfood parity", the checkpoint where chat and calls work in iced;
**P2** completes parity, which is when Alison's daily client switches (Clarifications);
**P3** retires the Bevy desktop build, and the look pass (US7) comes after parity.

### User Story 1 - Nothing Bevy draws is outside the contract (Priority: P1)

Every feature Bevy shows reaches it through `photon-api`, and each one is a required part of
the `Frontend` contract, so iced fails to compile until it implements or explicitly declines
each one. The parity matrix is then something the compiler checks, not a list someone keeps.

**Why this priority**: every other story draws something; without this, there is nothing
forcing iced to draw it, and nothing stopping the next feature from landing in Bevy only.

**Independent Test**: count `photon_core::` imports in GUI crates outside their wiring
files (zero); add a field to `TimelineRow` or a new user action in a test branch and see
both GUIs fail to build.

**Acceptance Scenarios**:

1. **Given** `photon-bevy` and `photon-iced`, **When** the boundary check runs, **Then** no
   file other than each crate's wiring module names `photon_core`, and the build fails if
   one does.
2. **Given** a new field on a row, tile or room view-model, **When** the workspace builds,
   **Then** every GUI fails until it draws the field or declines it with a reason.
3. **Given** a new action the core offers (for example "pin a message"), **When** the
   workspace builds, **Then** every GUI fails until it names how the user reaches it
   (shortcut, control or menu entry) or declines it with a reason.
4. **Given** each GUI's test suite, **When** it runs, **Then** it drives every action
   through the way in the GUI names for it and checks the fake core received the call.

---

### User Story 2 - Chat in iced every day (Priority: P1)

Alison runs iced against her own account and does everything she does in Bevy today in a
room: write with mentions and emoji, reply, edit with Up, delete, react, open and answer
threads, attach and paste pictures and files, open and save them, view pictures large,
follow links, select and copy text, see who is typing and where new messages start, accept
invites, create rooms and DMs, switch rooms with the keyboard and the spaces rail, and get
desktop notifications and sounds.

**Why this priority**: chat is most of the time spent in Photon; with Story 3 it is the
dogfood parity checkpoint.

**Independent Test**: run the exploratory checklist's chat sections (bug audit 2026-12-03)
against iced on ali-desktop with Alison's account.

**Acceptance Scenarios**:

1. **Given** iced started with no flags, **When** a saved session exists, **Then** it
   restores Alison's real account from the keyring and store, as Bevy does, with no test
   account file.
2. **Given** an open room, **When** Alison does each chat action in the parity matrix,
   **Then** it works as in Bevy, with the same keyboard shortcuts.
3. **Given** iced idle and signed in with 200 rooms, **When** it is measured, **Then** it
   stays under the 150 MB stretch target and draws no frames between wake-ups.

---

### User Story 3 - Calls in iced (Priority: P1)

Alison joins and starts real calls from iced, with the control bar (mic, camera, screen
share, share audio, leave), the device picker, tiles with name pills, mute badges and the
speaking glow, avatar cards for people with no camera, the focused speaker view, the tile
menu (per-person volume and mute for me), the "X is sharing, Watch" prompt, screen and OBS
sharing, and the notice for media that cannot be shown.

**Why this priority**: calls with screen share are why Photon exists.

**Independent Test**: a two-person call between iced on ali-desktop and Element Call, then
between iced and Bevy, through the exploratory checklist's call sections.

**Acceptance Scenarios**:

1. **Given** an iced build with the native back-end, **When** Alison joins a room's call,
   **Then** it joins through `photon-native` exactly as Bevy and `photon-headless` do.
2. **Given** a joined call, **When** Alison uses each call control in the parity matrix,
   **Then** it behaves as in Bevy.
3. **Given** a call with two remote cameras, **When** it is measured for 10 minutes,
   **Then** iced stays under the 300 MB hard target.

---

### User Story 4 - Encryption in iced (Priority: P2)

Verification (this session and another user), recovery set-up and restore, the recovery key
shown once, the sign-out warning when this device holds the only keys, and the browser
passphrase gate all work in iced.

**Why this priority**: without it a new iced session cannot read old messages; Alison's
existing session keeps working, so it does not block dogfooding on her machine.

**Independent Test**: sign in to a fresh iced session, verify it from Element, and read
old encrypted history.

---

### User Story 5 - Watch party (Priority: P2)

Watching a share in iced has what Bevy has: the chat folds away and new messages arrive as
cards over the stream, the controls step aside when the mouse rests, zoom with wheel and
keys, pop a screen out into its own window, and full screen.

**Why this priority**: it is how Alison and friends watch games together, but plain watching
already works in Story 3.

---

### User Story 6 - Zero-copy video in iced (Priority: P2)

Hardware-decoded video reaches iced's GPU as an imported DMA-BUF, as it does in Bevy
(spec 016 FR-020), so a call costs no CPU frame copies.

**Why this priority**: it is a battery goal, not a feature; video already shows through lent
pictures. It is blocked on iced moving to a wgpu version that can import a DMA-BUF with a
DRM format modifier (research R1).

**Independent Test**: the media counters show zero CPU frame copies for a VAAPI-decoded
remote tile drawn by iced.

---

### User Story 7 - It looks and moves like Photon (Priority: P3, later pass)

Deferred (Alison, 2026-12-18: "Plain iced theme for now"). Parity is functional first, on a
plain iced theme. A later pass gives iced Photon's design language (the floating-islands
look, colours, type scale, avatars, arrival and channel-switch animations), and how close
to Bevy's frosted glass and animated prism it goes is decided then. Layout that changes what
a person can do (resizable and hideable panels, narrow and portrait layouts) is functional
and stays in parity (rows 20, 21). Keyboard reach stays in parity too: every control is a
Tab stop that fires on Enter and Space (spec 016 R19).

**Not part of full parity**: rows 9 (signed-out backdrop) and 31 (arrival and fade
animations) belong to this later pass, so they do not hold up the switch-over.

---

### User Story 8 - Browser and phone builds at parity (Priority: P3)

The hosted browser build moves from Bevy to iced with browser SSO and the IndexedDB store,
and iced runs on a phone-sized window with touch.

**Why this priority**: friends use the hosted copy, but only after desktop parity is proven.

---

### User Story 9 - Switch over and retire the Bevy desktop GUI (Priority: P3)

Once every row of the parity matrix is done (Stories 1 to 6 and 8), Alison's `photon-dev-hot`
service runs iced, and the Bevy GUI stops building its desktop-only views (they become
`Unsupported<VrOnly>`), so Bevy is the VR GUI only, and its 2D-only code is deleted.

**Why this priority**: it is the payoff, but only safe at the end.

---

### Edge Cases

- **A feature lands in Bevy while this spec runs** (for example a spec 015 story). It goes
  through the contract (FR-016), so iced fails to build until it implements or declines it;
  a decline with `NotYetBuilt` adds a row to the parity matrix.
- **iced lacks a widget Bevy has** (selectable text, IME preedit, a screen reader). The
  feature is built as a custom widget in `photon-iced`, or declined with a named reason and
  a tracking task; never silently dropped.
- **A feature is Bevy-only by nature** (the 3D backdrop, XR pointing). It is declined with a
  reason in iced and stays out of the matrix's parity count.
- **The core's helper is GUI-specific** (for example "where a panel sits in 3D"). It stays in
  Bevy and is not moved into the contract.
- **Alison is gaming.** Long builds for this spec pause with the rest of the ali-desktop work
  (standing rule).

## Requirements *(mandatory)*

### Functional Requirements

**Closing the contract (US1)**

- **FR-001**: Every behaviour Bevy reaches through `photon_core` helpers or the client port
  MUST be offered on `photon-api` instead, as a feature trait method or view-model field.
- **FR-002**: Outside each GUI crate's wiring files (named in the boundary script), no GUI
  file MAY name `photon_core` or the client port; `scripts/check-crate-boundaries.sh` MUST
  fail the build otherwise. Bevy's current files are an allowlist that only shrinks.
- **FR-003**: Parts of a view-model that a GUI draws separately (a timeline row's quote,
  reactions, thread link, attachment and status; a call tile's pill, mute badge and speaking
  look; a room row's badge, avatar and call people) MUST be handed to the GUI through a
  `*Parts` visitor trait with one required method per part, so a new part breaks every GUI.
- **FR-004**: `photon-api` MUST list every user action the core offers in one exhaustive
  `UserAction` enum. Every `Frontend` MUST map each action to its way in (a shortcut, a
  control, a menu entry) or to a declined reason, by an exhaustive match.
- **FR-005**: Each GUI MUST have a test that drives every `UserAction` through the way in
  it names and checks that the fake core received the matching call.

**Drawing (US2 to US6, US8)**

- **FR-006**: iced MUST implement every row of the parity matrix, or decline it with a
  named `Reason` that is not `NotYetBuilt` once this spec is done.
- **FR-007**: The keyboard shortcuts, user-facing strings, formatting, settings rows and
  their order MUST come from the core, as in spec 016 FR-025; iced MUST NOT define its own.
- **FR-008**: Platform services that are not drawing (the keyring, the store paths, sound
  output, desktop notifications, the network watch, the file chooser, the clipboard, the
  OBS endpoint, telemetry, diagnostics export, the log file) MUST be wired once, in a
  GUI-free crate both native binaries call, not once per GUI.
- **FR-009**: iced MUST join real calls through `photon-native`, as `photon-headless`
  does.
- **FR-010**: Every iced control MUST be a Tab stop that fires on Enter and Space (spec 016
  R19; the clippy guard on raw widgets stays).
- **FR-011**: iced MUST stay event driven: no frames between wake-ups beyond the backstop,
  no polling timers (spec 016 FR-004, SC-008).
- **FR-012**: Until the later look pass (US7), iced MUST use a plain iced theme and MUST
  NOT copy Bevy's style values; when the look pass starts, design values are defined once
  in `photon-api` as plain data and read by both GUIs.
- **FR-013**: iced MUST implement `show_gpu_frame` with a real DMA-BUF import on Linux once
  its wgpu can (research R1), confining any `unsafe` to one module, to spec 011's bar.

**Running in parallel**

- **FR-014**: No task in this spec MAY change a spec 016 branch; it branches from `main`.
- **FR-015**: Each task MUST be one small PR that leaves both GUIs building and Bevy fully
  working.
- **FR-016**: From the moment this spec merges, a new feature in any spec MUST be added to
  the contract first; a GUI that does not draw it yet declines it with `NotYetBuilt`, which
  adds a row to the parity matrix.

### Key Entities

- **Parity matrix**: every flat-screen feature of Bevy, with where its logic lives, its
  contract method or view-model part, and iced's state (`parity-matrix.md`).
- **`*Parts` visitor**: a contract trait whose required methods each draw one part of a
  view-model row or tile.
- **`UserAction`**: the exhaustive list of what a user can ask the core to do.
- **Way in**: how a GUI lets the user reach an action: a shortcut, a control or a menu entry.
- **Wiring crate**: the GUI-free code both native binaries call to set up the platform.
- **Design tokens** (later look pass): the shared colours, type, spacing, radii and timings.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Zero non-wiring files in either GUI crate name `photon_core` (today: 59 in
  `photon-bevy`).
- **SC-002**: A test branch that adds a row part and a `UserAction` fails to build both GUIs.
- **SC-003**: Every parity matrix row is done in iced or declined with a reason other than
  `NotYetBuilt`.
- **SC-004**: The exploratory checklist passes on iced with Alison's account, chat and calls
  sections first (dogfood parity), then all of it.
- **SC-005**: iced signed in and idle with 200 rooms stays under 150 MB RSS and below 0.5%
  CPU; in a call with two remote cameras it stays under 300 MB.
- **SC-006**: With hardware decode on Linux, iced draws remote video with zero CPU frame
  copies (once research R1 is resolved).
- **SC-007**: `photon-dev-hot` runs iced, and the Bevy crate no longer builds desktop-only
  views.

## Clarifications

### Session 2026-12-18

- Q: How close to Bevy's glass look should iced be?
  -> A (Alison, 2026-12-18): plain iced theme for now. Functional parity first; the Photon
  look comes in a later pass (US7), where the blur and prism question is asked again.
- Q: When does Alison's daily client switch from Bevy to iced?
  -> A (Alison, 2026-12-18): only at full parity. Dogfood parity (Stories 1 to 3) is a
  checkpoint, not the switch: `photon-dev-hot` keeps running Bevy until every parity matrix
  row is done or declined with a real reason.
  -> Changed (Alison, 2026-12-22): switch now, and build new features in iced only. iced
  declines no action and passed the dogfood check (T058). Bevy becomes the VR GUI; its flat
  views stay until the hosted browser copy, which still runs them, moves to iced (T075).

### Decided in this spec (reversible)

- The shared platform wiring goes into `photon-native` (it already holds the call stack
  every native binary wires the same way), not into a new crate.
- iced stays on 0.14 and draws video from lent pictures until research R1 finds a release
  or a small patch with DMA-BUF import; no fork of iced.

## Assumptions

- Spec 016's last open tasks (the iced settings screen with T069's focusable checkbox,
  toggler and radio) land on their own branch; this spec starts from `main` and treats
  settings as done when that lands.
- The exploratory checklist from the 2026-12-03 bug audit is the acceptance list for
  Stories 2 and 3.
- All builds and tests run on ali-desktop, in worktrees that are removed as their PRs merge,
  with pooled target dirs (spec 016 R15); mutation testing runs only on changed code.
- New logic goes in `photon-core` behind `photon-api` (standing rule since spec 016 step 5).

## Dependencies

- Spec 016 merged through its iced settings task (Story 2's settings row).
- Research R1 (iced on a newer wgpu) for Story 6.
- Story 1's contract work before each area's drawing tasks in Stories 2 to 5; the areas
  themselves run in parallel lanes.
