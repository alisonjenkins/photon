# Implementation Plan: Sandboxed Remote-Media Decoding (Linux)

**Branch**: `010-sandboxed-media-decode` | **Date**: 2026-12-24 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `/specs/010-sandboxed-media-decode/spec.md`

## Summary

Photon starts its own executable again as a *decoder child*, one for sound and one for
pictures. The child gives up files, network, other processes and new executable memory, then
decodes packets for every remote track of its kind. A new crate, `photon-decoder`, holds both
sides. The call code asks an injected factory for its decoders, and in the app that factory
only knows how to make sandboxed ones.

This plan covers Linux (the spec's phases 1 to 3). Windows, macOS, OpenBSD and FreeBSD follow
in that order, each with its own `DecoderSandbox` and `DecoderLink`.

## Technical Context

**Language/Version**: Rust, workspace 2024 edition, strict deny-lints

**Primary Dependencies**: `landlock` 0.4 and `seccompiler` 0.5 (new, pure Rust), `rustix` 1
(already in the lockfile; safe wrappers for the socket, the memfd and the process limits),
`libc` for system call numbers

**Testing**: `cargo test -p photon-decoder` starts real confined children; `cargo bench -p
photon-decoder` measures outcome 5

**Target Platform**: Linux 5.9 or later (`close_range`). Landlock is used from 5.13 and also
covers TCP from 6.7; on older kernels the system call list alone denies files and network.

**Performance Goals**: the spec's outcome 5

**Constraints**: no fallback to decoding in Photon's own process; no new `unsafe` beyond one
`close_range` call

## Constitution Check

| Principle | How |
| --- | --- |
| I. Errors name their cause | `ConfineError` names the step, `SpawnError` why no child runs, `CrashCause` how one ended, `SandboxError` what became of a packet |
| II. Instrumentation | a line per child started, with its layers, and per crash, with the track, the cause and the step it was moved to; metrics with the routing work |
| III. Tests first | every forbidden action is first shown to work unconfined |
| IV. Secrets | the child gets only the library path and two memory settings from the environment, and cannot dump core; no packet is ever logged |
| VI. Easy to change | an OS implements two traits, `DecoderSandbox` and `DecoderLink`; host, messages and checks are shared |

## Decisions

**D1. Packets, pictures and samples go through one sealed memfd, by copy, not by mapping.**
Each side reads and writes it with `pread` and `pwrite`. The spec left copying or mapping open
until measured. Copying needs no `unsafe`, and what Photon checks is then what it uses: with a
mapping, the child could change a picture after the check. The measured cost is in D8.

**D2. One question, one answer.** `VideoDecoder::decode` and `OpusDecoder::decode` are
synchronous, and so is the exchange. The bounded queue in the spec is therefore the one the
call already has in front of its decoders. The track whose packet was out when a child died is
known without any bookkeeping.

**D3. A socket that keeps message boundaries carries only fixed-size messages.** The largest
is 24 bytes. A parser accepts exactly the bytes the writer could have produced.

**D4. The traits live in `photon-decoder`, not `photon-platform`.** Nothing outside the crate
names them; the call code sees only the decoder factory.

**D5. Opening a file fails instead of ending the child.** libvpx asks glibc for the number of
processors, glibc tries to read `/sys`, and copes when it cannot. Every other system call off
the list ends the child, and Photon reports that as a forbidden call.

**D6. A lying child parts everyone who shared it.** The spec has Photon stop trusting a child
that sends an impossible answer. While several tracks share the child, any of them may have
taken it over, so refusing only the track being decoded would let one person get another
refused. Each gets a child of its own; a track that does it alone is refused for the call.

**D7. Children are started from one thread that lives as long as Photon.** The kernel kills
the child when the *thread* that started it ends, and a call's threads come and go.

**D8. Cost.** Medians on a shared 4-core cloud machine, whose own numbers move by about 1 ms
between runs, so these are an indication and not the check of outcome 5:

| | in this process | confined |
| --- | --- | --- |
| VP8 720p | 2.6 to 3.8 ms | 3.7 ms |
| VP8 1080p | 4.9 ms | 6.3 ms |
| Opus, 20 ms | 0.06 ms | 0.09 ms |

Most of the first version's cost was glibc returning each picture's memory and faulting it in
again, so children are told to keep it. Writing the decoder's own planes straight to the
shared buffer would save one more copy (T015).

**D9. User namespaces are left out.** The spec makes them optional. Some distributions turn
them off, and they would add a second way for things to be set up.

**D10. Hardware pictures cross as file descriptors.** `DmaBufLease` (spec 011) already owns
duplicates of a surface's descriptors so that it can cross a process boundary. The video child
sends them over the same socket, and handing the lease back becomes a message. Until then
H.264 is decoded in software inside the child, as the spec says.

## Project Structure

```text
crates/photon-decoder/
├── src/lib.rs             # run_as_decoder_child, called first in every main
├── src/wire.rs            # messages and picture bounds
├── src/link.rs            # DecoderSandbox, DecoderLink: what an OS implements
├── src/host.rs            # tracks, checks, restarts and the ladder
├── src/linux/confine.rs   # Landlock, limits, system calls
├── src/linux/child.rs     # the decode loop
├── src/linux/sandbox.rs   # starting a child, and the line to it
├── src/bin/decoder-probe.rs   # test children, never shipped
├── benches/round_trip.rs
└── tests/{host,recovery,sandbox}.rs
```
