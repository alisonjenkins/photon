---
description: "Tasks for spec 020: voice tuning, noise suppression and camera effects"
---

# Tasks: Voice Tuning, Noise Suppression and Camera Effects

**Input**: `specs/020-voice-tuning-camera-effects/spec.md` (decided 2026-12-21, D1–D10).

**Tests**: mandatory (constitution III). Each task adds its failing test first: contract
cases in `photon-api/src/contract/`, core tests over the fake port and fake stages, signal
tests on fixtures for back-ends. Mutation runs cover only the diff.

**Where**: long builds, full suites and measurements on ali-desktop (long-runs rule), one
worktree per PR, pooled target dirs through `scripts/build-slot.sh`, worktree removed when
its PR merges. Branch from `main`, never stack. Follow `docs/parallel-lanes.md`: new
features in new files, sorted inserts, one `use` per line, core trait impls in
`photon-core/src/api/<trait>.rs`, iced handlers in `src/shell/<feature>.rs`, and no ticks in
this file from feature PRs (a batch status PR ticks them).

**Format**: `[ID] [P?] [Lane] Description`. `[P]` = can run beside other `[P]` tasks once
its dependencies have landed. Every task is one PR unless it says otherwise.

## Order

1. **V0** first (contracts). Everything else builds on it.
2. Then in parallel: **V1** (voice chain), **V4** (upstream probe), **V6** (browser
   constraints), **C1** (camera CPU path), **C2** (camera probe).
3. Then **V2 → V3**, **V5**, **C3**, **V7**, **P1**, **M** as their dependencies land.

---

## V0: Contracts (photon-api)

- [ ] T001 [V0] `photon-api/src/voice.rs`: `InputProfile`, `NoiseSuppression { Off, Standard, Strong { max_reduction } }`, `StrongEngine` preference is not needed (D1: Standard = RNNoise, Strong = DeepFilterNet), `Sensitivity`, `Decibels` newtype, `Upstream`, `VoicePrefs` (incl. `echo_cancel`, `music_echo_cancel` default on (D3), `defer_echo_to_upstream` default off (D4), `music_stereo` default on (D5), `use_app_processing_on_phone` default off (D8)), `VoiceVm`, `VoiceEdit`, `VoiceEditError` (one variant per failure, constitution I). Profile mapping as a pure function with exhaustive tests: changing any control yields `Custom`, picking a profile sets every control
- [ ] T002 [P] [V0] `photon-api/src/camera_effects.rs`: `CameraEffect { Off, Blur(BlurStrength), Remove { colour }, Replace(BackgroundId) }`, `Backgrounds`, `EffectPath { Cpu, Gpu }` plus a GPU/CPU preference (D2), `skip_virtual_cameras` default on (D9), `CameraEffectVm`, `CameraEffectsEditError`
- [ ] T003 [V0] `VoiceApi` and `CameraEffectsApi` traits; add both to `PhotonCore` (sorted); `FakeCore` support over `FakePort`; contract suites `contract/voice.rs` and `contract/camera_effects.rs` (edit round-trips, profile → Custom, upstream note shown and override kept per device, effect Off is the default)
- [ ] T004 [V0] `Frontend` gains `VoiceView` and `CameraEffectsView` (required methods, no defaults) with `Unsupported<Reason>` impls; `UserAction` entries for every control (pick profile, each toggle, sensitivity, mic test, pick effect, pick picture, "Use Photon's anyway"); Bevy and iced map them (iced declines with `NotYetBuilt` until its lane) so `just parity` lists them
- [ ] T005 [V0] Core settings pages `photon-core/src/settings/sections/voice.rs` and `camera.rs` (orders next to Calls), saved with `Setting`, rows from the view models; core impls in `photon-core/src/api/voice.rs` and `camera_effects.rs` storing prefs only (no processing yet)

## V1: Voice chain in core

- [ ] T010 [V1] `elementium-platform` traits `EchoCanceller`, `NoiseSuppressor`, `GainControl`, `HighPass`, each over 10 ms 48 kHz frames, with fakes that record calls
- [ ] T011 [V1] `photon-core/src/voice/chain.rs`: stage order (HPF, AEC, NS, AGC, gate), bypassed stages never called, 20 ms → 2×10 ms sub-framing, mid-call changes applied on the next frame; a failed stage is bypassed for the call, logged once and shown (constitution I)
- [ ] T012 [P] [V1] Gate: manual threshold with hold and soft fade, automatic from a voice-probability input; word starts kept (first 20 ms)
- [ ] T013 [V1] Wire the chain into `run_audio` before `AudioStage`; the microphone `AudioProfile` becomes a value built from `VoicePrefs`; Opus music mode (`Application::Audio`, 128 kbps stereo / 96 kbps mono, DTX off, FEC on); stereo skips the mono fold; republish only when the channel count changes
- [ ] T014 [P] [V1] Use the existing `auto_gain.rs` as the first `GainControl` until T021 compares it with `sonora`'s AGC2
- [ ] T015 [V1] Mic menu in the call: profile choice (Bevy now, iced in its parity lane); "Music" badge on the sender's mic chip, carried as a namespaced field in the call membership and ignored by other clients (D6)

## V2: Voice back-ends (`photon-voice` crate)

- [ ] T020 [V2] Research R1/R3 recorded in `research.md`: `sonora` vs `aec3` unsafe count, cost per frame; `nnnoiseless` cost and voice probability
- [ ] T021 [V2] `nnnoiseless` `NoiseSuppressor` (Standard) and its voice probability into the gate; fan fixture reduced ≥10 dB, speech kept
- [ ] T022 [V2] `sonora` `EchoCanceller`, `GainControl`, `HighPass`; playback reference ring tapped from `audio_playback.rs`, alive only while echo cancel is on; ERLE ≥25 dB after 2 s on the echo fixture
- [ ] T023 [V2] Linux: open the microphone through PipeWire (as `pipewire_audio.rs` does for share audio) so the chosen node is exact; `cpal` stays for other OSes
- [ ] T024 [V2] Lazy load on first use in a call, drop at call end; SC-1 test: no call means no model, no thread

## V3: Strong noise suppression

- [ ] T030 [V3] R2: DeepFilterNet 3 ONNX in `tract` (op support, cost, delay, attenuation limit) in `research.md`
- [ ] T031 [V3] `DeepFilterSuppressor` behind a Cargo feature; attenuation limit maps to "keep some background"; fan fixture ≥20 dB; SC-3/SC-4 measured on ali-desktop, laptop and Steam Frame

## V4: Upstream probe

- [ ] T040 [P] [V4] `UpstreamProbe` trait; Linux impl via `pipewire_nodes.rs`: Easy Effects (`easyeffects_source`, and as the resolved default source, R6), filter-chain nodes, NoiseTorch, node latency; runs on device change only
- [ ] T041 [V4] Core policy: upstream found → NS/AGC/HPF off with the named note; echo cancel kept unless `defer_echo_to_upstream` (D4); "Use Photon's anyway" kept per device
- [ ] T042 [P] [V4] macOS (`activeMicrophoneMode`) and Windows (Voice Focus / Studio Effects, R7) probes, when those builds exist

## V5: Mic test

- [ ] T050 [V5] Mic test outside a call: live meter in `VoiceVm`, "Hear myself" plays the processed mic; meter updates wake the UI only while the test or the Voice page is open

## V6 / V7: Browser

- [ ] T060 [P] [V6] `elementium-web/src/devices.rs`: constraints from `VoicePrefs` instead of always true; Music and teaching sets all false and asks for stereo; `backgroundBlur` where the browser can toggle it; probe reads `getSettings()`
- [ ] T061 [V7] Voice stages in wasm in an AudioWorklet, browser processing off underneath, browser's own as fallback (D7)
- [ ] T062 [V7] Segmenter and compositor in wasm in a worker (after C1)

## C1–C3: Camera effects (`photon-camera-effects` crate)

- [ ] T070 [C1] R4/R5: `tract` vs `burn` for MediaPipe Selfie Segmentation, mask quality at 256x144, in `research.md`
- [ ] T071 [C1] `Segmenter` trait and `tract` impl; mask cadence ≤15 Hz, skipped when still, temporal smoothing; IoU test on fixtures
- [ ] T072 [C1] CPU `Compositor`: blur (quarter size), remove, replace, guided mask upsampling; Off is the PR 298 path unchanged (test)
- [ ] T073 [C1] Wire into the camera pipeline and self-view; built-in backgrounds; a picked picture decoded with limits via the file chooser; camera button menu
- [ ] T080 [P] [C2] Camera probe: v4l2loopback / virtual cameras, macOS Portrait / Studio Light, Windows Studio Effects; `skip_virtual_cameras` default on (D9) with per-camera override
- [ ] T090 [C3] VAAPI surface export to DMA-BUF and wgpu import (spec 011 rules: bounds checks, fuzzing, CPU fallback)
- [ ] T091 [C3] wgpu compositor shader and VAAPI import back for scale + encode; self-view from the composited texture; GPU/CPU preference (D2); CPU and GPU outputs match within tolerance

## P1: Phones

- [ ] T100 [P1] Android/iOS: OS voice processing for Voice and Voice isolation, unprocessed input for Music and teaching, preference to use Photon's own (D8); Strong offered only if SC-3 holds on the phone

## M: Measurements

- [ ] T110 [M] SC-1 to SC-8 on ali-desktop, a laptop and the Steam Frame, both Strong voice and a camera effect on (SC-8, 300 MB); results in `measurements.md`
