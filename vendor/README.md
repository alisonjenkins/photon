# Vendored crates

Third-party crates Photon builds from this directory instead of crates.io,
through `[patch.crates-io]` in the workspace `Cargo.toml`.

Each one is the published crate's `src/`, licence and README, with the
`[[test]]`, `[[example]]` and `[dev-dependencies]` sections removed from its
`Cargo.toml` (their files are not copied), and any feature that named a
dev-dependency emptied. Local changes are separate commits,
so `git log -- vendor/<crate>` lists them.

## str0m 0.26.0

Change: a receiver resets its depacketizing buffers when the SSRC feeding a
mid changes, however the new SSRC was signalled.

Why: LiveKit reuses a mid for a participant who rejoins, announcing the new
SSRC with `a=ssrc` in the renegotiated offer. str0m resets the buffers only
for an SSRC it learns from the RTP mid header, so the new sender's packets,
whose sequence numbers start below the old sender's, were dropped as stale.
The rejoined participant stayed silent and frozen.

Second change (2026-12-03): when an m-line without simulcast announces a
different main SSRC with `a=ssrc`, the receive stream of the SSRC it replaces
is removed (`Streams::remove_superseded_streams_rx`, called from `update_media`
in `src/change/sdp.rs`; both marked `Photon change`).

Why: str0m added a second receive stream for the reused mid and kept the old
one. A keyframe request is addressed to "the receive stream of the mid", which
was whichever of the two a `HashMap` yielded first, so the PLI for a rejoined
participant could go to the SSRC nobody sends on any more and be ignored.

Third change (2027-01-01): a lost audio packet is asked for again when the other
side takes NACK for a payload without RTX (`StreamRx::nack_without_rtx`), with a
timer only while one is missing; and how long a missing audio packet is waited
for can be set for each media (`Rtc::set_reordering_timeout`).

Why: str0m asks only for what can come over RTX, which Opus never has. LiveKit
resends Opus on the main SSRC. How long a resend is worth waiting for differs from
sender to sender, and the configuration has one time for all.
`photon-webrtc/src/voice_through_loss.rs` fails without either.

Fourth change (2027-01-01): no padding while the desired bitrate is zero
(`Session::configure_pacer`, marked `Photon change`).

Why: with bandwidth estimation on, str0m fills every pause of a connection that
may send media up to 50 kbit/s. A call with the microphone silent and the camera
off sends almost nothing, and should stay that way: measured 177 kbit/s on the
wire instead of 10.

Fifth change (2027-01-02): bandwidth estimation gets going again after a bad
moment (`src/bwe/mod.rs`, `src/pacer/leaky.rs`). A change of what limits the
estimate is passed on although the estimate is the same; congestion is believed
in for three seconds at most without feedback; and a packet without a transport
sequence number is no part of a probe.

Why: LiveKit reports only on pictures. Once an upload was so slow that the camera
was left out, str0m heard nothing more, held on to the last it knew, which was
congestion, and never probed again: the camera stayed away for the rest of the
call. And voice took the place of most packets of a probe, so that it gave no
result. `just test-weak-network dip` shows it.

Drop it when a str0m release resets the buffers for an `a=ssrc` swap too,
leaves one receive stream on the mid, has both of the third change, sends no
padding at a desired bitrate of zero, and has all of the fifth: delete `vendor/str0m` and the patch
entry, then run `cargo update -p str0m`.

## bevy_winit 0.20.1

Change: a due update waits for the window's next frame only for 250 ms after
the last update, then runs without one (`src/missed_frames.rs`, and the
`Photon change` comments in `src/state.rs`).

Why: the runner runs one update per `RedrawRequested`. A Wayland compositor
sends no frames to a window it is not showing (another workspace, a locked or
blanked screen), so no update ran at all, not even for a wake or the reactive
timeout. Photon stopped half way through signing in until the window was
shown again: 90 minutes on 2026-12-01 while the screen was locked.

Second change (2026-12-02): `bevy_winit::any_window_shown()` reports whether
the compositor answered the last redraw request within the same 250 ms. Photon
uses it to stop decoding video previews nobody can see; winit reports no
occlusion on Wayland, so unanswered frames are the only signal there.

Drop it when a Bevy release keeps updating a window that gets no frames:
delete `vendor/bevy_winit` and the patch entry, then run
`cargo update -p bevy_winit`, and give `call::tiles::report_watched` another source
for whether the window is shown.

## ruma-html 0.10.0

Change: `Html::parse` bounds the tree one message can build. Past 256 levels of
nesting or 65,536 nodes, the rest of the message is read as plain text
(`src/limits.rs`). Freeing, serialising and sanitising a tree use loops.
All are marked `Photon change`.

Why: `matrix-sdk-ui` reads every formatted message with this crate, so its cost
has to be bounded by Photon rather than by whoever wrote the message. The
specification has clients keep 100 levels of nesting, so messages meant to be
read come out exactly as before.

`cargo test -p ruma-html` runs its unit tests. The published crate's `tests/`
are not copied, so run them from the crates.io source with this `src/` in place
after changing it. `photon-client/tests/message_markup_limits.rs` fails if the
patch entry stops applying.

Drop it when a ruma-html release that `matrix-sdk` uses bounds both: delete
`vendor/ruma-html` and the patch entry, then run `cargo update -p ruma-html`.

## env-libvpx-sys 5.1.3

Change: its bindings are generated with bindgen 0.72 instead of 0.68 (`Cargo.toml`). The
pre-generated bindings in `generated/`, which Photon does not use, are kept as published.

Why: bindgen 0.68 reads libvpx's structs as empty ones with clang 22 or newer, so
nothing that uses them builds. The last release is from 2023. The bindings 0.72 makes with clang 23 are those
0.68 made with clang 21, but for `unsafe` in front of each `extern` block.

Drop it when a release uses bindgen 0.72 or newer: delete `vendor/env-libvpx-sys` and the patch
entries in `Cargo.toml` and `fuzz/Cargo.toml`, then run `cargo update -p env-libvpx-sys`.

## iced_wgpu 0.15.0-dev (iced master 1778a675)

Not from crates.io: iced has not released 0.15, so `photon-iced` depends on iced's git
master pinned at commit `1778a675d3183f40c2e7cc2ab3234fe03cdba734` (2026-12-11), and this
crate replaces that commit's `iced_wgpu` through `[patch."https://github.com/iced-rs/iced"]`.
Its `Cargo.toml` has iced's workspace inheritance written out; `Cargo.toml.orig` is the
original. `cargo test -p iced_wgpu` cannot pass `--features image`, which iced's own `nudge`
tests need, so run its tests from an iced checkout with this change applied.

Change: the compositor requests `VULKAN_EXTERNAL_MEMORY_DMA_BUF` alongside `SHADER_F16`,
each only when the adapter has it (`optional_features` in `src/window/compositor.rs`,
marked `Photon change`).

Why: importing a DMA-BUF (a decoded video frame) as a wgpu texture through `wgpu-hal`
needs a device created with that feature, and iced's compositor creates the device with
`SHADER_F16` only, with no setting to ask for more (spec 017, research R1). Without it
photon-iced copies every video frame through the CPU. Bevy already asks for it
(`photon-bevy/src/call/gpu_import.rs`).

Second change: OpenGL is started only when no other backend gives a compositor (`new` and
`backend_attempts` in the same file).

Why: iced starts Vulkan and OpenGL together and wgpu then takes Vulkan, so the OpenGL driver was
loaded into every Photon and never drew anything. `WGPU_BACKEND` still picks one by hand.

Third change: the first headless renderer of a process is built with no other beside it
(`Headless::new` in `src/lib.rs`).

Why: tests open many headless renderers on many threads. On Windows, two threads that open the
first DirectX 12 devices of a process together can crash in Microsoft's shader converter
(`dxilconv.dll`), which took down a whole test program now and then.

Drop it when an iced release requests the feature (or lets an app ask for device
features), the change having been offered upstream: delete `vendor/iced_wgpu` and its patch
entry, move `photon-iced` to that release, and run `cargo update -p iced`.

## iced_winit 0.15.0-dev (iced master 1778a675)

From the same commit as iced_wgpu above, in the same way.

Change: in a browser, text is read from and written to the page's clipboard
(`src/clipboard.rs`, marked `Photon change`; `Cargo.toml` asks web-sys for it).

Why: iced had a stub there, which answers that there is no clipboard. In photon-iced's page
nothing could be copied, and no text pasted into any field. iced's event loop belongs to this
crate, so an app cannot do it from outside. Pictures are Photon's own
(`photon-native/src/clipboard.rs`).

Second change: also in a browser, a key pressed with Ctrl or the Super key types nothing, and
a letter pressed with Shift is told as its small letter too (`src/conversion.rs`).

Why: a browser tells the letter whatever is held, where the desktop back-ends tell a control
character or the plain key. Ctrl+J typed a "j", and shortcuts with Ctrl+Shift were not known.

Third change: a window that has no size yet is not given to wgpu (`src/window.rs`).

Why: Firefox tells the canvas's size only after the page has started, and wgpu panics on a
surface without one. iced checks this everywhere else.

Fourth change: also in a browser, a redraw is asked for once until it has come
(`src/redraw.rs`, and its callers).

Why: winit 0.30's web back-end cancels the animation frame that is waiting each time a redraw is
asked for. While pictures came in every frame, as when the screen is shared beside a camera, the
page was never drawn again and looked frozen.

Fifth change: also in a browser, the canvas says when the app wants text and where its text
cursor is (`src/typing.rs`, and two calls in `src/window.rs`).

Why: winit's web back-end does nothing when it is told that. No keyboard came up on a phone, and
nothing that takes more than one key press could be typed, such as Japanese. The page answers in
`photon-browser/src/typing.rs`.

Sixth change: on Windows, the window's icon is its big icon too (`src/conversion.rs`, marked
`Photon change`).

Why: winit has two icons there and iced sets the small one only, so the big one, which
Alt+Tab asks for, stayed empty. iced has no setting for it.

Drop it when iced has a clipboard on wasm, tells keys there as on a desktop, starts in Firefox,
draws while redraws are asked for, takes text from every keyboard and sets both icons on
Windows: delete `vendor/iced_winit` and its patch entry, and move `photon-iced` to that commit.
