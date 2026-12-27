---
description: "Tasks for spec 017: the iced GUI does everything the Bevy GUI does"
---

# Tasks: The iced GUI Does Everything the Bevy GUI Does

**Input**: `specs/017-iced-parity/` (spec.md, plan.md, research.md, parity-matrix.md)

**Tests**: mandatory (constitution III). Contract tasks add red contract-suite cases first;
iced tasks add a red `iced_test` view test and their `UserAction` coverage entries first.
Mutation runs cover only the diff.

**Where**: builds and tests on ali-desktop, one worktree per PR, pooled target dirs through
`scripts/build-slot.sh`, worktree removed when its PR merges. Branch from `main`; never from
a spec 016 branch. Pause with everything else while Alison is gaming.

**Format**: `[ID] [P?] [Story] Description (matrix rows)`. `[P]` = can run in parallel with
other `[P]` tasks in its phase. Every task is one PR unless it says otherwise. "Bevy
switches" means the same PR moves Bevy onto the new contract, deletes the Bevy-side logic,
and removes the files it no longer needs from `scripts/core-imports.allow`.

## Priority order

1. **Phase 1** first: it makes the rest compiler-checked.
2. **Phase 2** contract tasks in parallel, chat-related ones first (T014, T015, T018 unblock
   the most rows).
3. **Phase 3** (chat) and **Phase 5** (calls) lanes as their contract tasks land: together
   they are **dogfood parity** (T058).
4. **Phases 4, 6 to 9** after that, in parallel; **Phase 10** last.

---

## Phase 1: Make parity compiler-checked (US1)

- [x] T001 [US1] Boundary ratchet (plan §1): in `scripts/check-crate-boundaries.sh`, fail when a GUI file outside its wiring files names `photon_core` or the client port, with today's 59 Bevy files in `scripts/core-imports.allow`; fail too when a listed file no longer needs to be listed. Test with a fixture workspace as the script's existing tests do
- [x] T002 [US1] `RowParts` and `TimelineRow::draw` in `photon-api/src/parts.rs` (plan §2), destructuring with no `..`; extend `scripts/check-view-traits.sh` to `*Parts` traits; Bevy's timeline row drawing moves onto it; iced's timeline uses it
- [x] T003 [P] [US1] `RoomRowParts` and `TileParts` the same way; Bevy's room list and tile chrome move onto them; iced's room list and tiles use them
- [x] T004 [US1] `UserAction`, `WayIn`, `ControlId` in `photon-api/src/actions.rs` and `Frontend::way_in` (plan §3), listing every action the feature traits offer today; Bevy maps every one; iced maps what it has and declines the rest with `NotYetBuilt`; deny `clippy::wildcard_enum_match_arm` in both GUI crates
- [x] T005 [US1] Action-coverage suite in `photon-api/src/contract/actions.rs`, generic over a `GuiHarness`; Bevy harness over its headless app; iced harness over `iced_test`; `FakePort` logs requests for the check (FR-005)
- [x] T006 [P] [US1] `just parity`: prints each GUI's declined views, parts and actions with their reasons; a test branch that adds a row part and an action shows both GUIs fail to build (SC-002, recorded in the PR)

## Phase 2: Close the contract (US1)

Each task: contract methods and view-model fields in `photon-api` with contract-suite
cases, the implementation in `photon-core`, and Bevy switches.

- [x] T011 [P] [US1] Sign-out flow: `SignOutVm` with the only-keys warning (row 4)
- [x] T012 [P] [US1] Sync status: `SyncVm` and `restart_sync`, replacing Bevy's direct `poll_sync_status` / `restart_sync` and the `sync_retry` helper (row 6)
- [x] T013 [P] [US1] Encryption leftovers: `verify_user`, and the browser passphrase gate as a restore typestate (rows 8, 81)
- [x] T014 [P] [US1] `MediaApi`: pictures and avatars fetched and decoded in the core, shared as `Arc<[u8]>`; save and open files; replaces Bevy's `fetch_media` and the `picture`, `avatars`, `saved_file`, `download_name` helpers (rows 12, 36, 54, 56, 64)
- [x] T015 [P] [US1] Navigation: rail, switcher and room-step observables and actions (rows 14, 15, 16)
- [x] T016 [P] [US1] Reply labels inside `TimelineRow::quote` and the composer's reply state; drop the `reply_label` helper (row 33)
- [x] T017 [P] [US1] Links: `classify_link`, `copy_permalink` (rows 38, 39)
- [x] T018 [US1] Timeline actions still on the port: `edit` with a `CanEdit` capability, `open_thread` / `close_thread` with `ThreadVm`, `send_file` with moved `Bytes`, each with its own error enum (rows 47, 51, 52, 53)
- [x] T019 [P] [US1] `EmojiVm`: sections, search and recent emoji as shared data; picker grid layout stays per GUI (row 49)
- [x] T020 [US1] Shared native wiring `photon_native::wire` (plan §5, R7): keyring, store, sound output, notifications, network watch, file chooser, clipboard, OBS endpoint, telemetry, log file, diagnostics export; Bevy and `photon-headless` call it (rows 3, 7, 89 to 92)
- [x] T021 [P] [US1] Startup error strings into the core's strings; the GPU probe stays per GUI (row 5)
- [x] T022 [P] [US1] Audit and finish the device picker's contract: device lists and choice in `CallVm` (row 62)
- [X] T023 [P] [US1] OBS endpoint state on `CallVm::obs_endpoint` (it holds outside a share, so not on `ShareVm`); OBS wiring moved to `photon_native::obs`, so Bevy drops the `obs` helper import (row 70)
- [x] T024 [P] [US1] Call presence for the open room and unsupported-media notices per tile in `CallVm` (rows 72, 73)
- [x] T025 [P] [US1] `WatchVm` (controls calm while the mouse rests), from the `watch_calm` helper (row 76)
- [x] T026 [P] [US1] Settings page buttons as core settings actions (row 85)

**Checkpoint**: `scripts/core-imports.allow` lists only Bevy's 3D-only files, or is empty.

## Phase 3: Chat in iced (US2) - dogfood parity, part 1

- [x] T028 [US2] iced shell (plan §6): the Bevy layout's areas (rail, rooms, timeline, call stage) and a cards layer on a plain iced theme, one module and `Message` sub-enum per area; waits for spec 016's iced settings PR
- [x] T029 [US2] iced starts with no flags on the real account through `photon_native::wire`; the test-account and fake back-ends stay as flags (row 3)
- [x] T030 [P] [US2] Room list rows through `RoomRowParts`: avatars, badges, lit mentions, call people (rows 11, 12, 13)
- [x] T031 [P] [US2] Spaces rail (row 14)
- [x] T032 [P] [US2] Room switcher card and next/previous room keys (rows 15, 16)
- [x] T033 [P] [US2] Invite card, create-room and start-DM dialogs, reusing spec 016 T069's focusable checkbox and radio (rows 17, 18, 19)
- [x] T034 [US2] Timeline rows through `RowParts`: day dividers, folded notices, call rows with Join, send status, "New messages" line, read marking, older history keeping place, typing, edited mark, mention highlight, sender avatars, failure notice (rows 23 to 30, 32, 35, 36, 41)
- [x] T035 [US2] Message hover bar, reaction chips, reply (rows 33, 34, 40, 46)
- [x] T036 [P] [US2] Sync-lost banner (row 6)
- [x] T037 [US2] Links, permalinks and selectable message text, after spiking R2 (rows 37, 38, 39)
- [ ] T038 [US2] Composer: per-room and per-thread drafts, send, typing notices, Shift+Enter, IME, selection and clipboard, after checking R3; Alison's hand check of IME and paste (rows 42, 43, 44, 50)
- [x] T039 [P] [US2] Mention picker with avatars (row 45)
- [x] T040 [P] [US2] Edit (and Up edits the last message), delete with its confirm card (rows 47, 48)
- [x] T041 [P] [US2] Emoji picker (search, sections, recent) and colour emoji font (R4) (rows 49, 93)
- [x] T042 [US2] Threads panel: open, read, answer (row 51)
- [x] T043 [P] [US2] Attach a file through the portal; paste a picture with preview (rows 52, 53)
- [x] T044 [P] [US2] Pictures in messages, image viewer with zoom, save and open files (rows 54, 55, 56)
- [x] T045 [US2] Every keymap shortcut, the shortcuts help card, one focus model with visible rings (rows 86, 87, 88)
- [x] T046 [P] [US2] Desktop notifications (click opens the room), sound effects, save diagnostics, the sign-out card (rows 4, 89, 90, 91)

## Phase 4: Encryption in iced (US4)

- [x] T047 [P] [US4] Verification panel (this session, another user) and recovery panel (set up, key shown once, restore) (rows 80 to 83)
- [x] T048 [P] [US4] Browser passphrase gate (wasm build) (row 8)

## Phase 5: Calls in iced (US3) - dogfood parity, part 2

- [x] T050 [US3] Join and leave real calls through `photon-native`'s call builder from `wire` (row 58)
- [x] T051 [US3] Control bar (mic, camera, share, share audio, leave) and the open room's call presence with Join (rows 61, 73)
- [x] T052 [P] [US3] Device picker (row 62)
- [x] T053 [P] [US3] Tile chrome through `TileParts`: name pill, mute badge, speaking glow, avatar cards, unsupported-media notice (rows 63, 64, 72)
- [x] T054 [P] [US3] Grid and focused (speaker) views (row 65)
- [x] T055 [P] [US3] Tile menu: per-person volume, mute for me (row 66)
- [x] T056 [US3] Share prompt ("X is sharing, Watch"), start and stop a screen share, share audio and follow tab, what's-being-shared indicator (rows 67, 68, 69, 71)
- [X] T057 [P] [US3] Share from OBS (row 70): call-bar button and where-to-point line; a real OBS check waits for ali-desktop
- [ ] T058 [US2] [US3] **Dogfood parity check**, not a PR: the exploratory checklist's chat and call sections on iced with Alison's account on ali-desktop, a call with Element Call and one with Bevy, and the SC-005 measurements; results posted; this is a checkpoint, not the switch (Alison, 2026-12-18: switch only at full parity)

## Phase 6: Layout (part of parity)

- [x] T061 [P] [US2] Resizable panels, hide the room list, narrow and portrait layouts with the rooms drawer (rows 20, 21)

## Phase 7: Watch party (US5)

- [x] T065 [P] [US5] Chat folds while watching, new messages as cards, controls step aside when the mouse rests (rows 74, 75, 76)
- [x] T066 [P] [US5] Zoom into a share with wheel, keys and the zoom bar (row 77)
- [x] T067 [US5] Move the shell to `iced::daemon` (R5); pop a screen out into its own window; full screen (rows 78, 79)

## Phase 8: Zero-copy video in iced (US6)

- [x] T070 [US6] Spike R1, not a PR unless it lands a dependency bump: which wgpu iced's next release and development branch use, and whether a `shader` widget can reach the device for a DMA-BUF import; record the answer in research.md
- [x] T071 [US6] DMA-BUF import in iced's `FrameSink::show_gpu_frame`, one `unsafe` module to spec 011's bar (bounds checks, fuzzing, fallback); copy counter at zero (row 60, SC-006)
- [x] T095 [US6] A GPU frame that arrives before iced has drawn the call area (window minimised when the call starts) is refused for good and that track stays on CPU pictures: let the core retry the import once the device connects, or connect the device without a draw
- [x] T096 [US2] [US3] Room and person pictures where iced still draws an initial: room list rows and the rail (row 12), avatar cards on call tiles (row 64), through the picture cache from T044
- [x] T097 [US2] Selectable message text and copy in the timeline, deciding R2 (row 37)
- [x] T098 [US3] Frame pump in the core: hand each remote track's `FrameSlot` frames to the frontend's `FrameSink`, woken by the slot; iced calls it (rows 59, 60), Bevy's `call/tiles.rs` moves onto it

## Phase 9: Browser and phone (US8)

- [x] T075 [P] [US8] iced web build at parity: browser SSO, IndexedDB store, passphrase gate; the hosted copy switches from Bevy to iced
  - The hosted copy moved on 2026-12-27 (Alison: "update the old one"), in #1819; a sign-in saved by the Bevy page opens in the iced one. The gaps found by using the page in Chromium and Firefox were closed in #1731 to #1769, #1771 and #1778.
  - Left out in a browser, as it cannot work there: room key files (the SDK), windows of their own, sharing a part of a screen, camera effects, the soundboard, push to talk and more than one account (`IN_A_BROWSER` in the core has the settings).
  - Not tried: Safari, and a call in Firefox.
- [x] T076 [P] [US8] Touch input and a phone-sized layout (#1771, #1773 to #1777; tried at phone size in Chromium, not yet on a real phone or in Safari)

## Phase 10: Switch over (US9)

- [ ] T080 [US9] `photon-dev-hot` runs iced, once every parity matrix row is done or declined with a real reason (Alison, 2026-12-18: switch only at full parity)
- [ ] T081 [US9] At full parity: Bevy's desktop-only views become `Unsupported<VrOnly>`; delete Bevy's 2D-only code; Bevy keeps XR
- [ ] T082 [US9] Final measurements of iced and Bevy (XR) next to spec 016's, in `measurements.md`

---

## Dependencies & Execution Order

- T001 to T005 before any Phase 2 task (each Phase 2 PR shrinks the allowlist and adds its
  actions to the coverage suite). T006 any time after T005.
- Each drawing task waits for the contract tasks its rows list: T030 on T003 and T014; T031
  and T032 on T015; T034 on T002 and T014; T035 on T016; T036 on T012; T037 on T017; T040,
  T042, T043 on T018; T041 on T019; T044 on T014; T046 on T011 and T020; T047 on T013;
  T052 on T022; T053 on T003 and T024; T057 on T023; T065 on T025.
- T028 before every iced drawing task; T020 before T029 and T050.
- T058 needs Phases 3 and 5. T080 needs Phases 3 to 9 (full parity). T081 needs every matrix row
  done or declined with a real reason.
- T071 needs T070's answer.

## Parallel lanes

With three build slots on ali-desktop:

- **Lane A (chat)**: T014 → T034 → T035 → T038 → T040 → T042 → T044 …
- **Lane B (navigation and rooms)**: T015 → T030 → T031 → T032 → T033 …
- **Lane C (calls, once T020 and T028 land)**: T022 → T024 → T050 → T051 → T053 → T056 …

Small `[P]` contract tasks (T011, T012, T013, T017, T021, T023, T025, T026) fill gaps
between the long ones in any lane.

## Later: the look pass (US7, not part of full parity)

Deferred by Alison (2026-12-18: "Plain iced theme for now"). Planned when parity is done, as
its own small spec or an amendment here, starting with the blur and prism question.

- [x] T090 [US7] Design tokens in `photon_api::style` (R8); Bevy's `ui/style.rs` reads them
- [x] T091 [US7] iced theme from the tokens: floating islands, type scale, avatars, focus rings
- [x] T092 [US7] Signed-out screen with the Photon logo (row 9) (#1784)
- [x] T093 [US7] Message arrival rise and channel-switch fade, frames only while running (row 31) (#1786)
- [x] T094 [US7] Side-by-side screenshots against the redesign set in project files (#1785, #1788 to #1790)
