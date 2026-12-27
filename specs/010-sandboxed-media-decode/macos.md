# Plan and tasks: the decoder sandbox on macOS

**Date**: 2026-12-27 | **Spec**: [spec.md](./spec.md) | **Linux**: [plan.md](./plan.md)

What the host, the messages and the checks do is in the Linux plan and is the same here. This
says only what differs. Its tests passed on macOS 15 (Intel) and macOS 26 (Apple silicon) on
2026-12-27. CI does not run on Macs, so they have to be run by hand on a Mac after a change to the
child and before a release: `cargo test --locked -p photon-decoder`.

## Decisions

**M1. The child is a program of its own, `photon-decoder`, next to Photon's.** Photon loads the
system's windowing and media frameworks as it starts and is signed to be allowed the camera and the
microphone. The child does and is neither. The app bundle has to hold both programs; without the
child's nothing is decoded.

**M2. The child confines itself before it reads anything**, with `sandbox_init` and a profile that
allows nothing but a list of system calls:

| | What the child gets |
| --- | --- |
| Rules by name | none: no file, network address, other program, service, setting or generated code |
| System calls | reading, writing, memory, time and ending itself; none that opens anything |
| Mach calls | memory and time; no messages, so no service of the system can be asked for anything |
| Limits | address space, no files, no core dump |
| Descriptors | the socket and the shared memory; everything inherited is closed |

`sandbox_init` has been called deprecated for years and has no replacement for a program that is not
in the App Sandbox. Browsers confine their children with it too.

**M3. A call that is not on the list fails, and does not end the child.** The system's libraries
differ between versions of macOS. One that asks for something new should cost an answer of "no" and
not everybody's picture.

**M4. The child finds out by trying what confines it**, and reports that: opening a file, taking a
socket, a call no other rule covers, and more memory than it may have must all fail. Photon sends no
packet unless all four layers are reported.

**M5. Codec libraries start once before the child is confined**, as they ask the system what the
processor can do. They have seen no byte of anyone's by then.

**M6. Messages go through a stream socket, packets and pictures through unnamed shared memory.** No
socket of macOS both keeps messages whole and says when the other end is gone. Every message has the
same length, so the stream loses nothing. The size of the shared memory can be set only once, so
neither side can pull it away from the other.

**M7. A packet has ten seconds.** Then the system ends the child. It is for a child whose Photon is
gone while it hangs; macOS has no way to tie one process's life to another's.

**M8. H.264 is decoded in software.** VideoToolbox decodes in a service of the system, outside
anything Photon can confine.

**What macOS cannot do.** On Apple silicon the system itself refuses every program memory that is
both writable and executable. On an Intel Mac that is left to how the program is signed (M004).

## Tasks

- [x] M001 The child, its confinement and the line to it; each forbidden action tried in and outside it
- [x] M002 The same decoding, hostile child and recovery tests as on Linux, run on Macs
- [ ] M003 The rest of Photon builds for macOS (not part of the sandbox)
- [ ] M004 The app bundle holds `photon-decoder`, signed for the hardened runtime without entitlements, and a test starts it from an installed copy
- [ ] M005 Decide on hardware H.264
