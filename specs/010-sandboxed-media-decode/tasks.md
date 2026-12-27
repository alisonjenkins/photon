# Tasks: Sandboxed Remote-Media Decoding (Linux)

**Input**: [spec.md](./spec.md), [plan.md](./plan.md)

**Tests**: mandatory and first (constitution III).

## Phase 1: The child and its host

- [x] T001 `photon-decoder` crate and its boundary rule: it reaches `photon-codec`, `photon-platform` and `photon-types` only
- [x] T002 Fixed-size messages whose parser accepts only what the writer produces
- [x] T003 Linux confinement; tests show each forbidden action working outside and stopped inside
- [x] T004 The decode loop for VP8, H.264 (software) and Opus; output identical to decoding outside
- [x] T005 Host: bounds checks, restart with backoff, own child, pause, timed retry; hostile children are caught
- [x] T006 Benchmark of the round trip

## Phase 2: The app uses it

- [x] T007 Pure-Rust check that bytes are an Opus packet, so Photon's own process does not call libopus on them
- [x] T008 The call pipelines take their decoders from an injected factory; decoding in this process exists only for tests
- [x] T009 `run_as_decoder_child` first in every `main`; the app injects the sandboxed factory; OBS transcoding and previews use it too
- [x] T010 Video decoding on a thread of its own, so a stuck video child cannot hold up sound
- [x] T011 Counters over OTLP: round trip, restarts, dropped packets; the call diagnostics show the layers in force
- [ ] T012 `PHOTON_IN_PROCESS_DECODE=1`, in debug builds only

## Phase 3: What people see

- [x] T013 Core and API: a paused stream is a state of the tile, with a retry; unsubscribe at the SFU while paused. Count crashes per person, so publishing again does not start over
- [x] T014 iced: the "Paused" tile with Retry
- [ ] T015 Write the decoder's planes to the shared buffer without the copy in between

## Phase 4: Fuzzing

- [x] T016 Fuzz `Reply::from_bytes` with `picture_bytes`, and run the targets on a schedule in CI

## Phase 5: Hardware H.264 in the child

- [x] T017 Read how VAAPI drivers behave under the system call list (`just vaapi-syscall-trace`); needs a GPU
- [x] T018 Render node access, the ioctl list, and reports that name a forbidden call
- [x] T019 Pictures lent across the socket as DMA-BUFs, without a copy
- [x] T020 Software in the child for the rest of the call after a forbidden call

Windows is in [windows.md](./windows.md) and macOS in [macos.md](./macos.md). OpenBSD and FreeBSD get their own task lists in that order.
