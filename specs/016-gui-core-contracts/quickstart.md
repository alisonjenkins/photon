# Quickstart: validating spec 016

Long runs go on ali-desktop (standing rule); cloud fallback is said explicitly.

## Story 1: footprint before moving code

1. `cargo build --release -p photon-headless --features test-control` and the release Bevy build.
2. Start each, signed in, idle; run `scripts/measure-footprint.sh <pid> 600 > idle-<build>.csv`.
3. Join the same test call with one remote video; repeat for 10 minutes.
4. Expected: four CSVs (headless/Bevy x idle/call) with RSS, PSS, threads, CPU; growth
   over the run reported. Record them in `specs/016-gui-core-contracts/measurements.md`.

## Story 2: core has no GUI

1. `just check`. Expected: `check-crate-boundaries` passes, and fails if `bevy`, `winit` or
   `iced` is added to `photon-core` or `photon-api`, or a crate other than the GUI binaries,
   `photon-headless` and `photon-native` depends on `photon-core`.
2. `cargo test -p photon-core`. Expected: sign-in, open room and send pass against
   `FakeCore` with no window.

## Story 3: a GUI cannot miss a feature

1. On a scratch branch, add `fn show_reactions(&mut self, r: &ReactionsVm);` to
   `TimelineView`. `cargo check --workspace`. Expected: every GUI crate fails with
   "not all trait items implemented".
2. Add a default body to it instead. `just check`. Expected: `check-view-traits` fails.
3. In `photon-iced`, `type ScreenShare = Unbuilt;` compiles (`Unbuilt` is a local alias for
   `Unsupported<NotYetBuilt>`), and the core hides screen share on that GUI.

## Story 4: misuse does not compile

`cargo test -p photon-api --test compile_fail`. Expected: every case in `tests/ui/` fails
to compile with the expected error (send while signed out; mute before joining; room id
as event id; GUI implementing `PhotonCore`; redact without `CanRedact`).

## Story 5: zero copy

1. Call with one remote video (CPU decode). Expected: `frames_cpu_copied` equals frames
   uploaded by the GUI only; no allocation per frame in the contract (dhat test in core).
2. With the GPU import path built: VAAPI decode, `frames_cpu_copied` stays 0.

## Story 6: the iced spike

`cargo run --release -p photon-iced`; sign in, open a room, view a call tile. Measure as
in Story 1. Expected: figures recorded beside Bevy's; every unbuilt area is an
`Unsupported<NotYetBuilt>` line.

## Mutation testing: changed code only

1. On a PR branch: `just mutants-diff`. With no `.cargo/mutants-clean` marker it mutates
   what the branch changed since its merge base with `origin/main`: the changed lines, plus
   whole source files whose tests changed. Pass a commit to use another base.
2. Expected: no missed mutants in `mutants.out/changed-<pkg>` or
   `mutants.out/tests-changed-<pkg>`. Each miss gets a test, or an entry in
   `.cargo/mutants.toml` with a comment giving the reason.
3. Do not run `just mutants` on a whole crate for a PR: it takes hours. It is only for a
   crate that has never been mutation-tested.
