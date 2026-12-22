# Feature Specification: Headless Core With Compiler-Enforced Frontend Contracts

**Feature Branch**: `spec/016-gui-core-contracts`

**Created**: 2026-12-14

**Status**: Draft

**Input**: Alison, 2026-12-14: "I also want to look at decoupling the frontend more from the
functionality, the reason being is we might swap the GUI code as it is proving too heavy."
Then, the same morning: "Can we make it so that we use traits as like a contract?", "I want to
make heavy use of zero cost abstractions and traits to enable us to ensure that the compiler
acts as a enforcement of contracts", "We also need to aim for zero copy", "We should also try
to not repeat ourselves (DRY)", and "Can we make it so that we have a trait that is the UI
that a frontend must implement. It then enforces what features the UI should have in a way
that means we cannot accidentally miss an important feature in a UI because the compiler
forces us to implement it?"

Plan document: "Photon: decoupling the GUI from the core"
(https://claude.ai/artifact/7SgYtjpmfTyhqa6iUx8gF9).

## Why

Photon's RAM and battery targets (300 MB hard, 150 MB stretch, near-zero idle CPU and GPU)
are hard to reach with the Bevy GUI, so the GUI may be replaced. Today it cannot be replaced
without a rewrite: the crates under the app (Matrix client, MatrixRTC, WebRTC, media, codec,
platform) have no Bevy in them, but about 25,000 lines of the app's "logic" (sign-in, rooms,
timeline, unread and mentions, settings, sounds, the call owner, screen share) run as Bevy
systems, resources and messages. The logic plugins even read the draft text out of Bevy's
`EditableText` widget, and completions of async work are applied as `FnOnce(&mut World)`.

This feature moves every decision out of the GUI into a headless core, and makes the line
between them a set of trait contracts that the compiler enforces, at no run-time cost and
with no copying of data across it.

## User Scenarios & Testing *(mandatory)*

The users of this feature are Photon's maintainers (Alison and the threads working for her),
and, through them, everyone who runs Photon: what they get is a client whose GUI can be made
lighter without losing features.

### User Story 1 - Know what a GUI swap can save before paying for it (Priority: P1)

Before any code moves, Alison can see how much memory, CPU and how many threads Photon uses
with no window at all (signed in, synced, in a call), next to the same numbers for the Bevy
build, measured the same way on her desktop.

**Why this priority**: if the windowless core alone is near the 150 MB stretch target, no GUI
swap reaches it and the effort should go elsewhere. This is the cheapest step and decides
whether the rest is worth doing.

**Independent Test**: run the headless build and the Bevy build through the same scripted
session on ali-desktop and compare the recorded figures.

**Acceptance Scenarios**:

1. **Given** a signed-in account, **When** the headless build syncs and idles for 10 minutes,
   **Then** its resident memory, idle CPU and thread count are recorded alongside the Bevy
   build's figures for the same session.
2. **Given** a call with one remote video, **When** both builds are in the call for 10 minutes,
   **Then** the same figures are recorded for both, and any growth over the 10 minutes is
   reported.

---

### User Story 2 - Every feature works without a GUI (Priority: P1)

Every behaviour of Photon that is not drawing (signing in, the room list, the timeline,
sending, unread and mentions, encryption and verification, calls, screen share, OBS ingest,
settings, sounds, notifications, key bindings) lives in a headless core and is tested
without a window, a GPU or a GUI toolkit.

**Why this priority**: this is what makes the GUI replaceable at all, and it pays off even if
Bevy stays: tests get faster and simpler, and new features stop growing GUI-only code.

**Independent Test**: build and test the core on its own; a check proves no GUI toolkit is in
its dependency tree, and its tests drive each feature through the contracts against a fake
Matrix client.

**Acceptance Scenarios**:

1. **Given** the core built on its own, **When** its dependency tree is inspected, **Then** it
   contains no Bevy, winit or other GUI toolkit crate, and the build fails if one is added.
2. **Given** a test with the core over the fake Matrix client, **When** it signs in, opens a
   room and sends a message, **Then** the resulting state is checked with no window and no
   frame stepping.
3. **Given** the Bevy app after each migration step, **When** Alison runs it, **Then** every
   feature that worked before still works, and the Bevy code that step replaced is gone.

---

### User Story 3 - A GUI cannot silently miss a feature (Priority: P1)

Every GUI implements one `Frontend` contract that names every feature area. Leaving a feature
out, or adding a feature to Photon without adding it to every GUI, is a compile error. A GUI
that genuinely cannot offer a feature on its platform says so explicitly, and that choice is
visible in review.

**Why this priority**: the point of swapping the GUI is to keep every feature; the compiler,
not memory or review, is what guarantees that.

**Independent Test**: add a feature method to a view contract in a test branch and confirm
every GUI crate fails to build until it implements it; remove one method from a GUI and
confirm the build fails.

**Acceptance Scenarios**:

1. **Given** a new required method on the call view contract, **When** the workspace is
   built, **Then** every GUI crate fails to compile until it implements the method.
2. **Given** a new state variant in a view-model (for example a new call status), **When**
   the workspace is built, **Then** every GUI that shows that state fails to compile until it
   handles the variant.
3. **Given** a GUI that tries to stub a feature with a placeholder that panics or is left
   unimplemented, **When** lints run, **Then** the build fails.
4. **Given** a platform with no screen capture, **When** its GUI declares screen share
   unsupported with a named reason, **Then** it compiles, the core hides the feature on that
   GUI, and the declaration can be found by searching the code.

---

### User Story 4 - Misusing the core does not compile (Priority: P2)

The contracts between GUI and core are shaped so that the compiler refuses misuse: acting in
the wrong state (sending while signed out, muting a call not yet joined, using a session
after sign-out), mixing up identifiers (a room id where an event id belongs), calling a
privileged action without the core's permission, or implementing a contract that only the
core may implement. None of these checks costs anything at run time.

**Why this priority**: it turns whole classes of bugs into compile errors, but the swap can
start before every contract uses every technique.

**Independent Test**: a set of compile-fail tests, one per misuse, each of which must fail
to compile; and a comparison showing the contract layer adds no indirect calls in a release
build.

**Acceptance Scenarios**:

1. **Given** a signed-out session value, **When** code tries to send a message with it,
   **Then** it does not compile.
2. **Given** a room identifier, **When** code passes it where an event identifier is wanted,
   **Then** it does not compile.
3. **Given** a GUI crate, **When** it tries to implement the core contract itself, **Then** it
   does not compile.

---

### User Story 5 - Nothing is copied on the way to the screen (Priority: P2)

Video frames, images, timeline text and state reach the GUI without being copied or
serialised. Hardware-decoded video is handed to the GUI's own GPU as an imported buffer, so
no frame passes through the CPU.

**Why this priority**: copies cost memory and battery, which is what the swap is for; the
zero-copy video path already exists (spec 011) and must survive the move.

**Independent Test**: in a call with hardware decode, the GUI draws a remote video tile from
an imported GPU buffer and the media counters show zero CPU frame copies; an allocation
count during a timeline update shows no per-message string copies.

**Acceptance Scenarios**:

1. **Given** a call with VAAPI-decoded remote video, **When** a tile is drawn, **Then** the
   frame reaches the GUI's GPU as an imported buffer and the copy counter stays at zero.
2. **Given** a room list of 500 rooms, **When** one room changes, **Then** the GUI receives
   that one change and a shared reference to the list, not a new copy of it.

---

### User Story 6 - Try a lighter GUI and decide from numbers (Priority: P3)

Once the core is extracted, a second GUI built in a lighter toolkit shows sign-in, the room
list, the timeline and a remote video tile over the same core, and its memory, idle CPU and
idle GPU figures are compared with Bevy's using the User Story 1 method.

**Why this priority**: it is the decision point for the swap, and it depends on Stories 2 to 5.

**Independent Test**: build and run the second GUI against a test homeserver and record the
same figures as Story 1.

**Acceptance Scenarios**:

1. **Given** the extracted core, **When** the second GUI signs in, lists rooms, shows a
   timeline and draws a remote video tile, **Then** its figures are recorded next to Bevy's.
2. **Given** the second GUI, **When** it is built, **Then** every feature it does not yet
   support is either a compile error or an explicit, named "unsupported" declaration.

---

### Edge Cases

- A feature that only makes sense on some platforms (screen share, OBS ingest, XR): GUIs
  declare it unsupported with a reason; the core does not offer it there.
- A contract change that every GUI must follow lands while the second GUI is only partly
  built: the second GUI must declare the new feature unsupported or implement it in the same
  change, or the change does not merge.
- State that changes faster than the GUI draws (typing, call stats): the GUI sees the newest
  state when it next draws; intermediate states may be skipped, events are not.
- Secrets (passwords, recovery keys): they keep a single owner across the boundary, are
  zeroised on drop, and are never part of a state snapshot.
- Software-decoded video on a GPU that cannot import buffers: frames are moved
  to the GUI in the decoder's buffer, never copied into a new allocation by the contract.
- The browser build: the core keeps compiling for wasm32 with the browser event loop and
  IndexedDB store; GUI contracts do not require threads.
- XR on the Steam Frame: the Bevy GUI keeps its OpenXR path and implements the same
  `Frontend` contract.

## Requirements *(mandatory)*

### Functional Requirements

**Measurement**

- **FR-001**: A headless build MUST sign in, sync and join a call with no window, and record
  resident memory, idle CPU, thread count and growth over time, by the same method as the
  Bevy build.

**Headless core**

- **FR-002**: All non-drawing behaviour listed in User Story 2 MUST live in a headless core
  crate that depends on no GUI toolkit; a check run by `just check` MUST fail the build if a
  GUI toolkit appears in its dependency tree.
- **FR-003**: The core MUST own the async executor and apply results of async work to its own
  state, never to a GUI's state.
- **FR-004**: The core MUST notify the GUI once after a state change (through the existing UI
  wake hook) and MUST NOT require the GUI to poll; idle with no changes MUST cost no GUI
  frames.
- **FR-005**: The core MUST keep compiling for wasm32 and for every native target in the
  project's platform list.
- **FR-006**: Each migration step MUST leave the Bevy app working and MUST delete the Bevy-side
  state and logic it replaces in the same change.

**Contracts**

- **FR-007**: The contracts between GUI and core MUST be traits in a separate contracts crate
  that holds only traits, view-model data types, fakes and contract tests; GUIs MUST depend on
  that crate and MUST NOT depend on the core crate directly, enforced by a `just check`
  script.
- **FR-008**: The core MUST be reached through one trait per feature area (session, rooms,
  timeline, calls, share, settings, sounds), each with non-blocking actions and snapshot
  reads, combined into one whole-core contract.
- **FR-009**: The GUI MUST be reached through one `Frontend` trait with one associated view
  contract per feature area; view contracts MUST have no default method bodies, enforced by
  a `just check` script.
- **FR-010**: A GUI MUST be able to opt out of a feature only by naming a provided
  "unsupported" type with a reason; the core MUST then hide that feature on that GUI.
- **FR-011**: Each contract MUST ship a generic contract test suite that every implementation,
  real and fake, passes.
- **FR-012**: Every call across a contract MUST run inside a tracing span, per constitution
  principle II.

**Compiler enforcement at zero run-time cost**

- **FR-013**: Contracts MUST use static dispatch (generics and associated types) by default;
  dynamic dispatch is allowed only where a choice is made at run time.
- **FR-014**: Session and call lifecycles MUST be expressed as typestates so that actions are
  only callable in the states where they are valid.
- **FR-015**: Identifiers and units crossing a contract MUST be distinct types (room, event,
  user and participant ids; volumes; durations), with no bare strings or integers.
- **FR-016**: Privileged actions (redaction, moderation, room settings) MUST require a
  capability value that only the core can create.
- **FR-017**: The whole-core contract MUST be sealed so that only the core and its fake can
  implement it.
- **FR-018**: View-model state enums MUST be exhaustive inside the workspace so that a new
  variant breaks every GUI until it is handled.
- **FR-019**: Each misuse in User Story 4 MUST have a compile-fail test.

**Zero copy**

- **FR-020**: Video MUST reach the GUI through a frame-sink contract whose GPU path is a
  required method: a GUI either imports a GPU buffer (DMA-BUF on Linux) on its own device,
  or answers with a named, typed reason it cannot on this platform, which the core then
  records and falls back from. The CPU fallback MUST move the decoder's own buffer to the
  GUI and MUST NOT copy its pixels to do so (amended 2026-12-22: it was lent for the length
  of one call, which made a GUI that uploads later copy it; see R8). Both the Bevy GUI and the iced
  GUI MUST implement GPU import on Linux with hardware decode in this feature (Alison,
  2026-12-14), with any new `unsafe` confined to one module per GUI and meeting spec 011's
  bar (bounds checks, fuzzing, fallback).
- **FR-021**: Audio samples MUST NOT cross the GUI contract.
- **FR-022**: State snapshots MUST be shared, not copied: per-slice shared references replaced
  whole on change, long lists delivered as shared lists plus diffs, text as borrowed or
  shared strings, media bytes as shared buffers.
- **FR-023**: Commands from the GUI MUST move their arguments into the core; contract argument
  types MUST NOT be required to be cloneable. Secret-bearing arguments MUST keep a single
  owner and be zeroised on drop.

**One source of truth**

- **FR-024**: The fake core MUST be the real core over the fake Matrix client and platform
  fakes, not a separate implementation of the rules.
- **FR-025**: Formatting and ordering shown to the user (timestamps, display names, unread
  badges, room order, mention highlighting), settings rows, key-binding actions and
  user-facing strings MUST be defined once in the core and delivered ready to show.
- **FR-026**: Repetition across feature contracts MUST be removed with generics and blanket
  implementations first; macros only where generics cannot express it.

**Second GUI**

- **FR-027**: A second GUI MUST implement the `Frontend` contract for sign-in, room list,
  timeline and a remote video tile drawn from an imported GPU buffer, declaring every other
  feature unsupported, and MUST be measured as in FR-001. The toolkit is
  iced (Alison, 2026-12-14): its Elm-style model matches the contracts, it renders on wgpu,
  redraws reactively and builds for wasm.
- **FR-028**: The Bevy GUI MUST remain supported for XR on the Steam Frame. Photon has two GUIs
  (Alison, 2026-12-14): a light GUI (iced) for desktop, laptop, browser and phone, and the
  Bevy GUI for VR only, since only Bevy has an OpenXR path. Both implement the same
  `Frontend` contract.

### Key Entities

- **Core**: the headless part of Photon that holds all state and runs all async work.
- **Feature contract**: what the core offers for one area (session, rooms, timeline, calls,
  share, settings, sounds): actions and state reads.
- **View-model**: plain data the core publishes for one area, ready to draw, shared not
  copied.
- **Frontend contract**: what every GUI must provide, one view contract per feature area.
- **Unsupported declaration**: a GUI's named, explicit opt-out of one feature on its platform.
- **Frame sink**: where video frames go, as imported GPU buffers or CPU frames.
- **Capability**: proof, created only by the core, that a privileged action is allowed.

## Success Criteria *(mandatory)*

### Measurable Outcomes

- **SC-001**: Memory, idle CPU and thread figures for the headless build and the Bevy build
  are recorded on ali-desktop before the first code moves.
- **SC-002**: The core crate's dependency tree contains no GUI toolkit, checked on every CI
  run.
- **SC-003**: At least 90% of today's logic tests (those that build a windowless Bevy app)
  run as core tests with no GUI toolkit, and the core test suite runs faster than those
  tests did.
- **SC-004**: Adding a required view method or a new view-model state fails the build of
  every GUI crate, shown by a test branch.
- **SC-005**: Every misuse listed in User Story 4 has a compile-fail test that passes (fails
  to compile).
- **SC-006**: In a release build, calls from GUI to core through the contracts are direct
  calls: no virtual dispatch on the contract layer.
- **SC-007**: In a call with hardware decode, zero frames are copied through the CPU on the
  way to the screen, shown by the media counters.
- **SC-008**: Idle with no changes, the GUI draws no frames between wake-ups beyond the
  existing backstop interval.
- **SC-009**: The Bevy app keeps every feature it had before the migration, checked against
  the exploratory test list after each step.
- **SC-010**: The second GUI's figures are recorded next to Bevy's, so the swap decision is
  made from measurements.

## Clarifications

### Session 2026-12-14

- Q: Which toolkit to spike first? → A: iced.
- Q: One GUI on every target, or two? → A: Two: iced for desktop, laptop, browser and
  phone; Bevy for VR only.
- Q: Is GPU frame import part of this spec or a follow-up? → A: Part of the contract now,
  "so it cannot be forgotten": the GPU path is a required method of the frame contract, and
  both GUIs implement it in this spec.
- Q: Where does new logic go while the move runs? → A: Into the core, once the sign-in
  step has set the pattern (other threads included).
- Q: Where do the builds run? → A: On ali-desktop for all of it, keeping disk use down,
  sharing target directories where possible, and removing worktrees as changes merge.

## Assumptions

- The plan's 15 steps are the migration order: measure; contracts and core skeleton; client
  port and executor; settings; sign-in and session; rooms; timeline; unread and
  notifications; text drafts; encryption; calls (two steps, the second for video frames);
  share, OBS, sounds and key bindings; rename the app crate to `photon-bevy`; spike the
  second GUI.
- After step 5 sets the pattern, steps 3 to 13 can run in parallel threads.
- New logic written while the migration runs goes into the core, not into Bevy systems,
  from the moment the sign-in step lands; this applies to every thread (Alison,
  2026-12-14).
- All builds and tests run on ali-desktop (Alison, 2026-12-14), in git worktrees that are
  removed as their changes merge, with target directories shared through a small pool.
- The existing `ClientPort` trait, `FakePort`, `photon-platform` traits and the UI wake
  hook are reused, not replaced.
- Vendored crates follow their users: `vendor/str0m` stays with the call stack in the core,
  `vendor/bevy_winit` stays with the Bevy GUI.
- Long runs (measurements, full suites) happen on ali-desktop, per the standing rule.
- Out of scope: choosing the final GUI (this spec ends with a measured spike), phone builds,
  and a DOM-based browser GUI.
