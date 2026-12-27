# Plan and tasks: the decoder sandbox on OpenBSD and FreeBSD

**Date**: 2026-12-27 | **Spec**: [spec.md](./spec.md) | **macOS**: [macos.md](./macos.md)

The child is the one macOS has: a program of its own, `photon-decoder`, next to Photon's, that
confines itself before it reads anything, over a stream socket and unnamed shared memory, with ten
seconds for a packet and H.264 in software. This says only what differs. It is tested on OpenBSD
8.0 and FreeBSD 15.

## Decisions

**B1. On OpenBSD the child hides every file (`unveil`) and promises to do no more than read, write
and compute (`pledge` with `stdio`).** It first promises that with `error`, which makes the system
refuse what it would otherwise end the process for. So the child can try what it must not be able
to do and report it. Then it promises the same without `error`. From there on anything else ends
it, which Photon counts as a crash of that stream.
OpenBSD refuses new executable memory only to a program whose functions are looked up on their first
call, so `.cargo/config.toml` links it that way. A child linked otherwise reports that it is not
confined, and Photon does not use it.

**B2. On FreeBSD the child enters capability mode (`cap_enter`)**, in which nothing can be named:
no file, address or other process. All it can still use is the socket, on which it may only read and
write. FreeBSD also ends the child with Photon and lets no other program look inside it.

**B3. Memory is limited by what the process has for itself on OpenBSD, and by address space on
FreeBSD.**

**B4. The tests run in virtual machines on GitHub's Linux machines** (`.github/workflows/bsd.yml`).
OpenBSD builds its own compiler, so there it is the version OpenBSD ships.

| | OpenBSD | FreeBSD |
| --- | --- | --- |
| Files | hidden and refused | cannot be named |
| Network | refused | cannot be named |
| Other programs and processes | refused | cannot be named |
| New executable memory | refused | not refused |
| Something forbidden | ends the child | fails |

**What they cannot do.** Neither has a list of single system calls, and both let the child start
threads. FreeBSD lets a program make memory executable; what it then runs is confined just the same.

## Tasks

- [x] B001 The child on OpenBSD; each forbidden action tried in and outside it
- [x] B002 The child on FreeBSD; each forbidden action tried in and outside it
- [x] B003 The same decoding, hostile child and recovery tests as on Linux, on both in CI
- [ ] B004 The rest of Photon builds for both (not part of the sandbox)
- [ ] B005 The packages hold `photon-decoder`, and a test starts it from an installed copy
