# Feature Specification: Stereoscopic (3D) Screen Sharing for Headset Viewers

**Feature Branch**: `spec/019-stereo-vr-share`

**Created**: 2026-12-19

**Status**: Draft (default format chosen by Alison 2026-12-19, see Decisions)

**Input**: Alison, 2026-12-19: "is it possible to make it so I can stream VR so that other
people with VR headsets get the proper stereoscopic view?", then "yes write a spec for that
please".

**Depends on**: spec 012 (`EncodedShareSource`, the encoded passthrough branch, the H.264
codec gate), spec 014 (headset game share on the Steam Frame; its stage 3 VR-view helper),
spec 009 US5 and its VR phase (Photon running as an `OpenXR` app; today only the
`spike_openxr` example exists), spec 010 (remote video is decoded only in the sandbox),
spec 011 (zero-copy GPU frames), spec 016 (core-first: logic in `photon-core` behind
`photon-api` traits).

## Why this exists

When Alison plays a VR game, a normal share shows other people a flat picture: one eye, or
the SteamVR mirror. Friends who are themselves in a headset could see the game the way she
does, in depth, if Photon sent both eyes and showed each half to the matching eye.

The cheapest way to do that with what calls already carry is **one video track holding both
eyes side by side (SBS)**: left eye on the left half, right eye on the right half. One track
keeps the two eyes in step frame for frame (two tracks would drift apart and hurt to look at),
reuses every part of the share pipeline that exists, and goes through the SFU, E2EE and
Element clients unchanged. What is new is small:

1. a way to **produce** an SBS picture of a VR game (or mark one that already is SBS),
2. a way to **say** "this share is stereo" that Photon viewers can read and others ignore,
3. a way to **show** it: each half in the matching eye on a virtual screen in a headset, and a
   sensible flat picture everywhere else.

## What viewers get

This is a 3D video on a virtual screen, like a 3D film, not a copy of the sharer's whole
field of view. A viewer's head movement moves them around the screen, not around the game.
Re-projecting the sharer's full view around the viewer's head would follow the sharer's head
motion, which makes people sick; it is out of scope.

## Outcome required

1. **Mark a share as 3D.** The share card has "3D: side by side" for any share (window,
   monitor, OBS stream). It is for content that already is SBS: a 3D video player, an SBS
   game mod, an OBS scene, SteamVR's VR View window set to both eyes. It costs nothing extra.
2. **Share a VR game in 3D on the Steam Frame.** The spec 014 stage 3 helper,
   `photon-vr-capture`, gains a stereo mode. It unwarps both eyes instead of one, packs them
   side by side in one NV12 dmabuf, and hands that to the same iris H.264 encoder. The picker
   shows "VR view (3D)" next to "VR view".
3. **Share a PC VR game in 3D** (desktop, Linux first). Stage 1 uses SteamVR's VR View
   window with outcome 1, so it needs no new code. Stage 4 can add an opt-in Photon `OpenXR`
   API layer (see Sources) if Alison wants it.
4. **Signal it.** A stereo share is marked in the bitstream and on the track (see Signalling),
   so a Photon viewer knows it is 3D before watching and on every frame while watching.
5. **Headset viewers see depth.** A Photon viewer in an `OpenXR` session sees the share on a
   world-locked virtual screen, with the left half in the left eye and the right half in the
   right eye. The screen can be moved, resized and set to flat, and it has a depth control
   (see Viewer, headset).
6. **Flat viewers see a normal share.** Photon on a monitor or a phone shows the **left eye
   only**, cropped and at the right aspect. A "Show both eyes" toggle shows the whole SBS
   frame. The tile carries a small "3D" badge, and "Watch in headset" when a headset runtime
   exists.
7. **Element and other clients** get an ordinary screen share whose picture is the SBS frame.
   Nothing breaks for them, and nothing is sent that they would trip on (see Interop).
8. **Stopping 3D** (toggle off, VR view (3D) stopped, share stopped) returns to a flat share or
   ends it. Encoder size and bitrate change with it.

## Measured targets

Steam Frame sharer, 1080p per eye at 30 fps (the default, frame 3840x1080), four-person
call, compared with spec 014's flat 1080p30 share of the same game. This is four times the
pixels of spec 014's 720p default, so these targets are provisional until stage 2 measures them:

- **SC-1:** Photon's added CPU on the sharer is no more than 1.5 times the flat 1080p share's.
- **SC-2:** the game's frame rate drops by no more than 4%, and its p90 frame time rises by no
  more than 1.5 ms.
- **SC-3:** added battery drain on the sharer is under 2.5 W. If stage 2 measures more, the
  share card names the figure next to the setting, and the 720p-per-eye option is one tap away.
- **SC-4:** upload is under 2.0 times the flat 1080p share's at the same per-eye quality
  (12 Mbit/s target, against 6).
- **SC-5:** the two eyes never show different frames: in a test pattern with a frame counter
  in each half, the left and right counters match on every presented frame (stereo
  sync is structural, so this is a regression guard).
- **SC-6:** headset viewer: Photon adds no render pass for the screen. The `OpenXR`
  compositor draws it from two quad layers, and Photon's GPU time per displayed frame while
  watching is under 0.5 ms more than with no share open. Its CPU is under 5% of one core more,
  including decode.
- **SC-7:** added glass-to-glass latency, headset to headset, is no more than spec 014 SC-4's
  (under 100 ms p95) plus 10 ms.
- **SC-8:** idle cost is zero: no extra layer, swapchain, helper or thread exists while nobody
  watches or sends a 3D share.

## Design

### Stereo format

One video track. Each picture holds both eyes side by side, **left eye first**.

| Setting | Default | Option |
|---|---|---|
| Packing | **Full SBS**: each eye at full size, frame twice as wide (Alison, 2026-12-19) | Half SBS: each eye squeezed to half width, frame the size of a flat share |
| Per-eye size | **1920x1080** (frame 3840x1080) (Alison, 2026-12-19) | 1280x720 per eye (frame 2560x720), the lower-cost option |
| Frame rate | **30 fps** | 60 fps on desktop sharers only |
| Bitrate | **12 Mbit/s** (twice flat 1080p's 6) | 7 Mbit/s at 720p per eye |
| Codec | H.264 only (see Fallbacks) | |

Each eye is a centre crop of the eye view to 16:9, so the screen reads like a 3D film and a
flat viewer's left-eye picture looks like a normal share. A square crop would show more of the
headset's field of view; it is an open question.

**Cost.** SBS doubles the pixels per frame at full packing. H.264 can't use the likeness
between the eyes (MVC and MV-HEVC can, but no browser or WebRTC stack decodes them), so the
bitrate for the same per-eye quality is about 1.7 to 2 times a flat share's. Encode time on a
hardware encoder scales with pixels, so the Frame's iris encoder does about twice its spec 014
work at the same per-eye size, and the 1080p-per-eye default is four times the work of spec
014's 720p default: about 2.4 ms of GPU per frame, estimated from framecorder's 0.6 ms. Stage 2
measures it. The setting shows the cost next to each choice, as spec 014 does for 1080p.
The lower 720p-per-eye option is shown with its saving.

**H.264 levels.** 2560x720 at 30 fps needs level 4.0 and 3840x1080 at 30 fps needs level 5.0.
Both fit iris and desktop VA-API encoders. 3840 is under the 4096 width limit that common
hardware decoders have. 60 fps at 3840x1080 needs level 5.1 and is not offered.

### Signalling

Two marks, each with its own job. Neither is a secret, but each is parsed as untrusted input.

1. **In the bitstream, on every keyframe (the truth while watching).** The sender puts two SEI
   NAL units before the first slice of each IDR:
   - H.264's standard **frame packing arrangement** SEI (payload type 45), with
     `frame_packing_arrangement_type = 3` (side by side),
     `content_interpretation_type = 1` (left view first), quincunx sampling off, and
     persistence until the next IDR. Standard players, recorders and decoders know it, and
     decoders that don't simply skip it.
   - a **Photon user-data SEI** (payload type 5, `user_data_unregistered`, with a fixed UUID
     owned by Photon). Its payload is a versioned, fixed-size record: version, packing
     (full or half), per-eye width and height, and an optional horizontal field of view in
     tenths of a degree that the viewer uses for its default screen size. The standard SEI
     can't say full or half packing (it assumes half), so this record says it.

   With E2EE on, both SEI units are encrypted like the rest of the frame, so only call members
   read them. They travel with the picture, so the layout changes exactly at the keyframe
   where it changes.

   spec 012's OBS gate drops every SEI (PR #269). It keeps dropping what OBS sends; Photon
   adds its own two SEI units after the gate, in the passthrough branch, when the share is
   marked 3D. A stereo SEI that OBS sends itself is ignored, not forwarded, so a stream can't
   claim a layout the user didn't choose.

2. **On the track (a hint before watching).** Remote shares are unsubscribed until watched
   (Alison, 2026-12-05), so a viewer needs to know before subscribing. The LiveKit track name
   carries it: today Photon publishes `video_screenshare`. A 3D share publishes
   `video_screenshare` with the suffix `;com.alisonjenkins.photon.stereo=sbs-full` (or
   `sbs-half`). Turning 3D on or off republishes the share track, which already happens when
   the share's size changes.
   - The SFU sees the name. It already sees the share's width and height, which reveal as
     much, so nothing new leaks to it. The hint never goes into Matrix events, so other
     homeservers don't learn it.
   - **Alternatives rejected:** LiveKit participant attributes need the
     `canUpdateOwnMetadata` grant, which Alison's lk-jwt-service may not give (T-verify-3).
     A field in the MatrixRTC membership event would be an unencrypted state event in the
     `org.matrix.msc3401.call.member` form Photon sends today, readable by every homeserver
     in the room. It also costs a membership update per toggle. When Photon moves to the
     Matrix v1.20 sticky `m.rtc.member` event (MSC4143 and MSC4354, encrypted in encrypted
     rooms), a field there becomes the better hint, and this spec should move to it.

   If the hint and the bitstream disagree, the bitstream wins. A hint with no stereo SEI after
   the first keyframe is shown as a flat share.

### Sources

| Source | Stage | How | Extra cost |
|---|---|---|---|
| Any share already SBS (window, monitor, OBS) | 1 | "3D: side by side" toggle on the share card adds the marks | none |
| PC VR, SteamVR | 1 | Share SteamVR's VR View window with "Both eyes" on, plus the toggle | SteamVR draws the mirror |
| Steam Frame, VR game | 3 | `photon-vr-capture` (spec 014 stage 3) unwarps both eyes and packs them into one NV12 dmabuf in one compute pass | a second eye in the same pass; about twice the encode |
| PC VR, any `OpenXR` runtime (Monado, WiVRn, SteamVR) | 4 (optional) | An opt-in Photon `OpenXR` API layer, in Rust, copies the app's projection layer images, both eyes, into a shared dmabuf at the share rate with one GPU blit | one blit per shared frame inside the game |

The stage 4 layer runs inside the game's process, and anti-cheat systems may flag it. It
is off unless the user installs it and enables it per game. Whether to build it at all is open
question 2.

### Viewer, headset (`OpenXR`)

Shown only when Photon is running as an `OpenXR` app: the VR phase of spec 009, on the Frame
or on a desktop with a PC VR headset.

- **Two quad layers, no render pass.** Photon imports each decoded SBS frame into one
  `OpenXR` swapchain image (spec 011 zero copy, from the spec 010 sandbox's GPU output). It
  then submits two `XrCompositionLayerQuad` layers with the same pose and size: one with
  `eyeVisibility = LEFT` and `subImage.imageRect` covering the left half, one with `RIGHT`
  and the right half. The runtime's compositor draws them at the display's rate, with its own
  reprojection, so the screen stays still and sharp at 90 Hz from a 30 fps video. Photon
  releases a new swapchain image only when a new video frame arrives. This is what keeps
  SC-6's GPU and battery cost near zero.
- **Screen.** World-locked, never head-locked. It opens 2 m in front at a size from the
  sender's field of view, or 2 m wide when none is sent. It can be grabbed, moved and resized,
  and its place is remembered per call.
- **Depth control.** Shifting the two `imageRect`s apart or together moves the zero-depth
  plane, for viewers whose eyes are further apart or closer together than the sharer's. It
  costs nothing. Default 0, range plus or minus 2% of eye width.
- **Flat in headset.** One button gives both eyes the left half. It is for comfort, and is
  also used automatically when the bitstream says flat.
- **Comfort.** The sharer's head movement shows as the picture moving inside the screen,
  like handheld 3D video. The screen starts at a modest size (about 40 degrees wide) to keep
  that comfortable. Stabilising it is an open question.
- **Seam.** If the `OpenXR` plugin Photon uses (`bevy_mod_openxr`, pinned to PR #212) can't
  submit extra quad layers, the fallback draws two eye-masked quads in Photon's own projection
  pass. That works but costs a render pass, and it misses SC-6 (T-verify-4).

**Browser (WebXR)** is a later stage: the WebXR Layers API's `XRQuadLayer` with layout
`stereo-left-right` does the same job in the wasm build, where the browser supports layers.

### Viewer, flat

The core computes a crop rectangle and the frontend draws that part of the frame's texture,
with no copy:

- left half by default, at its natural aspect (full SBS) or stretched back to double width
  (half SBS);
- the whole frame with "Show both eyes";
- the tile badge "3D", plus "Watch in headset" when `XrCaps::immersive` is true.

### Core-first seams (spec 016, constitution VI)

All logic is in `photon-core`. Frontends only draw rectangles and submit layers.

- **`photon-api`**
  - `share::StereoLayout { packing: Packing::{Full, Half}, eye_size: (u32, u32), fov_deci_deg: Option<u16> }`.
  - `ShareVm.stereo: Option<StereoLayout>` for the local share, and the same on the remote
    share view-model (the `ParticipantRow` share part).
  - `ShareApi::set_share_stereo(&self, call: &Call<Joined>, stereo: Option<Packing>)`.
  - `StereoViewApi::set_view(&self, call, user, StereoView::{LeftEye, BothEyes, Headset, HeadsetFlat})`
    and `set_depth(&self, call, user, offset_milli: i16)`.
  - `frontend::StereoPresentation`, published by the core: either a flat source rectangle,
    or a headset plan (left `imageRect`, right `imageRect`, screen pose and size). The Bevy
    and iced frontends implement a `StereoScreenView` trait. `Unsupported` is fine for iced
    until it has XR.
- **`photon-core`** (pure functions, unit-tested): build and parse the track-name hint
  (bounded, strict, anything unknown means flat); build both SEI payloads; reconcile hint and
  bitstream; choose the encoder size and bitrate from the setting; compute the crop and
  `imageRect`s from the layout, view and depth offset.
- **`elementium-codec` / `elementium-webrtc`**: insert the SEI units in the passthrough branch
  (`EncodedShareSource` stays unchanged; the marks are added after it). Republish with the
  new track name on toggle.
- **Decoder sandbox (spec 010)**: parsing the SEI is parsing remote bytes, so it happens
  inside the sandbox. The sandbox returns a small, typed `StereoLayout` beside each frame
  (fixed-size message, validated again by the parent), never raw SEI bytes.
- **Platform, per OS behind traits:** `elementium-platform::xr::XrRuntime` gains
  `supports_quad_layers()`. Layer submission is in the frontend's XR backend (`OpenXR` on
  Linux and Windows, WebXR on the web). Capture is `photon-vr-capture` on SteamOS, and the
  stage 4 API layer on Linux first.

### Fallbacks

| Situation | What happens |
|---|---|
| The call can't take H.264 (spec 012's codec gate) | The share goes out **flat, left eye** (a GPU crop), and the share card says "3D needs H.264; sharing in 2D". No stereo VP8: VP8 has no SEI, and a software VP8 encode at double width is too costly on the Frame. |
| Hardware encoder missing on the Frame | spec 014's software fallback, at 720p **flat**, with its cost warning, plus "3D needs the hardware encoder". |
| Encoder can't do 3840x1080 (level 5.0) | 720p per eye (2560x720, level 4.0), and the share card says so. |
| Viewer has no headset | Flat viewer (outcome 6). |
| Viewer's runtime refuses quad layers | Eye-masked quads in Photon's projection pass (costs a render pass), then flat-in-headset if that fails. |
| Viewer's decoder can't do the frame size (for example a phone at 3840x1080) | This is more likely with the 1080p-per-eye default. The sender doesn't know this per viewer. The viewer reports a decode failure, and the tile says "Too large to show here". Spec 012's simulcast-later work could add a flat or 720p-per-eye layer. |
| Hint says 3D, bitstream doesn't | Flat. |

### Interop with Element and other clients

- Element Call and Element X show a normal screen share whose picture is the SBS frame: two
  copies of the game, side by side, letterboxed into their tile. Nothing else changes for
  them. The track name suffix is ignored (T-verify-2 checks that they don't parse it).
- Standard SEI frame packing is also what VLC, ffmpeg and YouTube read, so a recording made
  from the call would play as 3D in those.
- An Element sender can't mark a share as 3D. A Photon viewer can still pick "Show as 3D
  side by side" on any remote share by hand (view-side only, nothing sent).
- Later, possibly: a second, flat (left eye) simulcast layer for non-Photon viewers. It
  costs one more encode, so it is not in this spec (open question 3).

### Security (constitution: memory safety first)

- No new C dependency. The SEI builder and parser are pure Rust, bounded, and fuzzed. The
  parser runs in the decoder sandbox.
- The track-name hint comes from the SFU and is treated as hostile: length-capped,
  exact-match grammar, and anything else means flat.
- The stereo layout can't make the viewer do anything costly beyond what a flat share of the
  same size does. Sizes are capped at 3840x1080 and checked against the decoded frame. A
  mismatch means flat.
- `photon-vr-capture` keeps spec 014's rules (file capability only on itself, seccomp, parent
  check, three commands). Stereo adds a mode flag to "start", nothing else.
- The stage 4 `OpenXR` API layer, if built, is Rust, opt-in per game, runs no network code,
  and only exports a dmabuf to Photon over a Unix socket that Photon created.

### Battery and performance

- Sharer: one encode of twice the pixels. There is no second track, no second encoder and no
  CPU copy. The default is 30 fps.
- Headset viewer: one decode, one swapchain image per video frame, and no per-frame render of
  the screen (quad layers). While the screen is closed the share is unsubscribed as now.
- Flat viewer: the same decode cost as a flat share of the same frame size. The crop is a
  texture rectangle, not a copy.

### Latency

SBS adds no stage. The eyes are in one frame, so there is no inter-track sync buffer. Encode
and decode time grow with the pixel count, which SC-7 bounds at plus 10 ms. The headset
viewer's compositor shows the latest frame at display rate, so Photon adds no frame of
buffering.

### Observability (constitution II)

Over OTLP: stereo on or off, packing and size, source (toggle, VR view, API layer), SEI
inserted per keyframe, hint versus bitstream mismatches, viewer mode (flat left, both,
headset, headset flat), whether quad layers or the render-pass fallback were used, the
viewer's GPU time per frame for the screen, and fallbacks taken with their reason. The
diagnostics overlay shows "3D SBS 3840x1080, iris H.264, zero copy" or names what is missing.

## Testing (constitution III: shown failing first)

- **Hint:** round-trips for `sbs-full` and `sbs-half`. Over-long, unknown, duplicated or
  malformed suffixes parse as flat (property test plus fuzz target).
- **SEI build:** the frame packing SEI matches a reference bitstream byte for byte
  (type 3, left first, persistence). The user-data SEI round-trips. ffmpeg's
  `-vf showinfo` on a test file reports "side by side" (fixture test, not on the hot path).
- **SEI parse in the sandbox:** fuzzed. Truncated, oversized and wrong-UUID inputs give
  `None`. The parent rejects a `StereoLayout` that doesn't match the decoded frame size.
- **Passthrough:** with 3D on, every IDR from a fake `EncodedShareSource` reaches a fake
  `MediaWriter` with the two SEI units before the first slice and the slices byte-identical.
  Non-IDR frames are unchanged. An OBS stream's own stereo SEI is dropped.
- **Toggle:** turning 3D on republishes with the suffixed name and changes the encoder size
  and bitrate. Turning it off restores both.
- **Reconcile:** hint on and SEI off gives flat after the first keyframe. SEI on and no hint
  gives 3D (a late joiner whose hint was missed still sees 3D).
- **Flat viewer:** the core's crop is the left half (full) or the left half at double width
  (half). "Show both eyes" gives the whole frame.
- **Headset plan:** `imageRect`s for full and half packing, with depth offsets at zero, plus
  and minus the maximum, clamped. Flat-in-headset gives both rects on the left half.
- **Headset (Monado, in CI where it already runs the `OpenXR` spike):** a test-pattern share
  with "L" and "R" and a frame counter in each half. A Monado screenshot of each eye shows "L"
  in the left eye and "R" in the right eye, with matching counters (SC-5).
- **Fallbacks:** codec gate without H.264 gives a flat left-eye share and the notice. No
  hardware encoder on the Frame gives flat software 720p with both notices.
- **Interop (manual):** Element Call in a browser shows the SBS share and keeps working.
  T-verify-2.
- **Hardware (manual):** SC-1 to SC-4 and SC-7 on the Frame, SC-6 on the Frame and on a desktop
  PC VR headset.
- Mutation testing on the changed code only.

## Stages

1. **Mark and view, flat and headset, no new capture.** The toggle, both marks, the flat
   viewer, the headset viewer with quad layers (needs the spec 009 VR phase for the headset
   part; the flat part ships first). Testable today from desktop with SteamVR's VR View or an
   SBS video.
2. **Measure** encode cost and bitrate on the desktop and, once spec 014 is on the Frame,
   there. Tune the defaults in the Stereo format table.
3. **Steam Frame VR game in 3D:** `photon-vr-capture` stereo mode. Waits for spec 014 stage 3.
4. **Optional:** the `OpenXR` API layer for PC VR without SteamVR's mirror window (open
   question 2).
5. **Later:** WebXR viewer in the wasm build; a flat simulcast layer for non-Photon viewers;
   moving the hint into sticky `m.rtc.member`.

## Verification tasks before implementation

- **T-verify-1:** SteamVR's VR View window on Linux (niri, Xwayland): can it be shared
  through the portal with both eyes showing, and are its halves the undistorted eye images?
- **T-verify-2:** Element Call and Element X ignore a share track name with a suffix, and play
  H.264 with frame packing and user-data SEI.
- **T-verify-3:** whether Alison's lk-jwt-service tokens grant `canUpdateOwnMetadata`.
  Only needed if the hint moves to participant attributes.
- **T-verify-4:** whether `bevy_mod_openxr` at the pinned commit can submit extra
  `XrCompositionLayerQuad` layers with `eyeVisibility`, and what upstream offers now.
- **T-verify-5:** the iris encoder's maximum width and level (needs 3840 at level 5.0 for the
  default, and 2560 at level 4.0 for the fallback).

## Out of scope

- Re-projecting the sharer's full field of view around the viewer's head (6DoF or 360
  streaming).
- Two separate eye tracks; MVC or MV-HEVC.
- Depth-plus-colour streams.
- Stereo webcams.
- Anaglyph (red and cyan) for flat viewers.
- Passthrough cameras.

## Decisions

1. **Default format (Alison, 2026-12-19):** full SBS at **1080p per eye** (3840x1080,
   about 12 Mbit/s), over full SBS at 720p per eye and half SBS. 720p per eye stays as the
   lower-cost option with its saving shown, and it is the automatic fallback when an encoder
   can't do level 5.0.

Defaults this spec takes, which Alison can overrule in review: left eye first; 16:9 centre
crop; 30 fps; flat viewers see the left eye; H.264 only, with a flat fallback; the hint in the
track name until sticky `m.rtc.member` lands.

## Open questions

1. Square or 16:9 crop per eye: square shows more of the game, 16:9 looks like a normal share
   to flat viewers.
2. Build the stage 4 `OpenXR` API layer (covers Monado and WiVRn, with an anti-cheat risk),
   or rely on SteamVR's VR View window for PC VR?
3. Is a flat simulcast layer for Element viewers worth one more encode?
4. Stabilise the sharer's head motion on the viewer's screen? This needs head pose per frame
   in the SEI, and is not in stage 1.
