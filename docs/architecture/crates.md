# Crate map

This page lists the workspace crates, what each one owns, and what it depends on.
It matches the path dependencies in `cargo metadata`.
`scripts/check-crate-boundaries.sh` enforces the rules at the end.

## Crates

| Crate | Owns | Depends on (path) |
|---|---|---|
| `photon-api` | The contract between the core and every GUI: ids, `Observable`, feature traits, `Frontend` and `*View` traits, `Unsupported`, capability tokens, frame types, contract test suites. | `photon-types` |
| `photon-core` | The headless core that implements `photon-api`: runtime executor, session, rooms, timeline, call owner, settings, sounds, notifications, network settle rule. | `photon-api`, `photon-client`, `photon-matrixrtc`, `photon-platform`, `photon-types`, `photon-browser` |
| `photon-native` | The native call stack that the binaries share: `RealCallBuilder`, devices, native encoders, screen capture, stream share, share control and publish. | `photon-core`, `photon-client`, `photon-matrixrtc`, `photon-platform`, `photon-types`, `photon-codec`, `photon-media`, `photon-screen`, `photon-webrtc` |
| `photon-bevy` | The Bevy GUI: views, scene, XR, share indicator, Bevy adapter. Its only binary is the Bevy app. | `photon-api`, `photon-core`, `photon-native`, `photon-client`, `photon-matrixrtc`, `photon-platform`, `photon-types`, `photon-network`, `photon-keyring`, `photon-browser`, `photon-codec`, `photon-media`, `photon-screen`, `photon-webrtc` |
| `photon-iced` | The iced GUI spike. Unbuilt areas are `Unsupported<NotYetBuilt>`. The binary needs the `bin` feature. | `photon-api`, `photon-core` (optional), `photon-client` (optional), `photon-keyring`, `photon-platform`, `photon-types` |
| `photon-headless` | The binary with no window and no renderer. It restores the session, syncs, and joins calls with `--join`. With `--watch-shares` it also receives the screens shared there. Used for measurements and tests. | `photon-api`, `photon-core`, `photon-native`, `photon-client` (optional), `photon-keyring`, `photon-network`, `photon-platform`, `photon-types` |
| `photon-client` | Matrix client over matrix-sdk. SQLite store natively, IndexedDB in the browser. | `photon-api`, `photon-matrixrtc`, `photon-platform`, `photon-types` |
| `photon-matrixrtc` | Native MatrixRTC signalling: membership, transport discovery, SFU grant, call keys. | `photon-platform`, `photon-types` |
| `photon-platform` | Platform back-end traits: screen, audio, codec, call media, secrets, XR. | `photon-types` |
| `photon-types` | Shared types with no heavy dependencies. | none |
| `photon-codec` | Codec wrappers: Opus, VP8/VP9, H.264 bitstream, pixel conversion. | `photon-platform`, `photon-types` |
| `photon-media` | Native audio and video capture and playback. | `photon-codec`, `photon-platform`, `photon-types` |
| `photon-screen` | Screen capture: Wayland portal and PipeWire; X11, macOS and Windows through xcap. | `photon-media`, `photon-codec`, `photon-platform`, `photon-types` |
| `photon-webrtc` | WebRTC engine (str0m, sans I/O) and LiveKit SFU client. | `photon-codec`, `photon-e2ee`, `photon-media`, `photon-platform`, `photon-types` |
| `photon-e2ee` | LiveKit-compatible E2EE frame encryption for MatrixRTC calls. | `photon-types` |
| `photon-network` | Watches the host network for changes that break open connections. | `photon-platform` |
| `photon-weak-network` | The tool behind `just test-weak-network`: two headless clients call each other, one over a simulated weak network. Linux only, ships in nothing. | `photon-api`, `photon-core`, `photon-decoder`, `photon-matrixrtc`, `photon-media`, `photon-native`, `photon-network`, `photon-platform`, `photon-types`, `photon-webrtc` |
| `photon-keyring` | Secret storage: OS keyring with an encrypted-file fallback. | `photon-platform`, `photon-types` |
| `photon-browser` | Browser implementations of the platform traits, for wasm32. | `photon-e2ee`, `photon-platform`, `photon-types` |
| `photon-observability-test` | In-memory `tracing` capture fixture. Dev-only. | none |

## Path dependencies

The native back-end crates (`photon-codec`, `-media`, `-screen`, `-webrtc`) are one node below.
An arrow to that node stands for the members the table lists for that crate.

```mermaid
graph TD
  bevy["photon-bevy"]
  iced["photon-iced"]
  headless["photon-headless"]
  native["photon-native"]
  core["photon-core"]
  api["photon-api"]
  client["photon-client"]
  rtc["photon-matrixrtc"]
  platform["photon-platform"]
  types["photon-types"]
  web["photon-browser"]
  backends["native back-ends: photon-codec, -media, -screen, -webrtc"]

  bevy --> native
  bevy --> core
  bevy --> api
  bevy --> backends
  iced --> core
  iced --> api
  headless --> native
  headless --> core
  headless --> api
  native --> core
  native --> client
  native --> backends
  core --> api
  core --> client
  core --> rtc
  core --> platform
  core --> web
  client --> api
  client --> rtc
  client --> platform
  rtc --> platform
  backends --> platform
  api --> types
  platform --> types
```

## Boundary rules

The script reads `cargo metadata`, so it sees normal, dev and build dependencies.

- Only `photon-bevy` may depend on `bevy` or any `bevy_*` crate.
- `photon-bevy` reaches `matrix-sdk` only through `photon-client`.
- `photon-api`, `photon-core`, `photon-native` and `photon-headless` name no GUI toolkit.
- Those four crates may not depend on `bevy`, `winit`, `iced` or `wgpu`.
- Only the GUI binaries, `photon-headless`, `photon-native` and `photon-weak-network` may depend on `photon-core`.
- `photon-core` may not depend on `photon-webrtc`, `photon-media` or `photon-codec`.
- Each binary injects those back-ends through the `photon-platform` traits.
- Only `photon-core` may enable the `implementor` feature of `photon-api`.
