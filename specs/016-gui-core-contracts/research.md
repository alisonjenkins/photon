# Research: Headless Core With Compiler-Enforced Frontend Contracts

Decisions taken for spec 016, each with its rationale, the alternatives considered, and
what would make it worth revisiting (constitution VI: hard-to-reverse choices are written
down).

## R1. Crate split: `photon-api` + `photon-core`

- **Decision**: contracts (traits, view-model types, ids, typestates, `Unsupported`,
  capability tokens, contract test suites) live in `photon-api`; the implementation lives
  in `photon-core`. GUI crates depend on `photon-api` only; each GUI's binary is the single
  wiring point that names `photon_core::Core`.
- **Rationale**: a crate boundary is the only one the compiler enforces for other crates.
  With one crate, a GUI could reach a concrete type and bypass the contract.
- **Alternatives**: one crate with `pub(crate)` internals (rejected: GUIs could still name
  `Core` and its inherent methods); per-feature crates (rejected for now: more manifests and
  compile units for no extra enforcement; revisit if `photon-core` builds too slowly).
- **Revisit when**: `photon-core` incremental builds exceed the 3 s rebuild target.

## R2. Static dispatch by default

- **Decision**: GUIs are generic over `C: PhotonCore` (`struct BevyFrontend<C>`,
  `IcedApp<C>`), and `run<F: Frontend, C: PhotonCore>(f, c)` is monomorphised once per
  binary. Async contract methods return `impl Future<Output = ..> + MaybeSend` (RPITIT).
  `dyn` remains where a choice is made at run time: platform back-ends (`SecretStore`,
  `SoundOutput`, `CallMediaBackend`) and `ClientPort` inside the core.
- **Rationale**: Alison asked for zero-cost abstractions with compiler enforcement; static
  dispatch inlines across the boundary (SC-006). Exactly one real core type per binary keeps
  monomorphisation cost small.
- **Alternatives**: `Arc<dyn Trait>` everywhere like `ClientPort` today (rejected: virtual
  calls, and RPITIT is not object safe); an enum command bus as the contract (rejected: one
  giant match, no per-feature compile errors, and not what Alison asked for; an internal
  queue is still allowed behind the trait).
- **Note on constitution VI** ("a value or a trait object passed in"): generics satisfy the
  same intent (behaviour injected, not branched on).

## R3. Typestate at the API edge, enum inside

- **Decision**: lifecycles the GUI drives are typestates consumed by value:
  `Session<SignedOut> -> sign_in(self, ..) -> Session<SigningIn>`, `Session<SignedIn>`,
  `Call<Idle> -> join(self) -> Call<Joining>`, `Call<Joined>` (only it has `set_muted`,
  `share_screen`, `leave(self) -> Call<Idle>`). Async transitions return
  `impl Future<Output = Result<Session<SignedIn>, (Session<SignedOut>, SessionError)>>` so a
  failure hands the previous state back. Inside the core, state is an enum, because the
  async task must store whatever state it is in.
- **Rationale**: turns "acting in the wrong state" into a compile error (FR-014) while
  keeping the core's storage simple.
- **Alternatives**: runtime state checks returning `Err(WrongState)` (rejected: that is
  what the compiler should catch); typestate inside the core too (rejected: a value whose
  type changes cannot sit in one field without boxing).
- **GUI side**: a GUI holds `SessionSlot` (an enum of the typestates provided by
  `photon-api`) and matches on it; the match is exhaustive, so a new state breaks it.

## R4. State delivery: `Observable<T>`

- **Decision**: one generic `Observable<T>` in `photon-api`: `snapshot(&self) -> Arc<T>`
  (cheap `Arc` clone of the current value, replaced whole on change) and `version(&self) ->
  u64`. Long lists use `ObservableList<T>`: `snapshot() -> Arc<[T]>` plus
  `diffs_since(version) -> Option<Arc<[ListDiff<T>]>>`. The core calls `ui_wake::request()`
  after any publish. Implementation: `std::sync::RwLock<Arc<T>>` plus an `AtomicU64`; no new
  dependency.
- **Rationale**: one mechanism for every feature (DRY, FR-026); zero copy (FR-022);
  event-driven (FR-004). Today's `SharedStatus` in the call owner already works this way.
- **Alternatives**: `arc-swap` (rejected for now: one more dependency for a lock that is
  uncontended at UI rates; revisit if profiling shows contention); channels of full states
  (rejected: copies, and a slow GUI queues stale states).

## R5. Required view methods, enforced

- **Decision**: `*View` traits in `photon-api/src/frontend.rs` have no default method
  bodies. `scripts/check-view-traits.sh` (run by `just check`) fails if any `*View` trait
  method has a body; it uses the `check_view_traits` example in `photon-api`, which reads the source with
  `syn`, so it is exact, not a regex.
- **Rationale**: Rust has no lint for "no default methods"; a default would let a GUI skip a
  feature silently (User Story 3).
- **Alternatives**: review only (rejected: constitution VI wants scripts, not review);
  clippy custom lint (rejected: dylint needs nightly).
- **Note**: the workspace already denies `todo!`, `unimplemented!`, `unreachable!` and
  `panic!`, so stubs fail lints.

## R6. Explicit opt-out: `Unsupported<R>`

- **Decision**: `pub struct Unsupported<R: Reason>(PhantomData<R>)` implements every
  `*View` trait; `trait Reason { const WHY: &'static str; }` with named reasons
  (`NoCaptureOnPlatform`, `NotYetBuilt`). A blanket `const SUPPORTED: bool` on each view
  trait (true for real views, false for `Unsupported`) tells the core to hide the feature.
- **Rationale**: FR-010; greppable, reviewable, zero-sized.
- **Alternatives**: `Option<View>` (rejected: runtime, invisible in types).
- **Spike rule**: `photon-iced` uses `Unsupported<NotYetBuilt>` for every area it does not
  build, so the list of gaps is the list of those lines.

## R7. Sealing and capabilities

- **Decision**: Rust cannot seal a trait to exactly one *other* crate, so sealing is the
  compiler plus one script. `photon-api` defines `PhotonCore: sealed::Sealed`, and exports
  the `sealed` module only under a cargo feature `implementor`; `check-crate-boundaries.sh`
  fails if any crate other than `photon-core` enables that feature. Without the feature, no
  crate can name `Sealed`, so no GUI can implement the core (FR-017). `FakeCore` is the real
  `Core` over fakes, so there is no second implementation (FR-024). Capability tokens
  (`CanRedact`, `CanModerate`, `CanEditRoom`) are zero-sized types whose constructor is also
  behind `implementor`; the core creates them from room power levels and hands them out in
  the room view-model.
- **Alternatives**: unsealed traits (rejected: anything could implement the core and skip
  its rules).

## R8. Video frames and zero copy

- **Decision**: `photon-api` exposes `FrameSink` with an associated `type Gpu`, and two
  frame shapes: `LentPicture<'a>` (borrowed I420/NV12/RGBA planes, valid for one call) and
  `GpuFrame` (Linux: DMA-BUF fds, fourcc, modifier, plane offsets and strides, as borrowed
  `BorrowedFd`s; other OSes later). `photon-api` names no wgpu type, so each GUI imports
  with its own wgpu version: Bevy 0.20 is on wgpu 30, iced 0.14 on wgpu 27
  (crates.io dependency data, checked 2026-12-14).
- **Today's baseline**: the Bevy GUI uploads decoded I420 from the CPU (`call/picture.rs`:
  one single-channel texture, shader converts), and screen capture maps DMA-BUFs to the CPU
  (`photon-media` `DmaBufMapping`). So step 12 is zero-copy on the CPU side (lent, no
  new allocation), and true GPU import is new work that needs new `unsafe` (wgpu-hal Vulkan
  external memory) in each GUI. Spec 011 allowed new unsafe for GPU buffer import only if
  genuinely safe.
- **Alternatives**: an owned `Vec<u8>` frame (rejected: FR-020); a wgpu `Texture` in the
  API (rejected: pins every GUI to one wgpu version).
- **Update (Alison, 2026-12-14)**: GPU import goes into the contract now so it cannot be
  forgotten. `FrameSink::show_gpu_frame` is required and returns
  `GpuImport::{Imported, Refused(GpuRefusal)}`, where `GpuRefusal` is an enum of named
  reasons (`NoExternalMemory`, `UnsupportedModifier`, `NotOnThisPlatform`); a bare `false`
  is not allowed, so a GUI cannot skip it silently. The core counts refusals per reason.
  Step 12b builds the decoder export and the Bevy import; the iced spike imports too. The
  decoder sandbox (spec 010) passes DMA-BUF fds over its existing channel; the GUI process
  never maps them on the CPU.

- **Update (2026-12-22): CPU pictures are moved, not lent for one call.** iced uploads in its
  renderer's `prepare`, after the call has returned, so a lent picture had to be copied to be
  kept. The slot already owned each picture and dropped it after the call, so `CpuPicture`
  moves that buffer to the GUI instead. It is not the owned `Vec<u8>` rejected above: no
  pixels are copied to make it, and showing one still allocates nothing.
- **Update (T051, 2026-12-15): GPU frames are leased, not lent for one call.** The
  VAAPI decoder exports each pool surface's DMA-BUFs once per session, so the fds outlive
  a decode call. What a decode call bounds is the picture's *contents*: once the call
  returns, the decoder may decode into that surface again. A GPU frame is therefore a
  lease on a surface:
  - **What a lease holds.** Duplicated fds (`OwnedFd`), the plane layout, the surface id
    with the decode session's generation, and a release guard. No wgpu type and no
    `dyn`; the type lives in `photon-types` so the decoder crates need no
    `photon-api` dependency.
  - **Lifetime.** From hand-out until the GUI's GPU has finished reading the surface. The
    GUI drops the lease after its conversion's GPU work completes, never at submit. While
    a lease is live the decoder will not decode into that surface; dropping it sends the
    surface id back, and the decoder takes returns at the start of each decode call.
  - **One per track, latest wins.** The lease travels through the track's existing frame
    slot. A newer frame replaces an unshown one, which drops the older lease, so a slow
    GUI costs frames, never pool surfaces. The pool is sized so references, the decode
    target, the last-returned picture and one lease always fit.
  - **No GPU wait on the decode thread.** Audio and video decode share one loop, so the
    decode thread only dups fds and hands the lease on. The import and its GPU wait run on
    the GUI's side.
  - **`show_gpu_frame` takes the lease by value**, so a GUI can release it when its GPU work
    finishes rather than inside the call. This is the shape the sandboxed decoder of spec
    010 needs, so moving decode out of process changes no contract:
    - the fds cross the boundary over `SCM_RIGHTS`;
    - the release guard becomes an IPC message naming the surface and generation;
    - a release for an old generation is ignored;
    - if the GUI process goes away, the decoder treats every lease as released.
  - **Refusals.** A refusal is counted per reason. That track reads its pictures back to
    the CPU (`read_back`) and goes through `show_picture` until its sender changes: the
    latch is keyed by mid and cleared when the mid is forgotten, because the SFU reuses
    mids. `frames_imported_gpu` and `frames_cpu_copied` are counted per track.
  - **Import cache.** Surfaces are stable within a session, so the GUI may import each
    surface once, keyed by surface id and generation, and reuse that import.

## R9. Executor ownership

- **Decision**: `photon-core::runtime` owns the executor (the `Executor` in `photon-bevy/src/platform.rs`,
  formerly `elementium-app`, moves: tokio natively, the page's event loop on wasm32). Completions update
  core state and call `ui_wake::request()`; nothing receives `&mut World`.
- **Rationale**: FR-003. `platform.rs` (1,325 lines) mixes Bevy wiring with platform
  wiring and must be split: the Bevy half stays in the GUI.

## R10. The Bevy adapter during migration

- **Decision**: per area, one Bevy system (`sync_<area>`) reads `Observable::version()`
  and, when it changed, copies the `Arc` snapshot into a Bevy resource the existing views
  read. View code is untouched until step 14; request `Message`s become contract calls in
  the same PR that removes their bridge systems.
- **Rationale**: keeps the app working every step (FR-006) with the smallest diff.

## R11. Measurement method (step 1)

- **Decision**: `photon-headless` (first a bin of `photon-core`, since R18 the crate `crates/photon-headless`) signs in from the saved session,
  syncs, optionally joins a named call, and idles. `scripts/measure-footprint.sh <pid>`
  samples `/proc/<pid>/smaps_rollup` (RSS, PSS), `/proc/<pid>/status` (threads) and
  `/proc/<pid>/stat` (CPU ticks) every 10 s for 10 minutes and writes CSV. Run on
  ali-desktop for both the headless binary and the Bevy build (release profile), idle and in
  a call. Long runs on ali-desktop follow the standing rule.
- **Note**: until step 3, the headless binary links the existing `elementium-app` logic
  with `MinimalPlugins` (no window, no render); that measures the same thing without waiting
  for the move.

## R12. Text drafts

- **Decision**: the core owns draft text per field (`DraftId::Composer(RoomId)`,
  `SignInHomeserver`, `SearchQuery`) and accepts edits as `DraftEdit` (insert, delete
  range, replace all). GUIs keep their own widget for caret and selection and send edits.
  Passwords never become drafts: the sign-in view hands a `Password` (single owner,
  zeroised) straight to `Session::sign_in`.

## R13. Test migration

- **Decision**: the 52 integration tests that build a Bevy `App` move to `photon-core/tests`
  and drive the contracts against `FakeCore`; view-specific tests (layout, screenshots,
  focus order) stay with `photon-bevy`. SC-003 counts the moved share.

## R14. iced for the spike

- **Decision** (Alison, 2026-12-14): iced 0.14 (latest stable, released 2025-12-07). Its
  Elm-style `update`/`view` maps to contract calls and snapshots; `shader::Primitive::prepare`
  receives the `wgpu::Device` and `Queue`, which is where a GPU frame would be imported; it
  builds for wasm32. Sources: iced 0.14 release notes; `iced_wgpu` 0.14 `primitive.rs`.
- **Risk**: iced's last stable release is a year old; if a 0.15 lands during the work, the
  spike moves to it only if it is a drop-in.

## R15. Builds on ali-desktop with shared target directories

- **Decision** (Alison, 2026-12-14: everything on ali-desktop, keep disk down, share target
  dirs if possible, clean worktrees as changes merge): a pool of target directories, one
  per build slot. `scripts/build-slot.sh` already leases slot *n* of `BUILD_SLOTS`; it will
  also export `CARGO_TARGET_DIR=$HOME/.cache/photon-targets/slot-n`, so any worktree that
  holds slot *n* builds into that directory. Disk is bounded by the slot count (default 3
  slots, about 21 GB each) instead of growing with the number of worktrees, and sccache
  still shares dependency builds across slots. Worktrees are removed with
  `scripts/clean-merged-worktrees.sh` as soon as their PR merges.
- **Rationale**: one shared `CARGO_TARGET_DIR` for everything would serialise every build
  on cargo's directory lock and stop parallel lanes; a pool keeps up to N builds running
  while sharing directories between worktrees. Workspace crates rebuild when a slot moves
  to another worktree (paths differ), but registry dependencies stay built.
- **Alternatives**: per-worktree `target/` (today; rejected by Alison's ask: disk grows with
  worktrees); one shared dir (rejected: no parallelism).
- **Revisit when**: cargo's fine-grained build-dir locking is stable, which would allow one
  shared directory with parallel builds.

## R16. Step 5 (sign-in and session): where the code differs from the spec docs

- **Transitions are `SessionApi` methods, not methods on `Session<S>`.** Each takes the
  `Session<S>` by value and hands the next one back. `photon-api` cannot reach the client
  port, so a method on `Session<S>` could not do the work. The typestate still holds: a GUI
  that gave up its session cannot call anything with it.
- **Methods return a boxed `'static` future (`BoxFuture`).** The Bevy executor spawns a
  future and needs it to own everything. `impl Future + MaybeSend` borrowed `&self` and
  could not be spawned. `BoxFuture` is `Send` except on wasm32.
- **`cancel_sign_in`, `replace_sign_in` and `poll_session_ended` were added.** The
  sketches had no way to stop a single sign-on that waits on the browser, or to learn that
  the homeserver ended a session. `replace_sign_in` stops a waiting attempt because another
  starts at once. The view-model then stays `SigningIn` and never shows `SignedOut`, so a
  panel does not flicker. `cancel_sign_in` is the plain cancel and ends at `SignedOut`.
- **`SessionState` gains `SigningOut`.** Sign-out takes time, and nothing may sign in while
  it runs. `NeedsRecovery` is left to the encryption lane, which owns the recovery flow.
  `SessionVm` has no `sync` field yet: sync status arrives with the rooms lane.
- **One linear entry token.** `Core::new` returns `(Core, Session<SignedOut>)`, and
  `restore` takes that session. There is no `start()`, so no second signed-out session can
  be made. The constructors of `Session<S>` stay behind the `implementor` feature, which
  only `photon-core` enables. The `gui_builds_session` compile-fail case checks that a
  crate without the feature cannot build one. Cargo unifies features in one build, so
  `scripts/check-crate-boundaries.sh` is what keeps any crate but `photon-core` from enabling it.
- **`AuthState` and the sign-in request messages stayed at first.** They were a Bevy mirror of
  `SessionVm`, because many files still read them. T031 replaced `AuthState` with
  `SessionShown`, a copy of the `SessionVm` itself, and then deleted it.

## R17. Step 11 (calls): what the core may depend on, and how the app is split

- **Decision.** `photon-core` may depend on `photon-matrixrtc` and `photon-platform`
  (traits and types). It must not depend on the concrete back-ends `photon-webrtc`,
  `photon-media` or `photon-codec`. Each binary injects those at its single wiring
  point (`photon-bevy/src/assembly.rs` and the matching wiring in each other binary) through the existing `photon-platform` traits
  (`CallMediaBackend`, the capture and device traits). A new port trait is added only where
  no platform trait exists. The core does not route calls through `photon-client`.
  `scripts/check-crate-boundaries.sh` enforces the dependency rule.
- **Bevy-free logic moves, Bevy glue stays.** `remote.rs`, `controls.rs` and `owner.rs`
  are split: the logic goes to the core, and the Bevy resources and messages stay in the
  app as thin adapters that mirror core state. Where `controls.rs` reaches into
  `crate::share`, only what calls need now moves. The rest waits for T040, which plugs the
  share code into a seam the core leaves.
- **Rationale.** A second front end (iced, headless) must run a call without Bevy and
  without linking a media stack it did not choose. Traits and wire types are cheap and
  already shared with the wasm build; the back-ends are heavy, native-only and a choice per
  binary. Keeping `photon-client` out of the call path avoids a second route to the
  homeserver beside the `CallAccount` and `ToDevicePort` ports the calls already use.
- **Alternatives.** Let the core depend on the back-ends behind cargo features (rejected:
  features unify across the workspace, so a GUI that wanted no codec would still build it).
  Move everything call-related, back-ends included (rejected: it makes the core native-only
  and breaks the wasm build). Leave the owner task in the app (rejected: `CallApi` could
  then only forward to Bevy).
- **Staged, then moved (T049a).** `call/media_pipeline.rs` stayed in the app until it could
  encode, scale, resample and decode MJPEG without `photon-codec` or `photon-media`.
  It now reaches them through `photon_platform::CallEncoders`, a port of its own rather
  than the existing `VideoEncoderFactory`: the pipeline asks for a keyframe before it has the
  next picture, hands a webcam's JPEG straight to a hardware encoder when one takes it, gets
  several packets per picture, and encodes Opus. The app implements the port over the native
  codecs (`call/native_encoders.rs`) and passes it in; the pipeline lives in
  `photon_core::call::media_pipeline` on every target but wasm. Pure maths it shared with the
  codecs (`scaled_dimensions`, the channel downmix) moved to `photon-types`; resampling
  stays a port method because its implementation is in `photon-media`. Its unit tests run
  over `photon_platform::fake::FakeCallEncoders`; the app's `call_media_native` tests
  keep what only the real codecs show.
- **Moved to `photon-native` (T065).** The native call stack (`RealCallBuilder`, devices,
  `native_encoders`, screen backends, stream share, the share controls and publish path)
  lives in `crates/photon-native`, which names no GUI toolkit and builds on wasm for the
  share code the web call path shares. Bevy resources stay in `photon-bevy`: the share
  indicator is a plain state in `photon-native` wrapped by a resource there. The default
  stream-share pump spawner is a thread, not Bevy's I/O pool.
- **Revisit when**: a back-end needs a type the platform traits cannot express.

## R18. Where the headless bin lives

- **Decision.** `photon-headless` moves into a crate of its own, `crates/photon-headless`,
  not into `photon-core`. It depends on `photon-core` and on the native call back-end crate
  that T065 creates. It moves after T065, so it keeps a real `--join` the whole way.
- **Rationale.** Under R17 the core may not link `photon-webrtc`, `photon-media` or
  `photon-codec`; back-ends are injected at each binary's wiring point. A bin inside
  `photon-core` would make the core's package depend on them. A crate of its own is one
  more wiring point, wired the same way as the Bevy and iced apps.
- **Alternatives.** Move the bin into `photon-core` now (rejected: breaks R17, or drops the
  real `--join` until the call stack leaves `photon-bevy`). Keep restore, sync and idle in a
  core bin and the call in the Bevy bin (rejected: two bins with one job).
- **Revisit when**: the core gains a back-end-free call path that the bin can use alone.

## R19. iced 0.14 buttons cannot take keyboard focus (blocking gap)

- **Rule broken.** Every control, buttons included, is reachable with Tab; Shift+Tab goes
  back; Enter and Space activate it. In `photon-iced` Tab reaches text inputs only (PR #533),
  so the "Sign in" button and every room-list row are mouse-only. Until this closes, the iced
  GUI fails the rule and cannot ship as a Photon front end.
- **What iced 0.14 does.** Sources: `iced_core` 0.14.0, `iced_widget` 0.14.2.
  - `Focusable` (`iced_core/src/widget/operation/focusable.rs:7`) has `is_focused`, `focus`,
    `unfocus`. `Operation::focusable(id, bounds, state)` (`operation.rs:44`) is the hook a
    widget calls from `Widget::operate` (`iced_core/src/widget.rs:100`).
  - `focus_next` (`focusable.rs:165`) and `focus_previous` (`:122`) first run `count()`
    (`:83`), then walk the tree again; the Nth `focusable` call is the Nth stop, in tree
    order. A widget that never calls `operation.focusable` is not a stop.
  - `text_input` does call it (`iced_widget/src/text_input.rs:690-691`, `impl Focusable for
    State` at `:1554`). Only `text_input`, `text_editor` and a helper in `helpers.rs` use
    `focusable`.
  - `button` does not: its `operate` (`button.rs:257-273`) only reports a container and
    traverses; its private `State` (`:202`) holds `is_pressed` and nothing else; `update`
    (`:275`) handles pointer and touch only; `draw` (`:363`) has no focus style. `checkbox`,
    `toggler` and `radio` have the same gap (no `focusable` in them).
  - iced master (`0.15.0-dev`, `widget/src/button.rs`, fetched 2026-12-16) has no focus code
    in `button` either. Waiting for 0.15 does not close this.
- **Design: `FocusableButton` in `photon-iced`.** A widget that wraps an
  `Element` built from `button::Button` and adds focus:
  1. State in its own `Tree` (`tag`/`state`): `struct FocusState { focused: bool }` with
     `impl Focusable`. `children` is the inner button's tree.
  2. `operate`: `operation.focusable(self.id, layout.bounds(), &mut state)`, then
     `operation.traverse` into the inner button (so containers keep working).
  3. `update`: pass the event to the inner button first (mouse and touch press still fire
     `on_press`). A left press inside the bounds sets `focused = true`; a press outside clears
     it, as `text_input` does. When focused and not captured: `KeyPressed` of `Named::Enter`
     or `Named::Space` calls `shell.publish(on_press.clone())` and `shell.capture_event()`.
     Space fires on press, not release, to match `text_input`'s Enter handling.
  4. `draw`: inner button first, then `renderer.fill_quad` with a border-only `Quad` (2 px,
     theme primary) over `layout.bounds()` while focused.
  5. Delegate `layout`, `size`, `mouse_interaction`. Helper `focusable_button(content,
     message)` so call sites change by one word.
  6. Same wrapper (or a generic `Focusable<W>`) later covers checkbox and toggler if the GUI
     uses them; not built until a screen needs it.
- **Alternative rejected.** Handling Tab ourselves by tracking a "focused control" index in
  the shell: it forks the focus order from iced's tree order and breaks as soon as a
  scrollable or container reorders rows. The operation walk is the one source of order.
- **Open points.** `Enter` in a focused text input is `on_submit`; a focused button must not
  steal it, which the capture order in step 3 gives. Screen readers: iced 0.14 exposes no
  accessibility tree, so focus order and the ring are keyboard-only until that changes.
- **Effort.** ~1 day: widget (~150 lines), a headless test with `iced_test` for Tab then
  Enter and Space, and swapping the two buttons in sign-in and the room list.
