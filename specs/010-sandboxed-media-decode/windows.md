# Plan and tasks: the decoder sandbox on Windows

**Date**: 2026-12-27 | **Spec**: [spec.md](./spec.md) | **Linux**: [plan.md](./plan.md)

What the host, the messages and the checks do is in the Linux plan and is the same here. This
says only what differs. Windows 10 version 1809 is the oldest that has everything used.

## Decisions

**W1. The child is a program of its own, `photon-decoder.exe`, next to Photon's.** On Linux
Photon starts its own executable again. Here a decoder is refused the windowing part of the
system, and a program that names a windowing library, as every Photon client does, cannot start
without it. The separate program names none, and also holds much less code. The installer has to
ship both; without the child's program nothing is decoded.

**W2. Photon confines the child as it starts it.** There is no moment at which it runs with more:

| | What the child gets |
| --- | --- |
| AppContainer | an identity of its own (one for sound, one for video) with no capabilities; it is also left out of what is open to every AppContainer. So no file, setting, process or network address is open to it but what every Windows program may read |
| Mitigation policies | no windowing or drawing calls, no new executable memory, only Microsoft's libraries, none from the network or from places of low trust, no extension points |
| Child process policy | it cannot start a program |
| Job object | one process, a memory limit, and it ends when Photon does |
| Handles | the pipe and the shared memory, and no others |
| Environment | where Windows is installed |
| Console | none: the system would start a program to run one |

Windows does not start a program in an AppContainer that has no profile, so Photon makes the two
profiles, `Photon.Decoder.*`, the first time. They stay on the user's account, with an empty
folder each that the child is not trusted enough to write to. Two children of a kind have the same
identity, so each process is closed to everyone but the system.

**W3. The child checks before it reports.** It asks the system for each of these and reports only
what is in force. Photon sends no packet unless all four layers are reported: files, network,
system calls and limits. The child also gives up its trust level (*untrusted*, the lowest) itself.

**W4. Messages go through a named pipe that keeps message boundaries, packets and pictures
through unnamed shared memory.** The pipe has one instance, which Photon connects to itself before
it starts the child. Shared memory has to be mapped, which on Linux it does not. Both sides only
ever copy in and out of the mapping, so what Photon checks is still what it uses.

**W5. H.264 is decoded in software.** Hardware decoding would need a child that may use the
graphics driver.

**W6. The tests run on Windows in CI** (`.github/workflows/windows.yml`), on a GitHub-hosted
machine. Wine does not confine anything, so it cannot stand in.

**W7. The windowing library stays out of the child's program**, also as a dependency of a
dependency. That is why the code uses `windows-sys` and not `windows`, whose helper crates name one.

**What Windows cannot do.** There is no list of allowed system calls, only the policies above. A
child that has been taken over can still start threads and make calls that open nothing.

## Tasks

- [ ] W001 The software decoders and the answer to a packet shared between systems
- [ ] W002 The child, its confinement and the line to it; each forbidden action tried in and outside it
- [ ] W003 The same decoding, hostile child and recovery tests as on Linux, on Windows in CI
- [ ] W004 The rest of Photon builds for Windows (not part of the sandbox)
- [ ] W005 The installer ships `photon-decoder.exe`, and a test starts it from an installed copy; the
  uninstaller deletes the two profiles
- [ ] W006 Hardware H.264 in a child of its own
