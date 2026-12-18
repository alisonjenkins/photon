# Implementation Plan: The iced GUI Does Everything the Bevy GUI Does

**Branch**: `spec/017-iced-parity` | **Date**: 2026-12-18 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/017-iced-parity/spec.md`, the
[parity matrix](parity-matrix.md) and [research](research.md).

## Summary

Bring `photon-iced` to parity with `photon-bevy` on flat screens in three moves:

1. **Close the contract** (Phase 2). Everything Bevy gets from `photon_core` helpers or the
   client port moves behind `photon-api`, Bevy switches over in the same PR, and a ratchet
   in the boundary script stops it coming back. Two new contract shapes make parity a
   compile error instead of a checklist: `*Parts` visitors for the pieces of a row or tile,
   and an exhaustive `UserAction` list that every GUI must map to a way in.
2. **Draw it in iced** (Phases 3 to 9), area by area, in parallel lanes, each lane starting
   once its contract task has merged.
3. **Switch over** (Phase 10): at full parity, Alison's daily client becomes iced and the
   Bevy GUI drops its desktop-only views (Alison, 2026-12-18). Dogfood parity (chat and
   calls) is a checkpoint on the way.

Nothing here touches spec 016's branches. Phase 2 is useful even if iced stalled: it
finishes spec 016's goal of a GUI with no logic in it.

## Technical Context

**Language/Version**: Rust, edition 2024, the toolchain from `flake.nix`.

**Primary Dependencies**: `iced` 0.14 (`tokio`, `advanced` features; `daemon` from T067),
`iced_test` 0.14 for view tests. Existing: `photon-api`, `photon-core`, `photon-native`,
`elementium-platform`. No new runtime dependency outside `photon-iced` except moving
platform wiring into `photon-native` (R7), which adds no crate to the workspace.

**Storage**: unchanged.

**Testing**: TDD per constitution III. Contract suites in `photon-api` gain cases for every
new method, run against the real core over `FakePort`. iced views are tested with
`iced_test` (no window); each `UserAction` is driven through the GUI's way in (FR-005).
Bevy keeps its screenshot checks. Mutation testing runs only on changed code
(`cargo-mutants --in-diff`).

**Target Platform**: iced on Linux first, then the BSDs, Windows and macOS as their decoder
sandboxes land (standing rule), wasm32 (US8), phones later.

**Performance Goals**: iced signed-in idle under 150 MB RSS and 0.5% CPU with 200 rooms; in a
call with two remote cameras under 300 MB; no frames between wake-ups.

**Constraints**: no new `unsafe` except the DMA-BUF import module (FR-013, spec 011's bar);
no polling (FR-011); every control a Tab stop (FR-010); strings, keymap and formatting
from the core (FR-007).

**Scale/Scope**: 93 parity rows; 48 need contract work, 45 can be drawn now. About 55
tasks, nearly all one PR each.

## Constitution Check

| Principle | How this plan meets it |
|-----------|------------------------|
| I. Errors name their cause | New contract methods get their own error enums (`EditFailed`, `SendFileFailed`, `MediaFailed`), not a shared string. |
| II. Observability designed in | Every new contract method runs in a span (spec 016 FR-012); iced's shell logs each `UserAction` it dispatches with its correlation id. |
| III. Tests first, shown to fail | Each contract task adds red contract-suite cases first; each iced task adds a red `iced_test` view test and its action-coverage entries first. Mutation runs on the diff only. |
| IV. Secrets never logged | Recovery keys and passphrases cross as the existing zeroising types; message text stays out of `Debug` (as `TimelineRow` does). |
| V. Memory safety | No new `unsafe` outside R1's import module; pure-Rust deps preferred. |
| VI. Code stays easy to change | GUI-free wiring in `photon-native` (R7); the boundary ratchet (FR-002); design tokens as data (R8). |
| VII. Current protocol | No protocol change; edits, threads and files keep the client's existing Matrix forms. |

## Design

### 1. The boundary ratchet (T001)

`scripts/check-crate-boundaries.sh` gains a source check: in `photon-bevy` and
`photon-iced`, only the wiring files (`main.rs`, `assembly.rs`, `platform.rs`, `launch.rs`,
`test_account.rs`, `runtime.rs`) may contain `photon_core::` or name the client port. Bevy's
other 59 files that do today go in `scripts/core-imports.allow`; the script fails if a file
not on the list names the core, and also if a listed file no longer does (so the list
shrinks with each PR and cannot be padded). SC-001 is the list being empty.

### 2. `*Parts` visitors (T002, T003)

A view gets a whole view-model (`show_timeline(&TimelineVm)`), so a GUI can ignore a field
and still compile. For the pieces a GUI draws separately, `photon-api` adds a visitor whose
methods are required (the existing no-defaults check covers `*Parts` traits too), and a
`draw` function that destructures the row **without `..`**:

```rust
pub trait RowParts {
    fn header(&mut self, sender: &str, time: &str, avatar: Option<&MediaKey>);
    fn day(&mut self, day: &str);
    fn body(&mut self, body: &str, mentions_me: bool);
    fn quote(&mut self, quote: &str);
    fn reactions(&mut self, chips: &[ReactionChip]);
    fn thread(&mut self, link: &ThreadLink);
    fn attachment(&mut self, attachment: &Attachment);
    fn status(&mut self, status: SendStatus);
    fn edited(&mut self);
    fn actions(&mut self, actions: RowActions<'_>); // reply, edit, delete (with CanRedact)
}

impl TimelineRow {
    pub fn draw(&self, parts: &mut impl RowParts) {
        let Self { id: _, event_id, sender, time, body, status, day, thread, quote,
                   reactions, edited, editable, redact, attachment, kind, mentions_me } = self;
        // ...calls each part that is present
    }
}
```

Adding a field to `TimelineRow` breaks `draw` (no `..`), whose author adds a part method,
which breaks every GUI. The same is done for `RoomRow` (`RoomRowParts`) and call tiles
(`TileParts`: name pill, mute badge, speaking look, avatar card, unsupported notice).
Static dispatch only; `draw` inlines.

### 3. `UserAction` and the way in (T004, T005)

```rust
/// Everything a user can ask the core to do. Exhaustive inside the workspace.
pub enum UserAction {
    SignInPassword, SignInSso, CancelSignIn, SignOut,
    OpenRoom, NextRoom, PreviousRoom, OpenSwitcher, PickSpace,
    CreateRoom, StartDm, AcceptInvite, DeclineInvite,
    Send, Reply, Edit, EditLast, Delete, React, OpenThread, CloseThread,
    AttachFile, PastePicture, SaveFile, OpenFile, ViewPicture, CopyPermalink, OpenLink,
    LoadOlder, JoinCall, LeaveCall, ToggleMicrophone, ToggleCamera, PickDevice,
    StartScreenShare, StartStreamShare, StopShare, NextShareAudio, FollowActiveTab,
    WatchShare, SetParticipantVolume, MuteParticipantForMe,
    StartVerification, AnswerVerification, SetUpRecovery, RestoreRecovery,
    EditSetting, SaveDiagnostics, ShowShortcuts,
    // ...one per core action; T004 derives the full list from the feature traits
}

pub enum WayIn {
    Shortcut(KeyAction),         // a chord from the core's keymap
    Control(ControlId),          // a button or field the GUI's tests can find
    Menu(ControlId, ControlId),  // a menu and its entry
    Declined(&'static str),      // a Reason::WHY, greppable
}

pub trait Frontend {
    // ...existing associated types and accessors...
    fn way_in(action: UserAction) -> WayIn; // exhaustive match, no wildcard: T004 denies
                                             // clippy's wildcard_enum_match_arm in GUI crates
}
```

The action-coverage suite (T005) is generic over a small `GuiHarness` trait each GUI
implements for its tests (Bevy over its headless app, iced over `iced_test`): for every
`UserAction`, perform its way in against the real core over `FakePort`, and check the port
logged the matching request. A `Declined` action is skipped and reported. `just parity`
prints each GUI's declined areas, parts and actions, which is the live parity matrix.

### 4. Closing the contract (Phase 2)

Each Phase 2 task takes one Helper or Port row group, adds the methods or view-model fields
to `photon-api` with contract-suite cases, implements them in `photon-core`, switches Bevy
to them, deletes the Bevy-side logic, and shrinks the allowlist. Shapes, following spec
016's rules (typestate, newtypes, capabilities, shared not copied):

| Area | Contract addition |
|------|-------------------|
| Timeline | `edit(&EventId, String, &CanEdit)`; `open_thread(&EventId)` / `close_thread()` with a `ThreadVm` observable; `send_file(FileToSend)` where the bytes are `Bytes`, moved not cloned |
| Media | `MediaApi`: `picture(&MediaKey, Size) -> Observable<PictureState>` with decoded pixels shared as `Arc<[u8]>`, decoded in the core off the GUI thread; `save_file(&MediaKey) -> SavedFile`; `open_saved(&SavedFile)` |
| Navigation | `rail()` and `switcher()` observables; `step_room(Direction)`; space selection |
| Session | `SignOutVm` with the only-keys warning; `SyncVm` (lost, retrying) and `restart_sync()` |
| Encryption | `verify_user(&UserId)`; the browser passphrase gate as a typestate on session restore |
| Links | `classify_link(&str) -> LinkTarget` (open room, open URL); `copy_permalink(&EventId)` as `Event::CopyText` |
| Emoji | `EmojiVm`: sections, search results and recent emoji as shared data, `used_emoji(&str)` |
| Calls | device lists and choice in `CallVm`; room call presence; unsupported-media notices per tile; `WatchVm` (calm/idle) |
| Share / OBS | OBS endpoint state on `ShareVm` |
| Settings | page buttons (sign out, save diagnostics, telemetry target) as settings actions |
| Style | `photon_api::style` tokens (R8) |

### 5. Shared native wiring (T020)

`photon_native::wire(Options) -> Wired<C>` builds the real core over the real client, the
call builder, and the platform services (R7), and returns them with the restored session
slot. Both `photon-bevy` and `photon-iced` call it; `photon-headless` already does most of
it and switches too. GUI-specific glue (a notification click becomes a Bevy message or an
iced `Message`) is a closure passed in. This is what lets iced start with no flags on
Alison's real account (row 3).

### 6. The iced shell (T028)

Today `photon-iced` draws every built area in one column. T028 gives it the Bevy layout as
2D islands: rail, rooms, timeline with composer, the call stage, and cards (dialogs,
pickers, settings, viewer) over a dim layer, using the design tokens. Navigation state
(which card is open, which panel has focus) is GUI state and stays in iced. Each area
lives in its own module with its own `Message` sub-enum, so lanes do not collide in one
file: `shell.rs` only routes.

Event driven as now: the core's `ui_wake` becomes `Message::CoreChanged`; animations
(arrival rise, fades, speaking glow) subscribe to frames only while one runs.

### 7. Order and lanes

```
Phase 1 (ratchet, parts, actions)  ──►  Phase 2 contract tasks (parallel, per area)
                                            │
T020 wiring ─► T029 real account            ├─► chat lane     T030–T046
T027 tokens ─► T028 shell ─────────────────►├─► calls lane    T050–T057
                                            ├─► crypto lane   T047–T048
                                            └─► look lane     T060–T062
                          dogfood checkpoint T058 (no switch yet)
                                            ├─► watch party   T065–T067
                                            ├─► GPU import    T070–T071 (after R1)
                                            └─► web/phone     T075–T076
                                    full parity ─► T080–T082
```

Up to three lanes build at once (ali-desktop's build slots), behind spec 016's remaining
mutation runs, and all pause when Alison is gaming. The chat lane goes first because it is
the bigger half of dogfood parity; the calls lane can start as soon as T020 and T028 land.

**Overlap with spec 016**: 016's last task builds the iced settings screen and T069's
focusable checkbox, toggler and radio, in `photon-iced`. T028 (shell) waits for that PR to
merge, or rebases over it; T033 (dialogs) reuses T069's widgets rather than building them.

## Project Structure

### Documentation (this feature)

```text
specs/017-iced-parity/
├── spec.md
├── plan.md            # this file
├── research.md
├── parity-matrix.md   # every Bevy feature, its contract state and iced state
└── tasks.md
```

### Source Code

```text
crates/photon-api/src/
├── parts.rs           # RowParts, RoomRowParts, TileParts and their draw fns (T002, T003)
├── actions.rs         # UserAction, WayIn, ControlId (T004)
├── contract/actions.rs# the action-coverage suite (T005)
├── media.rs           # MediaApi (T014)
├── navigation.rs      # rail, switcher, room steps (T015)
├── links.rs, emoji.rs # (T017, T019)
└── style.rs           # design tokens (T027)
crates/photon-core/src/   # implementations of each, Bevy-side logic moved here
crates/photon-native/src/wire.rs  # shared platform wiring (T020)
crates/photon-iced/src/
├── shell.rs           # routing only (T028)
├── theme.rs           # tokens -> iced Theme (T028)
├── rooms/ timeline/ composer/ call/ share/ crypto/ settings/ cards/
└── widgets/           # focusable_*, selectable text, emoji grid (T037, T041)
scripts/check-crate-boundaries.sh, scripts/core-imports.allow  # (T001)
```

## Complexity Tracking

| Addition | Why it is needed | Simpler alternative rejected because |
|----------|------------------|--------------------------------------|
| `*Parts` visitors next to whole view-models | A whole view-model lets a GUI skip a field silently | A `syn` check for `..` in GUI patterns is fragile and does not cover fields read by method |
| `UserAction` list kept beside the feature traits | Traits say what the core can do, not that a GUI offers it | Reviewing each GUI by hand is what spec 016 set out to stop |
| Moving platform wiring into `photon-native` | Both binaries need it; copying 1,000 lines breaks DRY | A new crate adds a boundary to police for no gain |
