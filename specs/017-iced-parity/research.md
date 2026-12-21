# Research: iced Parity With Bevy (spec 017)

Each item says what is known, what is not, and the task that settles it. Items marked
**open** are spikes in tasks.md, each time-boxed to one PR.

## R1. DMA-BUF import in iced (answered 2026-12-19, T070)

**Known**: `photon-iced` is on iced 0.14, which renders through wgpu 27. Spec 016 T061
found wgpu 27's Vulkan back-end cannot import a DMA-BUF with a DRM format modifier, so
`show_gpu_frame` refuses with `NotOnThisPlatform` and the core falls back to lent pictures.
Bevy is on wgpu 30 and imports (now `crates/photon-gpu-import`, shared with iced since T071).

**Unknown**: whether iced's development branch or next release moves to a wgpu that can, and
when.

**Found** (read 2026-12-19; iced master at commit `1778a675d3183f40c2e7cc2ab3234fe03cdba734`,
committed 2026-12-11T19:21:31Z):

- iced master is `0.15.0-dev` and its root `Cargo.toml` has `wgpu = { version = "30", ... }`
  ([Cargo.toml](https://raw.githubusercontent.com/iced-rs/iced/master/Cargo.toml)). The bump
  commit is "Update `wgpu` to `0.30`", `9c0fbe571b2a82718a8dd6222244a2f104292892`, 2026-10-03
  ([commit](https://github.com/iced-rs/iced/commit/9c0fbe571b2a82718a8dd6222244a2f104292892)).
  Bevy here is on wgpu 30.0.2 (`Cargo.lock`), so iced master is on the same major.
- The latest release is 0.14.0 (2025-12-07, wgpu 27.0). There is no 0.15 tag and no release
  candidate yet. I found no date for 0.15; that is unknown.
- The `shader` widget reaches the device. `Primitive::prepare(&self, pipeline, device:
  &wgpu::Device, queue, bounds, viewport)` is the same on master and on 0.14.0, and
  `Pipeline::new(device, queue, format)` also gets it
  ([wgpu/src/primitive.rs](https://raw.githubusercontent.com/iced-rs/iced/master/wgpu/src/primitive.rs)).
  So `device.as_hal::<wgpu::hal::api::Vulkan>()` and `texture_from_dmabuf_fd` work from
  `prepare`, as in `gpu_import.rs`. On 0.14 the same code compiles but wgpu 27 has no modifier
  import.
- Catch: `gpu_import.rs` requires the device to have `VULKAN_EXTERNAL_MEMORY_DMA_BUF`. iced's
  compositor asks only for `SHADER_F16` (`required_features` in
  [wgpu/src/window/compositor.rs](https://raw.githubusercontent.com/iced-rs/iced/master/wgpu/src/window/compositor.rs))
  and has no setting to add more. So even master needs a small patch there (request that
  feature when the adapter has it). I did not check whether wgpu 30 `as_hal` needs extra
  cargo features beyond iced's defaults; unverified.

**Options, in order of preference**:

1. Move to the iced release that brings a new enough wgpu, when it ships.
2. Depend on iced's git development branch, pinned to a commit, if it already has one and
   the API churn is small.
3. Patch `iced_wgpu` in `vendor/` to expose the raw wgpu device for a `shader` widget, as
   `vendor/str0m` and `vendor/bevy_winit` are patched today. Only if 1 and 2 are months away.

**Decision** (Alison, 2026-12-19): option 2, and offer the patch upstream. Vendor it the way `vendor/str0m` and `vendor/bevy_winit` are vendored. Pin iced git master (wgpu 30) at a commit and carry a small patch
that requests `VULKAN_EXTERNAL_MEMORY_DMA_BUF`, because 0.15 has no date and 0.14 cannot import.
Keep the picture path until that lands. The pin is its own PR; T070 made no bump.

**Settled when**: T070 records which wgpu iced's development branch uses and whether its
`shader` widget can reach the `wgpu::Device` that a `hal` import needs. Until then iced keeps
the picture path, which already works.

## R2. Selectable message text (decided 2026-12-21, T097)

Bevy has its own selection over texture-backed text (`ui/text_select.rs`). iced 0.14's
`text` and `rich_text` widgets draw but do not select; `text_editor` selects (double-click
word selection is new in 0.14) but is an editing widget.

**Options**: a read-only `text_editor` per visible message (simple, but one editor per row
costs memory on long timelines); or a custom selection widget over the timeline's
paragraphs using iced's `advanced` text API (one widget, selection across messages, as
Bevy has). T037 measures the first on a 500-message timeline and falls back to the second
if it costs more than a few MB.

**Decision**: neither. The iced master pin (rev 1778a675, PR 750) has built-in selection:
`text(..).selectable(true)` and `rich_text(..).selectable(true)`. The runtime
(`UserInterface::update`) starts a selection on a left press no widget captures, runs a
`text::select` operation over every selectable paragraph as the pointer drags (a double
press takes words, a triple press lines), and on Ctrl+C (Cmd+C) that no widget captures
writes `text::copy`'s result to the clipboard, paragraphs joined by line breaks. That is
Bevy's behaviour (drag across messages, word/line presses, copy joined by lines) with no
widget of ours and no state per row: the selection lives in each paragraph the window
already holds, so it costs nothing on a long timeline. Message bodies (plain and with
mentions or links) are selectable; names, times, buttons and notices are not, as in Bevy.
The composer's editor captures Ctrl+C only when it has its own selection, so copying
message text works while the composer is focused. Tests: `tests/select_text.rs`.

## R3. Composer text input (open, T038)

iced 0.14 adds input method support (IME preedit) to `text_input` and `text_editor`. The
composer needs: multiline with Shift+Enter, IME, selection, clipboard, a caret position the
core can read for the mention picker (`mention_caret`), and paste of pictures (handled
outside the widget by the clipboard service). T038 checks each with a test and the hand
check spec 009 used for Bevy's composer (Alison: IME, selection, cut and paste).

## R4. Colour emoji (T041)

Bevy loads a colour emoji font itself (`emoji_font.rs`). iced draws text through
cosmic-text, which supports colour glyphs; iced can load extra fonts at start. T041 loads
the same font file Bevy uses and checks a reaction chip and the picker with a snapshot test.

## R5. Several windows (T067)

Popping a screen out needs a second OS window. iced supports several windows through its
`daemon` entry point, with one `view` per window id. The shell moves from
`iced::application` to `iced::daemon` in T067; nothing before that needs it.

Done in T067. The daemon opens no window itself, so the shell opens the main one with
`exit_on_close_request: false` and answers its close request by exiting; a pop-out answers
its own close request by putting the screen back. `Shell::view_of(window)` draws a pop-out
(or the main window while a screen fills it), `Windows` (`windows.rs`) is the bookkeeping,
and nothing in it touches a real window, so it is tested without a display. Full screen is
`window::set_mode`; iced reports no mode change back, so a full screen the user leaves with
the window manager's own key is not noticed until F11, Escape or the button is used.

## R6. Accessibility beyond the keyboard (open, tracked, not blocking)

Every control is reachable by keyboard (spec 016 R19, `FocusableButton`). Screen reader
support depends on iced exposing an accessibility tree (AccessKit); 0.14's release notes do
not list it. Bevy has no screen reader support either, so this is not a parity gap; it is
tracked for spec 015's accessibility story.

## R7. Platform services both binaries share (T020)

Bevy's `platform.rs` (962 lines) and `main.rs` wire: the keyring, store paths, the sound
output, desktop notifications (with click to open the room), the network watch, the file
chooser portal (`ashpd`), the clipboard, the OBS WHIP endpoint, OTLP telemetry, the log
file and diagnostics export. None of that needs Bevy. T020 moves it into `photon-native`
behind one `wire()` that returns the core, its call builder and the services, and both
binaries call it; the Bevy-specific glue (turning a notification click into a Bevy message)
stays in Bevy as a thin adapter. `photon-native` already names no GUI toolkit, and the
boundary script keeps it that way.

## R8. Design tokens (later look pass, T090)

Bevy's look lives in `ui/style.rs` (234 lines) plus constants in view files. T090 moves the
values (not the Bevy types) into `photon-api::style` as plain data: colours as sRGB, sizes in
logical pixels, durations in milliseconds. Each GUI converts them once into its own types.
