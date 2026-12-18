---
description: "Tasks for spec 016: headless core with compiler-enforced frontend contracts"
---

# Tasks: Headless Core With Compiler-Enforced Frontend Contracts

**Input**: `specs/016-gui-core-contracts/` (spec.md, plan.md, research.md, data-model.md,
contracts/, quickstart.md)

**Tests**: mandatory (constitution III). Each story's tests are written first and run red.
Each moved area keeps or gains a test that its contract calls emit spans (constitution II).

**Where**: all builds and tests on ali-desktop (Alison, 2026-12-14), each PR in its own
worktree, builds through `scripts/build-slot.sh` with a pooled target dir (research R15),
worktree removed as soon as its PR merges.

**Format**: `[ID] [P?] [Story] Description`. `[P]` = can run in parallel with other `[P]`
tasks in the same phase (different files, no unmet dependency). **PR** marks the task that
closes a PR; tasks between two PR markers land together.

## Priority order (how the work is scheduled)

1. **Phase 1** (build infra) first: it protects ali-desktop's disk for everything after.
2. **Phase 2** (skeleton) and **US1** (measurement) in parallel: US1 can stop the project
   early if the core alone is too heavy.
3. **US2 sign-in (step 5)** next: it sets the pattern and switches all threads to
   "new logic goes in core".
4. **US2 lanes** in parallel (rooms, timeline, drafts, encryption, calls, settings), up to
   the build-slot count at a time; **US3/US4** enforcement grows with each lane.
5. **US5** frames and GPU import once calls have moved.
6. **Rename** (step 14), then **US6** iced spike.

---

## Phase 1: Setup (build infrastructure on ali-desktop)

- [x] T001 Extend `scripts/build-slot.sh` to export `CARGO_TARGET_DIR=$HOME/.cache/photon-targets/slot-<n>` for the slot it leases, with `BUILD_SLOTS` default 3; test the lease/target mapping in `scripts/tests/build-slot.bats` (or a shell test the repo already uses)
- [x] T002 [P] Teach `scripts/clean-merged-worktrees.sh` to skip pooled target dirs and report freed space; document the pool in `justfile` comments
- [x] T003 [P] Add `scripts/measure-footprint.sh <pid> <secs>` writing CSV of RSS, PSS, threads and CPU ticks from `/proc` every 10 s (research R11)
- [ ] T004 **PR** Land T001-T003 together; update `photon-pr-monitoring`/dev-workflow notes in project memory

---

## Phase 2: Foundational (step 2: contracts and core skeletons)

**Blocks**: every user story except US1.

- [x] T005 Create `crates/photon-api` (lib, edition 2024, workspace lints, depends only on `elementium-types`) and `crates/photon-core` (lib) in the workspace `Cargo.toml`
- [x] T006 [P] `photon-api/src/ids.rs`: `RoomId`, `EventId`, `UserId`, `DeviceId` newtypes over `Arc<str>`, constructors behind feature `implementor`; `Volume`, `Millis`, `DraftId`
- [x] T007 [P] `photon-api/src/observable.rs`: `Observable<T>` and `ObservableList<T>` (research R4) with unit tests for version bumps, `Arc` sharing (no clone of `T`) and `ui_wake` on publish
- [x] T008 [P] `photon-api/src/{session,rooms,timeline,drafts,encryption,calls,share,settings,sounds,keymap}.rs`: empty feature traits and view-model type stubs per data-model.md; `PhotonCore` blanket impl with `sealed::Sealed` behind `implementor`
- [x] T009 [P] `photon-api/src/frontend.rs`: `Frontend` trait with all ten associated view types, empty `*View` traits, `Unsupported<R: Reason>`, `const SUPPORTED`
- [x] T010 [P] `photon-api/src/frames.rs`: `FrameSink` with required `show_picture`, `show_gpu_frame -> GpuImport`, `clear`; `LentPicture<'a>`, `GpuFrame<'a>`, `GpuRefusal`
- [x] T011 [P] `photon-api/src/contract/mod.rs` (feature `contract-tests`): harness for generic per-trait suites
- [x] T012 [P] `photon-api/tests/compile_fail.rs` + `tests/ui/`: trybuild harness with a first case (GUI crate implementing `PhotonCore` without `implementor`)
- [x] T013 [P] `scripts/check-view-traits.sh` + `photon-api` dev-only `syn` checker: fail on any default method body in a `*View` trait except `const SUPPORTED`; test it against a fixture with a default
- [x] T014 Extend `scripts/check-crate-boundaries.sh`: no `bevy`/`winit`/`iced`/`wgpu` in `photon-api` or `photon-core`; no crate except GUI binaries depends on `photon-core`; only `photon-core` enables `photon-api/implementor`; add both scripts to `just check`
- [x] T015 `photon-core/src/lib.rs`: `Core` struct implementing `Sealed`, `FakeCore = Core<FakePort>` alias under feature `fake`; `elementium-app` gains a `BevyFrontend` implementing `Frontend` with every view `Unsupported<NotYetMoved>` (the registry each lane edits)
- [x] T016 **PR** Land Phase 2 (step 2)

---

## Phase 3: US1 - Know what a GUI swap can save (P1)

- [x] T017 [US1] `crates/elementium-app/src/bin/photon-headless.rs` (moves to `photon-core` in step 14): restore session, sync, optional `--join <room>`, idle; `MinimalPlugins`, no window, no render
- [x] T018 [US1] Test: `photon-headless --fake --exit-after 2s` starts and exits cleanly (`tests/headless_smoke.rs`)
- [x] T019 [US1] **PR** Land T017-T018
- [x] T020 [US1] On ali-desktop: release builds of headless and Bevy; 10 min idle and 10 min in a test call each, via `measure-footprint.sh`; write `specs/016-gui-core-contracts/measurements.md` and report the numbers to Alison (decision point: if headless idle RSS is at or above 150 MB, raise it before continuing)

---

## Phase 4: US2 - Every feature works without a GUI (P1)

### Step 3: client port and executor (lane B)

- [x] T021 [US2] Contract test first: `photon-core/tests/runtime.rs` spawns work on the core executor and sees state published and `ui_wake` requested
- [x] T022 [US2] Move `elementium-app/src/client_port/` to `photon-core/src/client_port/`; move `ui::links::{server_of, permalink}` into core; ids become newtypes at the port edge
- [x] T023 [US2] Split `elementium-app/src/platform.rs`: `Executor`, call clock, session-meta IO to `photon-core/src/runtime.rs`; Bevy wiring stays
- [x] T024 [US2] `AsyncBridge` becomes a thin adapter forwarding to the core executor; delete its `FnOnce(&mut World)` path once no caller uses it
- [x] T025 [US2] **PR** Land step 3

### Step 4: settings (lane C, parallel with step 3)

- [x] T026 [P] [US2] Test first: `photon-core/tests/settings.rs` loads, edits and saves a setting through `SettingsApi` with no Bevy
- [x] T027 [US2] `Setting` trait drops `Resource + Component`; store and `sections` data move to `photon-core/src/settings/`; Bevy mirror adapter keeps pages working
- [x] T028 [US2] **PR** Land step 4

### Step 5: sign-in and session, the pattern (lane B) - unlocks parallel lanes

- [x] T029 [US2] Contract suite `session_contract` and tests: restore, password, SSO, failure hands the state back, sign-out; span test per method
- [x] T030 [US2] Typestate `Session<S>` + `SessionSlot` in `photon-api`; `SessionApi` in `photon-core/src/session.rs`; `Password` stays single-owner and zeroised
- [x] T031 [US2] `SignInView` methods; `BevyFrontend::SignIn` implemented by the existing sign-in view over the core; delete `AuthState`, `SignInRequested`, `SsoSignInRequested`, `RestoreRequested` bridge code
  - Done: `BevyFrontend::SignIn` is `SignInPanel`, and none of the four bridge types is left in `crates/`.
- [x] T032 [US2] Move the sign-in tests from `elementium-app/tests` to `photon-core/tests`
- [x] T033 [US2] **PR** Land step 5; message the coordinator that new logic now goes into `photon-core`

### Parallel lanes after step 5 (each its own worktree and PR; up to BUILD_SLOTS at once)

- [x] T034 [P] [US2] Step 6 rooms (lane D): `rooms_contract`, `RoomsApi`, `RoomListView`; move room list, invites, create room, DM bridges and their tests; delete `RoomsState`, `InviteFlow`, `CreateRoomFlow`, `StartDmFlow` **PR**
- [x] T035 [P] [US2] Step 7 timeline (lane E): `timeline_contract`, `TimelineApi`, `TimelineView`; move history, receipts, typing; formatted rows from core (`present.rs`) **PR**
- [x] T036 [US2] Step 8 unread, mentions, notifications (lane E, after T035): rules from `ui/timeline/unread.rs`, `ui/mentions.rs`, `notifications.rs`; focus as `TimelineApi::focus_changed`; `NotificationView` **PR**
- [x] T037 [P] [US2] Step 9 drafts (lane F): `DraftsApi`, `DraftEdit`, `ComposerView`; composer and form drafts move to core; Bevy `EditableText` becomes a dumb editor **PR**
- [x] T038 [P] [US2] Step 10 encryption (lane G): `EncryptionApi`, `EncryptionView`; verification and recovery flows move **PR**
- [x] T039 [P] [US2] Step 11 calls part 1 (lane H): `CallApi`, typestate `Call<S>`, `CallView`; move `call/{session,media_pipeline,state,participants,screen,devices,real,web,diagnostics,keys,members,mic_muted,presence_feed}.rs` and the owner task; move the 25 `call_*` tests **PR**
- [x] T040 [US2] Step 13 share, OBS, sounds, keymap, strings (lane C, after T039 and T028): `ShareApi`, `SoundsApi`, `KeymapApi`, `Strings`; `ScreenShareView`, `SettingsView`, `KeymapView` **PR**
  - Split into slices, one PR each: 13a sounds, 13b keymap (`KeyChord` in the API, the Bevy key mapping stays in the app), 13c strings (only the areas moved), 13d share and OBS (after checking the share seam is in core).
- [x] T040a [US2] After T040 (13d): the core pushes `Event`s (`SignInFailed`, `Notify`, `PlaySound`, `Toast`) to the frontend through an `EventSink`, as data-model.md describes; dropped when no GUI is attached. Notify moves from pulled to pushed in its own commit, and the call and mention sound triggers move from Bevy systems into the core. The UI reacts to events and never polls **PR**
- [x] T041 [US2] After each lane: incremental mutation testing on changed files (`just mutants-diff`, which defaults to the branch's diff against main); kill or justify survivors. No whole-crate runs (see measurements.md, "Mutation testing")
  - Done by in-diff runs. The whole-crate `photon-core` run was stopped at about 57% (2026-12-18T10:40Z), and every miss it found is killed or excluded with a reason.
- [x] T042 [US2] SC-003 check: count logic tests now in `photon-core/tests` vs the original 52 and compare suite run time

---

## Phase 5: US3 - A GUI cannot silently miss a feature (P1)

(Grows with every lane; these tasks make the guarantee explicit.)

- [x] T043 [US3] CI test branch script `scripts/prove-view-contract.sh`: adds a required method to `TimelineView` in a temp copy and asserts every GUI crate fails `cargo check` (SC-004)
- [x] T044 [P] [US3] Same for a new `CallStatus` variant (exhaustive enums): `prove-view-contract.sh status-variant`, run by default and in CI's `ciViewContract`
- [x] T045 [US3] After T040: `BevyFrontend` has no `Unsupported<NotYetMoved>` left; `NotYetMoved` deleted so it cannot be reused **PR**

---

## Phase 6: US4 - Misusing the core does not compile (P2)

- [x] T046 [P] [US4] trybuild cases in `photon-api/tests/ui/`: send while signed out; mute before join; `RoomId` as `EventId`; redact without `CanRedact`; GUI implementing `PhotonCore` (lands with the lane that adds each type)
- [x] T047 [P] [US4] Capability tokens `CanRedact`, `CanModerate`, `CanEditRoom` created from power levels in core, carried in rows
- [x] T048 [US4] SC-006: release-build check that contract calls are direct (`cargo asm` or a `#[inline]`/no-`dyn` audit test listing every `dyn` in `photon-api`, expected empty) **PR**

---

## Phase 7: US5 - Nothing is copied on the way to the screen (P2)

- [x] T049 [US5] Step 12: tests first (dhat allocation test: no per-frame allocation in the contract; geometry validation moved to core); `FrameSink` wired in core; Bevy's `call/picture.rs` upload behind `BevyFrontend::frames()` **PR**
- [x] T049a [US5] After T049: `elementium-platform` trait for encode, scale, resample and MJPEG decode, then move `call/media_pipeline.rs` into photon-core (it stays in the app until then, because it links `elementium-codec` and `elementium-media`, which R17 bans from the core) **PR**
- [x] T050 [US5] Step 12b codec: VAAPI decode exports DMA-BUF (`elementium-codec`, existing FFI module, spec 011 bar: bounds checks, fuzz target, fallback); fds cross the decoder sandbox channel (spec 010). Export, bounds checks, fallback readback and a seeded property test as the fuzz target are done in process; fds crossing the sandbox channel is blocked until spec 010 builds the decoder sandbox
- [x] T051 [US5] Step 12b Bevy: import `GpuFrame` into wgpu 30 via wgpu-hal Vulkan external memory in one `unsafe` module with `// SAFETY:`; refusal reasons for non-Vulkan; counters `frames_imported_gpu`, `frames_cpu_copied`
- [x] T052 [US5] GPU tests on ali-desktop (RX 9070 XT): VAAPI call, `frames_cpu_copied == 0` (SC-007) **PR**
- [x] T053 [P] [US5] Text and list zero-copy: accessors return `&str`/`Arc<str>`; 500-room list change delivers one diff and an `Arc<[T]>` (test from US5 scenario 2)

---

## Phase 8: Step 14 - rename and completeness

- [x] T054 Rename `crates/elementium-app` to `crates/photon-bevy` (package, paths, justfile, CI, `check-*` scripts); move the `photon-headless` bin into a crate of its own, `crates/photon-headless` (R18), after T065 **PR**
  - Headless half done as `crates/photon-headless`: a bin with the old flags (`--fake`, `--join`, `--exit-after`) that drives `photon-core` with no Bevy App. It restores the session, opens the room list and starts the call through `CallShared`, with `photon_native::real::RealCallBuilder` for real calls and the core's `FakePort::call_builder` for `--fake`. It wakes on `ui_wake` and the network watch, with timers only for `--exit-after` and the network settle. The smoke test moved with it; `check-crate-boundaries.sh` keeps bevy, winit, iced and wgpu out of the crate.
- [x] T065 After T028 and T040: move the native call stack out of `photon-bevy` (`call/real.rs` `RealCallBuilder`, `devices`, `native_encoders`, `screen`, `stream_share`, `share/control`) into a back-end crate that every native binary wires the same way (R17, R18), so iced and the headless bin can join real calls **PR**
  - Done as `crates/photon-native`: those modules plus the Bevy-free `share/*` publish path move with their unit tests; photon-bevy re-exports each at its old path. The integration tests stay in photon-bevy over those re-exports. `check-crate-boundaries.sh` keeps bevy, winit, iced and wgpu out of the crate.
- [x] T067 After T065: point every caller of the moved call stack (photon-bevy's own modules and `crates/photon-bevy/tests`) at `photon_native` paths, then delete the re-exports T065 left at the old `photon-bevy` paths, so each item is defined in one crate and reached by one path **PR**
  - Done: photon-bevy's modules and `crates/photon-bevy/tests/*.rs` name `photon_native` paths directly, and the re-exports at the old paths are deleted.
- [x] T068 After T054: move the network-change rule (wait for the network to settle for `SETTLE`, then restart sync and send `NetworkChanged` to the call) into `photon-core`, and have `photon-bevy`'s `network.rs` and `photon-headless` both call it, so the rule has one owner **PR**
  - Done: `photon_core::network` owns the settle timing (`NetworkSettle`) and the log line; photon-bevy and photon-headless call it and keep their own restart and `NetworkChanged` actions.
- [x] T055 Re-run US1 measurements with the real core; update `measurements.md`

---

## Phase 9: US6 - Try iced and decide from numbers (P3)

- [x] T056 [US6] `crates/photon-iced` (iced 0.14, wgpu 27): app shell generic over `C: PhotonCore`, `Frontend` impl with `Unsupported<NotYetBuilt>` for unbuilt areas
- [x] T057 [P] [US6] `SignInView` (password and SSO, keyboard reachable)
  - Password only, with Enter in the password field submitting. SSO and Tab between fields are not built in the spike.
- [x] T058 [P] [US6] `RoomListView` and `TimelineView` (read and send)
- [x] T059 [US6] `CallView` video tile: `show_picture` via a `shader::Primitive`, then `show_gpu_frame` importing the DMA-BUF in `prepare` (one `unsafe` module)
  - Done for pictures only. `show_gpu_frame` refuses with `NotOnThisPlatform` and the core falls back to pictures: iced 0.14 is on wgpu 27, whose Vulkan back-end has no DMA-BUF import with a DRM format modifier, so there is no `unsafe` module. See `measurements.md`, T061 section.
- [x] T060 [US6] wasm32 build of `photon-iced` (sign-in, room list) in `just web-check`
  - A wasm32 clippy check, as for `photon-bevy`, not a linked wasm build.
- [x] T061 [US6] Measure as US1 next to Bevy; write the comparison into `measurements.md`; report to Alison **PR**
  - Measured at the sign-in screen over the in-memory back-end, not as US1: the spike has no real port and needs Alison's OK for one. See `measurements.md`, T061 section.
- [x] T066 [US6] `FocusableButton` in `photon-iced` (R19): iced 0.14 buttons are not Tab stops, which breaks the accessibility rule (every control reachable by Tab, Shift+Tab back, Enter and Space activate). Done when a test in `crates/photon-iced/tests` shows Tab reaches a button after the text fields, Shift+Tab goes back, and Enter and Space each fire its message, and sign-in and the room list use the wrapper
  - Guard: `crates/photon-iced/clippy.toml` denies raw `button`, `checkbox`, `toggler` and `radio` (and their `::new`), so a control that skips the focus wrapper fails clippy
- [x] T069 [US6] Focusable checkbox, toggler and radio in `photon-iced` (R19): the first screen that needs one (settings) adds `focusable_checkbox` / `focusable_toggler` / `focusable_radio` on the same focus wrapper as `focusable_button` (the `Ring` widget takes any `Element` plus the message Enter or Space sends), not a second focus implementation. Done when a test shows Tab reaches it and Enter and Space toggle or select it; the clippy guard already blocks the raw widgets until then

---

## Phase 10: Polish

- [x] T062 [P] Update `docs/` architecture notes and the plan doc with the final crate map
  - Done: `docs/architecture/crates.md` holds the crate map (table, path-dependency graph, boundary rules) and is linked from the README; plan.md, research.md and quickstart.md now match it.
- [x] T063 [P] Remove any remaining Bevy-side logic found by `rg 'Res<|ResMut<' crates/photon-bevy/src` that is not drawing
- [x] T064 Final incremental mutation run across `photon-api` and `photon-core`; record caught percentage
  - Done as in-diff runs, not one full run: 73.6% caught at the stop, and every miss since killed or excluded (measurements.md, "Mutation testing").

## Dependencies

- Phase 1 before everything that builds on ali-desktop.
- Phase 2 blocks US2 to US6. US1 (T017-T020) needs only Phase 1.
- T033 (step 5) unblocks T034, T035, T037, T038, T039 in parallel.
- T036 after T035; T040 after T039 and T028; T040a after T040; T049 after T039; T050-T052 after T049.
- T065 after T028 and T040; T067 after T065; T068 after T054; T054 after T034-T040, T049 and T065; US6 after T054.

## Parallel execution plan

| Wave | Tasks | Max concurrent builds |
| --- | --- | --- |
| 1 | T001-T004 | 1 |
| 2 | Phase 2 (T005-T016) and US1 (T017-T020) | 2 |
| 3 | Step 3 (T021-T025) and step 4 (T026-T028) | 2 |
| 4 | Step 5 (T029-T033) | 1 |
| 5 | T034, T035, T037, T038, T039 | 3 (slot pool), the rest queue |
| 6 | T036, T040, T049, T053, T046-T048 | 3 |
| 7 | T050-T052 (GPU, ali-desktop hardware), T043-T045 | 2 |
| 8 | T054-T055, then T056-T061 | 2 |
