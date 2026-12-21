# Feature Specification: Voice Tuning, Noise Suppression and Camera Effects

**Feature Branch**: `spec/020-voice-tuning-camera-effects`

**Created**: 2026-12-20

**Status**: Decided (Alison answered D1–D10 on PR 856, 2026-12-21); ready for the lanes

**Input**: Alison, 2026-12-20: "Can we add camera effects like background removal /
replacement? Also we need things like AI noise cancellation and stuff too that can give way
to things like easy effects if present. This may also be used by musicians and voice tutors
who need to hear things that might be classed as noise so it is important we do something
like Discord does where we can tune the input audio."

**Depends on**: spec 011 (zero-copy frames) and PR 298 / PR 341 (GPU MJPEG camera path and
its "Decode camera video on the GPU" switch), spec 013 (settings screen), spec 016
(core-first: logic in `photon-core` behind `photon-api` traits, the `Frontend` contract with
`Unsupported<Reason>`), spec 017 (iced parity: the iced GUI implements every new view),
spec 010 (sandbox policy, for what it does and does not cover here).

## Why this exists

Two separate gaps, one spec because they share a shape: an optional processing stage between
a local capture device and the encoder, which must cost nothing when off, must not fight
processing that already happens upstream, and needs a small, honest set of controls.

**Voice.** Photon sends the microphone to Opus almost untouched. Today, on the native path:

- there is no echo cancellation, so a person on speakers sends everyone's voices back;
- there is no noise suppression;
- `elementium-media/src/auto_gain.rs` has a careful AGC, but nothing in the call path calls
  it (only the browser asks for `autoGainControl`, in `elementium-web/src/devices.rs`);
- there is no input sensitivity (gate), so keyboard and fan noise is sent between phrases;
- the Opus encoder is always `Application::Voip`, mono, 48 kbps (`opus_codec.rs`,
  `MICROPHONE_AUDIO` in `photon-core/src/call/media_pipeline.rs`), which suits speech and
  is wrong for music.

The browser build gets the browser's own processing, all forced on, with no way to turn it
off.

Users split into two groups who want opposite things:

- **Most people** want their voice and nothing else: no fan, no keyboard, no dog, no echo.
- **Musicians and voice tutors** need everything the first group throws away: a sustained
  note (which noise suppressors treat as stationary noise and fade out), breath, the
  room's tone, an instrument's low end, quiet passages left quiet (no AGC pumping), loud
  passages left loud, and stereo where the source has it. Discord's "Studio" input
  profile and Zoom's "Original sound for musicians" exist for this reason.

And some people, Alison included, already process their microphone outside the app, in Easy
Effects or a PipeWire filter chain. Processing it a second time wastes battery, adds
latency, and stacked noise suppressors sound worse than one. (On 2026-12-15 a constant delay
in Alison's outgoing audio turned out to be Easy Effects, which is also why Photon should be
able to tell her where the delay is.)

**Camera.** People want to hide their room: blur it, remove it (a plain colour), or replace
it with a picture. Every mainstream call app has this.

## Outcome required

### Voice

1. **Input profiles**, like Discord's: one choice that sets everything below, with
   *Custom* appearing as soon as any single control is changed.
   - **Voice** (default): echo cancellation on, noise suppression Standard, AGC on,
     high-pass on, sensitivity automatic.
   - **Voice isolation**: as Voice, with noise suppression Strong.
   - **Music and teaching**: noise suppression off, AGC off, high-pass off, gate off, echo
     cancellation **on** with an opt-out toggle (D3), stereo when the input is stereo (a
     preference, D5), Opus in music mode
     (`Application::Audio`, 128 kbps stereo / 96 kbps mono, DTX off, FEC kept).
   - **Custom**: whatever the person set.
2. **Individual controls** (all on the Voice page, and the profile on the call's mic menu):
   - Noise suppression: **Off / Standard / Strong**. Strong has a "keep some background"
     limit (maximum reduction in dB, default unlimited), so a tutor can reduce a fan
     without losing a student's breath.
   - Echo cancellation: on/off.
   - Automatic gain: on/off.
   - Low-cut (high-pass) filter: on/off.
   - Input sensitivity: Automatic, or a manual threshold slider drawn over a live level
     meter (the gate), as Discord does.
   - Input volume.
3. **Mic test**: a live meter and "Hear myself" that plays back the *processed* microphone
   with the call's processing, so a tutor can hear exactly what students will hear before
   a lesson. Works outside a call.
4. **Switch mid-call** without a reconnect: the mic menu in the call has the profile
   choice. Changing it takes effect within one 20 ms frame (Opus reconfigures in place;
   stereo/mono changes renegotiate only if the track's channel count must change, see D5).
5. **Defer to upstream processing.** When the chosen microphone is already processed (Easy
   Effects' source, a PipeWire filter chain such as the RNNoise or DeepFilterNet LADSPA
   plugins, NoiseTorch, macOS Voice Isolation, Windows Voice Focus / Studio Effects, a
   phone's own voice processing), Photon:
   - turns its own noise suppression, AGC and high-pass to **Off (handled by …)**, naming
     the processor;
   - shows a one-line note on the Voice page and the mic menu: "Easy Effects already
     processes this microphone, so Photon leaves it alone." with "Use Photon's anyway";
   - keeps the person's own choice if they press "Use Photon's anyway" (remembered per
     device);
   - shows the chain's added latency where the OS reports it (PipeWire node latency), so
     "my audio is late" points at the right stage.
   Echo cancellation is handled separately (D4): by default Photon keeps its own echo
   cancellation on, because an upstream processor usually has no reference of what Photon
   is playing; a preference, "Defer echo cancellation to upstream processing", turns it
   off too.
6. **Nothing changes for receivers.** Processing is applied only to what this person sends.
   Photon never applies noise suppression to audio it receives.
7. **A visible "Music" badge** on the sender's mic chip in calls while Music and teaching is
   on (D6, decided yes), so the other side knows why a fan is audible.

### Camera

8. **Background effect**: **Off / Blur / Remove / Replace**.
   - Blur: Light or Strong.
   - Remove: a plain colour (default: the theme's surface colour).
   - Replace: a built-in picture or one the person picks.
9. **Self-view shows the effect**, so the person sees what others see. The camera's
   preview in Settings shows it too, outside a call.
10. **Quick access**: the camera button's menu in a call has the effect choice.
11. **Defer to upstream camera effects.** When the camera is a virtual one (v4l2loopback,
    OBS virtual camera, Alison's camera-fanout nodes) or the OS reports an active system
    effect (macOS Portrait / Studio Light via Control Center, Windows Studio Effects
    background blur), Photon defaults its own effect to Off for that camera and says why,
    with "Use Photon's anyway".
12. **No effect, no cost**: with the effect Off, the camera path is exactly today's path,
    including PR 298's GPU MJPEG path, with no extra copy, model or thread.

## Measured targets

Measured on a mid-range laptop CPU (the Steam Frame and a phone are measured in their own
lanes), release build, a 4-person call, against the same call with everything off:

- **SC-1 (idle):** with no call and no mic test, every stage below adds 0% CPU, 0 threads
  and 0 bytes of model memory. Models load when first used in a call and are dropped when
  the call ends.
- **SC-2 (voice, Standard):** noise suppression + echo cancellation + AGC + gate add
  under 2% of one core and under 8 MB RSS.
- **SC-3 (voice, Strong):** under 8% of one core and under 40 MB RSS (the model and the
  inference engine). Strong is offered on a phone only if it meets 8% there; otherwise
  phones show Standard and Off (with the OS's own processing, D8).
- **SC-4 (voice latency):** Standard adds at most 10 ms of algorithmic delay; Strong at most
  40 ms. The Voice page names the delay of the chosen setting.
- **SC-5 (Music and teaching):** a 440 Hz sine held for 10 s, a piano recording and a
  cello recording come out with their level within 1 dB of the input over the whole take
  (no suppression, no pumping), and content down to 40 Hz is kept.
- **SC-6 (camera, Blur at 720p30):** under 10% of one core on the CPU path, or under 3% of
  one core plus under 5% GPU on the GPU path; under 30 MB RSS for model, engine and
  buffers.
- **SC-7 (camera latency):** the effect adds at most one frame (33 ms at 30 fps).
- **SC-8 (budget):** Photon stays under the 300 MB hard RAM limit in a call with Strong
  voice and a camera effect both on. Both on is the worst case and is measured.

## Design

### Where the stages sit

```
mic capture ─► [upstream probe] ─► high-pass ─► echo cancel ─► noise suppress ─► AGC ─► gate ─► fold ─► Opus
                                                    ▲
playback mix (what Photon plays) ── reference ──────┘

camera ─► [upstream probe] ─► decode ─► segment (low res, ≤15 Hz) ─► composite ─► scale ─► encode
                                                                         └──────► self-view
```

The voice order is WebRTC's (filter, cancel echo, suppress, then gain, so AGC does not lift
noise and echo cancellation sees the signal it is trying to model). Each stage can be
bypassed on its own. A bypassed stage is not called at all.

Voice runs inside the existing microphone worker (`run_audio` in
`photon-core/src/call/media_pipeline.rs`), in 10 ms sub-frames of each 20 ms buffer, before
the Opus `AudioStage`. No new thread, no new wake-ups: it runs only when a frame arrives.

### Voice back-ends (pure Rust first)

| Stage | Choice | Why | Notes to confirm (R1–R4) |
|---|---|---|---|
| Echo cancel, AGC, high-pass | **`sonora`** (pure-Rust port of WebRTC's audio processing: AEC3, NS, AGC2, HPF; BSD-3-Clause; 0.3.0, 2026-11) | Same algorithms browsers use, no C++ | unsafe count, maturity, cost; fallback `aec3` crate (also a Rust AEC3 port, has per-node bypass) |
| Noise suppression, Standard | **`nnnoiseless`** (pure-Rust RNNoise; 10 ms / 480-sample frames at 48 kHz; also returns a voice probability) | Tiny, cheap, proven; two small `unsafe` casts for FFT speed | its voice probability also drives the automatic gate |
| Noise suppression, Strong | **DeepFilterNet 3** (MIT/Apache, code and weights) run by **`tract`** (pure-Rust ONNX inference) | Clearly better on non-stationary noise; has an attenuation limit, which is the "keep some background" control | measure CPU, RSS and latency; `deep_filter` crate pulls `hdf5` (C) for training only, so we load the ONNX models with `tract` directly, not that crate |
| AGC fallback | the existing `auto_gain.rs` | Already written and tested; use it if `sonora`'s AGC2 does not suit | it is unused today |
| Gate | ours, small | Manual threshold or automatic from RNNoise's voice probability | hold time and soft fade to avoid chopping word ends |

Not chosen: `webrtc-audio-processing` (C++ bindings), `ort` (ONNX Runtime, C++), Krisp
(proprietary), RNNoise C (`rnnoise-c`). Each would be the only C/C++ in the audio path.

Echo cancellation needs what Photon is playing: the playback mix in
`elementium-media/src/audio_playback.rs` writes each output buffer into a small ring that
the canceller reads as its far-end reference. AEC3 estimates the delay between the two
itself. The ring exists only while echo cancellation is on.

**Music and teaching mode** also changes the encoder, not just the stages: Opus
`Application::Audio`, stereo when the capture is stereo (the mono fold is skipped), higher
bitrate, DTX off. The `AudioProfile` for the microphone becomes a value built from the
current voice settings instead of the `MICROPHONE_AUDIO` constant.

### Upstream probe (defer, don't double-process)

A platform trait, one implementation per OS, answers "is this input already processed, by
what, and how late is it?":

- **Linux (PipeWire):** look at the chosen node and what feeds it, using
  `elementium-media/src/pipewire_nodes.rs`. Signs: `node.name` `easyeffects_source`
  (Easy Effects), a node made by `libpipewire-module-filter-chain` (the RNNoise and
  DeepFilterNet LADSPA set-ups), NoiseTorch's source, any `Audio/Source/Virtual` fed by a
  filter. Easy Effects can also be the *default* source without being named; Photon follows
  the default and probes what it resolves to. Latency from the node's `latency` params.
  Note that today the native mic opens through `cpal`, which cannot name a PipeWire node,
  so the probe reads the default source's node; opening the mic through PipeWire directly
  (as share audio already does in `pipewire_audio.rs`) is lane V2's job and makes the
  probe exact.
- **macOS:** `AVCaptureDevice.activeMicrophoneMode` (Voice Isolation / Wide Spectrum) and
  `isPortraitEffectActive` / `isStudioLightActive` for the camera.
- **Windows:** the endpoint's active audio effects (Voice Focus / Studio Effects) and the
  camera's Studio Effects state. To confirm (R7).
- **Android / iOS:** the OS voice processing Photon itself requests (D8: OS by default, a
  preference switches to Photon's own).
- **Browser:** the track's `getSettings()` for `noiseSuppression`, `echoCancellation`,
  `autoGainControl`, and `backgroundBlur` where the browser exposes it (Chrome on Windows
  can toggle it; on macOS and ChromeOS it can only be read).

The probe runs when the device is chosen or changes, and on the OS's device-change event,
never on a timer.

### Camera back-ends

**Segmentation model:** MediaPipe Selfie Segmentation (Apache-2.0, about 106 K parameters,
447 KB as float ONNX, input 256x144 landscape). Run by `tract` on the CPU, or by `burn`
with its `wgpu` backend on the GPU (D2: both paths are built). Not chosen: Robust Video Matting (GPL-3.0),
`ort` (C++).

Costs are kept down by:

- running the model on a small picture (256x144), at most 15 times a second, and less when
  the mask stops changing (a still person costs almost nothing);
- smoothing the mask over time and upsampling it with the full picture as a guide, so the
  low-res mask still gives clean hair edges;
- blurring at quarter size;
- loading the model on first use in a call and dropping it at call end.

**Two paths, chosen at run time:**

- **CPU path (stage 1, every OS):** the camera picture is decoded once to I420 (today's
  CPU fallback), segmented and composited on the CPU, then handed to the encoder. On
  Alison's set-up this is also the path her camera-fanout YUY2 nodes take today.
- **GPU path (stage 2):** keeps PR 298's zero-copy shape. VAAPI decodes the MJPEG into a
  surface, which is exported as a DMA-BUF and imported into wgpu (the importer from spec
  011 / `photon-gpu-import`), segmented and composited in a compute shader, and handed back
  to VAAPI for scaling and encoding. Self-view reads the same composited texture. This adds
  a VAAPI export and a wgpu-to-VAAPI import that do not exist yet; both are new `unsafe` of
  the kind Alison approved for spec 011 stage 3 (bounds-checked, fuzzed, with a fallback to
  the CPU path). Alison approved both paths on 2026-12-21 (D2); the rules above still bind
  the new `unsafe`.

When the effect is Off, neither path exists: the camera goes straight to the encoder as
today.

**Background pictures:** a few built in (small, compressed, in the binary or loaded on
demand), plus a picture the person picks through the existing file chooser. A picked
picture is decoded once with the pure-Rust `image` / `zune` decoders, scaled to the call's
size and kept as one frame. It is the person's own file, so it does not need the spec 010
sandbox (which is for media from other people); it is still size-limited and decoded with
limits set.

### Core-first seams (spec 016, constitution VI)

All logic lives in `photon-core`, behind `photon-api` traits. GUIs draw view models and
send edits; they do not run audio or video processing.

`photon-api` (new files, sorted inserts, per `docs/parallel-lanes.md`):

- `voice.rs`: `VoiceApi` trait with `voice(&self) -> &Observable<VoiceVm>`,
  `set_voice(&self, VoiceEdit) -> Result<(), VoiceEditError>`, `start_mic_test`,
  `stop_mic_test`. Types: `InputProfile { Voice, VoiceIsolation, MusicAndTeaching, Custom }`,
  `NoiseSuppression { Off, Standard, Strong { max_reduction: Option<Decibels> } }`,
  `Sensitivity { Automatic, Threshold(Decibels) }`, `Upstream { None, EasyEffects,
  FilterChain { name }, NoiseTorch, OsVoiceIsolation, OsVoiceFocus, Other { name } }`,
  `VoiceVm` (current settings, what is in effect and why, upstream and its latency, meter
  level for the mic test and the sensitivity slider, delay of the chosen setting).
- `camera_effects.rs`: `CameraEffectsApi` trait with `camera_effect(&self) ->
  &Observable<CameraEffectVm>`, `set_camera_effect(&self, CameraEffect)`. Types:
  `CameraEffect { Off, Blur(BlurStrength), Remove { colour }, Replace(BackgroundId) }`,
  `Backgrounds` list, upstream note, which path is running (CPU / GPU) for diagnostics.
- `Frontend` gains `VoiceView` and `CameraEffectsView` associated types (required methods,
  no defaults). The browser and phone frontends may answer `Unsupported<Reason>` for camera
  effects until their lanes land.

`photon-core`:

- `photon-core/src/api/voice.rs`, `photon-core/src/api/camera_effects.rs`: the trait impls.
- `photon-core/src/voice/`: the chain (stage order, bypass, profile → stages mapping,
  gate), sub-framing, the playback reference ring, Opus profile from settings.
- `photon-core/src/camera_effects/`: mask cadence, smoothing, compositor selection.
- Settings pages in `photon-core/src/settings/sections/voice.rs` and `camera.rs` (spec 013's
  framework as moved to core: `Setting`, `PageInfo`, `Row::choice/toggle/number/note`,
  `.hint`, `.action`). The Calls page keeps its device button; the Voice page sits next to
  it.

Platform traits (in `elementium-platform`, implementations in their own crates so a model
or engine never enters a build that does not use it):

- `EchoCanceller`, `NoiseSuppressor`, `GainControl` (one per stage, static dispatch).
- `UpstreamProbe` (per OS).
- `Segmenter` and `Compositor` (CPU and GPU implementations).

New crates: `photon-voice` (the `sonora` / `nnnoiseless` / `tract` back-ends) and
`photon-camera-effects` (segmenter and compositors). Cargo features let a build leave out
Strong suppression or camera effects entirely; a fake of each trait serves the core tests.

### Browser

- Stage 1: the existing getUserMedia constraints become the person's choices instead of
  being forced on (`echoCancellation`, `noiseSuppression`, `autoGainControl`, and
  `voiceIsolation` where offered). Music and teaching sets all of them false and asks for
  stereo. Camera effects: the browser's own `backgroundBlur` where it can be toggled;
  `Unsupported` otherwise.
- Stage 2 (D7, decided: build our own): run the same Rust stages compiled to wasm
  (`nnnoiseless`, `sonora`, and the segmenter in an AudioWorklet and a worker), reusing the
  desktop code, so the browser matches the desktop. The browser's own processing is then
  switched off under Photon's stages (all constraints false), and stays only as the
  fallback where the wasm stages cannot run.

### Phones and the Steam Frame

Phones have DSP voice processing that costs less battery than anything Photon can run on
the CPU. On Android and iOS, Voice and Voice isolation ask the OS for its processing
(Android's voice-communication source and effects; iOS's voice-processing I/O unit), and
Photon's own stages stay off unless the person picks them in a preference, "Use Photon's
voice processing instead of the phone's" (D8). Music and teaching asks the
OS for unprocessed input (Android's `UNPROCESSED` source; iOS measurement mode). The Steam
Frame is a Linux arm64 build and gets the Linux behaviour; Strong is measured there before
it is offered.

### Coexisting with camera-fanout and OBS

- Alison's camera-fanout serves decoded YUY2 on v4l2loopback nodes, and has a planned MJPEG
  slot (video16 "Webcam MJPEG - Photon") for PR 298's GPU path. A camera effect on a YUY2
  node uses the CPU path (the picture is already decoded, so there is nothing to save on the
  GPU decode side; the GPU compositor is still used when it is available, D2). On the MJPEG node,
  the GPU path keeps the zero-copy chain.
- Because these are v4l2loopback nodes, the probe sees them as virtual cameras and defaults
  the effect to Off with the note. That is the right default when OBS (with a background
  removal filter) is the source, and a one-click override when it is not. D9 makes this a
  preference, "Skip camera effects on virtual cameras", on by default.
- OBS shares via WHIP (spec 012) are never touched: effects are for the camera only.

### Security (memory safety first)

- Pure-Rust back-ends only in the default build. New `unsafe` is limited to what the chosen
  crates already contain (counted in R1–R4 and listed in the PR) and the
  GPU path's (D2) DMA-BUF export/import, under spec 011's rules (bounds checks, fuzzing,
  fallback).
- Models are bundled and checked by hash at load; Photon never downloads a model at run
  time; if a model's size ever forces a download, that comes back to Alison first.
- All processing is local. No audio or video leaves the device except the call's own
  encrypted tracks.

### Observability (constitution II)

- Spans per stage with a per-call summary: stages active, time per 10 ms frame (p50/p99),
  frames bypassed, upstream detected, gate open ratio, chosen delay.
- Camera: mask runs per second, compositor path, per-frame time, fallbacks from GPU to CPU
  and why.
- All exported through the existing opt-in OTLP pipeline. No audio, picture or mask content
  is ever logged.

### Errors (constitution I)

Each back-end gets its own error enum (model failed to load, wrong sample rate, inference
failed, import refused, …). A failed stage is bypassed for the rest of the call, logged
once, and shown on the Voice or Camera page ("Strong noise suppression stopped: …, using
Standard"). Audio is never dropped because a stage failed.

## Testing (constitution III: shown failing first)

- **Chain tests** over the core with fake stages: order, bypass, profile mapping, upstream
  deferral, "Use Photon's anyway" kept per device, mid-call profile change within one
  frame.
- **Signal tests** with real back-ends on recorded fixtures (generated in tests where we
  can, small committed clips otherwise): speech + fan (fan noise reduced by at least 10 dB in Standard, 20 dB in Strong,
  speech kept), speech + far-end echo (echo return loss enhancement at least 25 dB after
  2 s), sustained sine and instrument clips in Music and teaching (SC-5), gate does not
  clip word starts (first 20 ms kept).
- **Camera tests**: fixtures of a person on a known background; mask IoU against a
  reference; composite tests with known masks; CPU and GPU compositors give the same
  output within a tolerance; Off is the PR 298 path byte for byte.
- **Contract tests** in `photon-api` for both new traits; iced and Bevy implement the views.
- **Benchmarks** (criterion) for every stage, in CI; SC-1 to SC-8 measured on ali-desktop
  per the long-runs rule.
- Mutation testing incremental on changed code only.

## Build lanes

Each lane is small PRs off main, no stacking, new files over edits to shared files.

| Lane | What | Depends on |
|---|---|---|
| **V0** | `photon-api` voice and camera-effects contracts, view models, fakes, contract tests; empty settings pages | none |
| **V1** | Voice chain in core: stage order, bypass, profiles, gate, Opus music profile (`Application::Audio`, stereo, bitrate, DTX); wire the existing `AutoGain`; the Voice page; mic menu profile choice | V0 |
| **V2** | Back-ends: `nnnoiseless` Standard, `sonora` echo cancel/AGC/HPF with the playback reference ring; open the mic through PipeWire on Linux | V1 |
| **V3** | Strong: DeepFilterNet 3 via `tract`, attenuation limit, measured against SC-3/SC-4 | V2 |
| **V4** | Upstream probe: Linux (Easy Effects, filter chain, NoiseTorch, latency), then macOS, Windows; per-device override | V0 (can run beside V1–V3) |
| **V5** | Mic test with "Hear myself" and the live meter, outside a call | V1 |
| **V6** | Browser stage 1: constraints from settings, Music and teaching constraints, `backgroundBlur` | V0 |
| **V7** | Browser stage 2: the voice stages and the segmenter compiled to wasm (AudioWorklet + worker), browser processing off underneath (D7) | V2, C1 |
| **C1** | Camera effects on the CPU path: segmenter via `tract`, mask cadence and smoothing, blur/remove/replace compositor, self-view, built-in backgrounds, picked picture | V0 |
| **C2** | Camera upstream probe (virtual cameras, macOS/Windows system effects) | V0 (beside C1) |
| **C3** | GPU path: VAAPI export, wgpu compositor, VAAPI import, fallback to CPU; a preference picks GPU or CPU (D2) | C1 |
| **P1** | Phones: OS voice processing and unprocessed input; Strong only if SC-3 holds | V1, phone builds |
| **M** | Measurements for SC-1 to SC-8 on ali-desktop, a laptop and the Steam Frame; "Music" badge if D6 says yes | V3, C1 |

V0 first; then V1, V4, V6, C1 and C2 can run in parallel. Task-level plan: `tasks.md`.

## Research to do before the lanes start

- **R1** `sonora`: `unsafe` count, how closely it tracks WebRTC AEC3, CPU per 10 ms frame,
  and whether its AGC2 suits us better than `auto_gain.rs`. Compare `aec3`.
- **R2** DeepFilterNet 3 in `tract`: does the ONNX export run without unsupported ops, CPU
  per frame on a laptop core and on the Frame, model size, algorithmic delay, attenuation
  limit behaviour.
- **R3** `nnnoiseless`: CPU per frame; the voice probability as a gate signal.
- **R4** `tract` vs `burn` (with `wgpu`) for the segmenter: op support for MediaPipe
  Selfie, CPU cost, whether `burn`'s `wgpu` can share the GUI's device (version match
  with Bevy's and iced's wgpu 30), and RSS of each engine.
- **R5** Mask quality at 256x144 with guided upsampling vs a larger model.
- **R6** Easy Effects detection when it is the default source but not chosen by name, and
  when it processes the hardware source in place.
- **R7** Windows Voice Focus / Studio Effects detection API; macOS mic mode and Portrait
  state from Rust.
- **R8** Opus music settings: bitrate per channel count that sounds right for piano and
  voice lessons at 48 kHz.

## Out of scope

- Voice changers, EQ and compressors (Easy Effects does these; Photon defers to it).
- Noise suppression on received audio.
- Auto-framing, eye contact, face touch-up and lighting effects.
- Sending a person cut out with transparency to VR viewers (an idea for later: alpha packed
  next to the picture, like spec 019's side by side).
- Push-to-talk (its own spec).

## Decisions (Alison, PR 856 review, 2026-12-21)

- **D1 Strong noise suppression engine.** Build both: RNNoise (`nnnoiseless`) and
  DeepFilterNet 3 (`tract`), with a preference for which to use, defaulting to the lighter
  one (RNNoise). In the controls this is Standard (default) and Strong.
- **D2 Camera GPU path.** Build both the CPU path and the GPU path (new DMA-BUF
  export/import `unsafe` under spec 011's rules). The GPU path is used where it works,
  with the CPU path as the fallback.
- **D3 Echo cancellation in Music and teaching.** On by default, with an opt-out toggle.
- **D4 Echo cancellation when Easy Effects is upstream.** A preference. Default: keep
  Photon's echo cancellation on.
- **D5 Stereo in Music and teaching.** A preference. Default: stereo when the input is
  stereo.
- **D6 "Music" badge.** Yes: shown to others in the call (Photon-only namespaced field in
  the call membership, ignored by other clients).
- **D7 Browser.** Build our own wasm stages now, reusing the desktop code; the browser's
  own processing is only the fallback.
- **D8 Phones.** Use the OS's voice processing by default, with a preference to use
  Photon's own.
- **D9 Virtual cameras.** A preference. Default: camera effects off on virtual cameras.
- **D10 Defaults.** Voice profile for new users (echo cancel on, Standard, AGC on,
  automatic sensitivity); Strong is opt-in.
