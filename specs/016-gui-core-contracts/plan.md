# Implementation Plan: Headless Core With Compiler-Enforced Frontend Contracts

**Branch**: `plan/016-gui-core-contracts` | **Date**: 2026-12-14 | **Spec**: [spec.md](spec.md)

**Input**: Feature specification from `specs/016-gui-core-contracts/spec.md`. Alison's
answers (2026-12-14): spike iced; two GUIs (iced for desktop, laptop, browser and phone;
Bevy for VR only).

## Summary

Move every non-drawing behaviour out of `elementium-app` into a headless `photon-core`
crate, and make the line between core and GUI a set of trait contracts in a new
`photon-api` crate: feature traits the core implements, and one `Frontend` trait (with a
view trait per feature area, required methods only) that every GUI implements. Contracts
use static dispatch, typestate, newtype ids, sealed traits and capability tokens, so misuse
is a compile error at no run-time cost; state crosses as shared snapshots and video as lent
or imported frames, so nothing is copied. The Bevy app keeps working throughout as the
reference `Frontend`, then is renamed `photon-bevy`; an iced GUI (`photon-iced`) is spiked
last and measured against it. Step 1 measures the windowless core's memory before any
code moves.

## Technical Context

**Language/Version**: Rust, edition 2024, stable toolchain from `flake.nix` (cloud clippy
pinned to 1.97.1). Return-position `impl Trait` in traits (stable since 1.75) is used for
async contract methods.

**Primary Dependencies**: existing workspace crates (`elementium-client` over matrix-sdk
0.20, `elementium-matrixrtc`, `elementium-webrtc` with vendored str0m, `elementium-media`,
`elementium-codec`, `elementium-platform`, `elementium-web`). New: `trybuild` (dev, compile-
fail tests), `syn` (dev, the no-default-methods check). The spike adds `iced` 0.14 (wgpu
27, while Bevy 0.20 is on wgpu 30: see research R8). No new runtime dependency in
`photon-api` beyond `elementium-types`.

**Storage**: unchanged (SQLite natively, IndexedDB in the browser, per-setting JSON files /
`localStorage`).

**Testing**: `cargo test`, contract suites generic over each trait, `trybuild` compile-fail
tests, `cargo-mutants` incrementally on changed code, existing screenshot checks for the
Bevy GUI.

**Target Platform**: all project targets: Linux, Windows, macOS, OpenBSD, FreeBSD, wasm32
browser, aarch64 Linux (Steam Frame). Core and contracts build for all; `photon-bevy` for
desktop and XR; `photon-iced` spike for Linux and wasm32 first.

**Project Type**: desktop/browser/XR application in a Cargo workspace.

**Performance Goals**: no regression in the Bevy build's idle cost (about 1% CPU, no frames
between wake-ups); contract calls are direct calls in release builds (SC-006); zero CPU
frame copies on the hardware path (SC-007).

**Constraints**: RAM 300 MB hard / 150 MB stretch for the whole app; near-zero idle CPU
and GPU; no `unsafe` outside the existing FFI modules except GPU buffer import, which spec
011 allowed only where genuinely safe; constitution lints (no `unwrap`, `panic`, `todo`,
`as` casts, etc.) apply to all new crates.

**Scale/Scope**: `elementium-app` today is about 65,000 lines of source and 85 integration
test files (52 build a Bevy `App`); about 25,000 lines of logic move. 15 migration steps,
most of them one PR, several runnable in parallel after step 5.

## Constitution Check

*GATE: passed before Phase 0; re-checked after Phase 1 (below).*

| Principle | How this plan complies |
| --- | --- |
| I. Errors name their cause | Each feature trait has its own error enum (`SessionError`, `RoomsError`, ...) with specific variants and `#[source]`; the existing `ClientPortError` variants are kept, not flattened into a shared string. |
| II. Instrumentation | Every contract method runs in a `tracing` span named `api.<area>.<method>` with the session and correlation ids (FR-012); a test per area asserts the span exists. Wake counts stay exported by `ui_wake`. |
| III. Tests first, shown to fail | Every move starts with the contract test for that area failing against an empty core; logic tests move with their code and are re-run red-green where behaviour is rewritten. Mutation testing runs incrementally on each PR's changed files. |
| IV. Secrets never reach the log | `Password` and recovery keys keep single ownership and `Debug` redaction across the boundary; they never enter a snapshot type (data-model rule). |
| V. The Diagnosis Precedes The Fix | Step 1 measures before deciding; the GUI choice is made from step 15 figures, not assumed. A behaviour change found while moving code is fixed in its own PR with evidence, not folded into a move. |
| VI. Code stays easy to change | This feature is VI applied to the GUI: boundaries become traits, GUIs depend only on `photon-api`, `check-crate-boundaries.sh` grows the new rules, every boundary has a fake (the real core over `FakePort`). Hard-to-reverse choices are recorded in research.md. |
| VII. Current protocol | No protocol change. |

Result: PASS, no violations to justify. One tension noted: VI says "behaviour that varies
is a value or a trait object passed in"; this plan prefers generics over trait objects for
zero-cost dispatch. Both satisfy VI's intent (behaviour injected, not branched on); `dyn`
stays where the choice is made at run time (research R2).

## Project Structure

### Documentation (this feature)

```text
specs/016-gui-core-contracts/
├── spec.md
├── plan.md              # this file
├── research.md          # Phase 0: decisions R1-R14
├── data-model.md        # Phase 1: contract entities, typestates, snapshot rules
├── quickstart.md        # Phase 1: how to validate each story
├── contracts/
│   ├── core-api.md      # traits photon-core implements
│   ├── frontend.md      # the Frontend trait and view traits every GUI implements
│   └── frames.md        # FrameSink and the zero-copy frame contract
├── checklists/requirements.md
└── tasks.md             # Phase 2 (/speckit-tasks), not created here
```

### Source Code (repository root)

```text
crates/
├── photon-api/          # NEW. Traits, view-model types, ids, typestates, Unsupported,
│   ├── src/             #   capability tokens, contract test suites (feature "contract-tests").
│   │   ├── lib.rs       #   Depends only on elementium-types. No tokio, no GUI, no SDK.
│   │   ├── ids.rs
│   │   ├── observable.rs
│   │   ├── session.rs  rooms.rs  timeline.rs  calls.rs  share.rs  settings.rs  sounds.rs
│   │   ├── frontend.rs  # Frontend + *View traits + Unsupported<R>
│   │   ├── frames.rs    # FrameSink, LentPicture, GpuFrame
│   │   └── contract/    # generic suites: rooms_contract<R: RoomsApi>(..) ...
│   └── tests/ui/        # trybuild compile-fail cases (one per misuse, FR-019)
├── photon-core/         # NEW. Implements photon-api over elementium-client & co.
│   ├── src/             #   Owns the executor, state, call task, settings store, sounds,
│   │   ├── runtime.rs   #   unread rules, drafts, keymap actions, strings.
│   │   ├── client_port/ # moved from elementium-app (unchanged API, ids become newtypes)
│   │   ├── session.rs  rooms.rs  timeline.rs  unread.rs  notifications.rs  encryption.rs
│   │   ├── call/        # session, media_pipeline, state, participants, owner task, ...
│   │   ├── obs/  settings/  sounds/  keymap.rs  strings.rs  present.rs  network.rs
│   └── tests/           # the 52 Bevy-App logic tests, rewritten against the contracts
├── photon-native/       # NEW (T065). Native call stack: RealCallBuilder, devices, native_encoders,
│   ├── src/             #   screen, stream_share, share/ (control, publish, indicator). No GUI toolkit.
├── photon-headless/     # step 1 measurement binary (R18); photon-core + photon-native, no renderer
├── photon-bevy/         # RENAMED from elementium-app in step 14 (views, scene, XR, adapter)
├── photon-iced/         # NEW in step 15 (spike): sign-in, room list, timeline, video tile
├── elementium-client/ elementium-matrixrtc/ elementium-webrtc/ elementium-media/
├── elementium-codec/ elementium-platform/ elementium-web/ elementium-types/ ...  # unchanged
scripts/check-crate-boundaries.sh   # extended: core/api have no GUI deps; GUIs never depend
scripts/check-view-traits.sh        #   on photon-core; NEW: no default bodies in *View traits
```

**Structure Decision**: two new library crates (`photon-api`, `photon-core`), a native
call back-end crate (`photon-native`) and a headless bin crate (`photon-headless`), plus GUI
crates that depend only on `photon-api`; the binary crate of each GUI is the single wiring
point that names `photon-core`'s concrete type. Existing lower crates keep their names
(renaming them is out of scope). The final map is in `docs/architecture/crates.md`.

## Migration Steps

Each step is one PR unless noted, keeps the Bevy app working, starts from failing tests,
and deletes the Bevy-side code it replaces (FR-006). Parallel lanes after step 5 are marked.

| # | Step | Depends on | Lane |
| --- | --- | --- | --- |
| 1 | `photon-headless` measurement binary + script; record figures on ali-desktop | none | A |
| 2 | `photon-api` and `photon-core` skeletons: ids, `Observable`, feature traits (empty), `Frontend` + view traits (empty), `Unsupported`, sealed `PhotonCore`, contract-suite harness, trybuild harness; boundary and view-trait scripts in `just check` | none | B |
| 3 | Move `client_port` and the executor into core; ids become newtypes; `AsyncBridge` becomes a thin Bevy adapter | 2 | B |
| 4 | Settings: `Setting` loses `Resource + Component`; store and sections data move; Bevy mirror adapter | 2 | C |
| 5 | Sign-in and session through `SessionApi` + `SignInView`, typestate `Session<S>`; sets the pattern | 3 | B |
| 6 | Rooms and room list (invites, create room, DM) | 5 | D |
| 7 | Timeline, history, receipts, typing | 5 | E |
| 8 | Unread, mentions, notifications (focus as a command) | 7 | E |
| 9 | Text drafts into core state; Bevy widgets become dumb editors | 5 | F |
| 10 | Encryption, verification, recovery | 5 | G |
| 11 | Calls part 1: Bevy-free call modules move; owner task behind `CallApi`, typestate `Call<S>` | 3 | H |
| 12 | Calls part 2: `FrameSink`, lent pictures; Bevy upload moves behind it | 11 | H |
| 12b | GPU frame import: VAAPI decode exports DMA-BUF, Bevy imports it (one `unsafe` module), counters prove zero CPU copies | 12 | H |
| 13 | Share, OBS/WHIP, sounds, keymap actions, strings | 11, 4 | C |
| 14 | Rename `elementium-app` to `photon-bevy`; Bevy implements the whole `Frontend` | 6-13 | B |
| 15 | `photon-iced` spike: sign-in, room list, timeline, video tile; measured as step 1 | 14 | I |

Steps 1, 2 and 4 can start at once. After step 5, steps 6, 7, 9, 10 and 11 run in
parallel; 8 follows 7, 12 follows 11, 13 follows 11 and 4.

## Complexity Tracking

No constitution violations. Two costs accepted on purpose:

| Cost | Why accepted | Simpler alternative rejected because |
| --- | --- | --- |
| Two new crates instead of one | GUIs must be unable to name core internals (FR-007); a crate boundary is the only compiler-enforced one | One `photon-core` with `pub(crate)` internals still lets a GUI depend on the concrete type |
| Two wgpu versions in the workspace during the spike | iced 0.14 is on wgpu 27, Bevy 0.20 on wgpu 30 | Waiting for matching versions blocks the spike; `photon-api` exposes no wgpu type, so each GUI keeps its own |

## Post-Design Constitution Re-check

Re-checked after writing research.md, data-model.md and contracts/: still PASS. The design
adds spans per contract call (II), keeps secrets out of snapshots (IV), and every new
boundary has a fake that can refuse (VI and III: the fake core is the real core over
`FakePort`, which already returns errors).

## Plan Review (2026-12-14)

A review pass over spec, plan, research, data model and contracts. Findings and how each is
handled:

| # | Finding | Resolution |
| --- | --- | --- |
| 1 | Typestate stops local misuse, but a `Session<SignedIn>` can end remotely (token revoked, logout elsewhere). | Methods that take `&Session<SignedIn>` still return `SessionEnded` errors; `SessionVm` moves to `SignedOut` and the GUI's `SessionSlot` follows. Typestate is for the GUI's own mistakes, not server events. |
| 2 | Rust cannot seal a trait to one other crate. | Feature-gated `implementor` module plus a boundary-script rule (research R7). |
| 3 | iced 0.14 uses wgpu 27, Bevy 0.20 wgpu 30. | `photon-api` names no wgpu type; two wgpu builds only while both GUIs exist (complexity table). |
| 4 | Today no video reaches the screen without a CPU upload, and screen capture maps DMA-BUFs to the CPU (research R8). True GPU import is new work with new `unsafe` per GUI. | Alison (2026-12-14): in the contract now. `show_gpu_frame` is required with a typed refusal; new step 12b builds VAAPI DMA-BUF export and Bevy import; the iced spike imports too. |
| 5 | Lanes all start by editing `elementium-app/src/ui/mod.rs`, `Cargo.toml` and `assembly.rs`, so parallel PRs would conflict. | Step 2 lands every module and trait stub up front, so each lane edits only its own files plus one line in a registry. |
| 6 | Other threads (UX gaps, spec 015) keep adding logic to `elementium-app` during the move, which grows what must move. | Alison (2026-12-14): new logic goes into `photon-core` once step 5 lands, every thread. |
| 7 | Parallel lanes each need full builds (about 21 GB `target/` each), and the standing rule sends builds over 10 minutes to ali-desktop, one app-building agent at a time. | Alison (2026-12-14): everything on ali-desktop, disk kept down, target dirs shared where possible, worktrees removed on merge. Research R15: a pool of target dirs leased with the build slot. |
| 8 | `ClientPort` has default methods returning `Unsupported`, the opposite of the no-defaults rule. | Allowed inside the core (it is a back-end seam, not a GUI contract); listed so it is a conscious exception. The `*View` rule is unaffected. |
| 9 | The step 1 headless binary before step 3 still runs Bevy ECS (`MinimalPlugins`). | Accepted: it measures "no window, no render", which is the question; re-measured after step 14 with the real core. |
| 10 | "Core drives views" (`show_*` calls) is unusual for iced, whose `view()` rebuilds from state. | The iced views store the latest snapshot in `show_*` and render it in `view()`; no change to the contract. |
