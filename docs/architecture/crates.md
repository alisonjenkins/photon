# Crate map

This page lists the workspace crates, what each one owns, and what it depends on.
It matches the path dependencies in `cargo metadata`.
`scripts/check-crate-boundaries.sh` enforces the rules at the end.

## Crates

| Crate | Owns | Depends on (path) |
|---|---|---|
| `photon-api` | The contract between the core and every GUI: ids, `Observable`, feature traits, `Frontend` and `*View` traits, `Unsupported`, capability tokens, frame types, contract test suites. | `elementium-types` |
| `photon-core` | The headless core that implements `photon-api`: runtime executor, session, rooms, timeline, call owner, settings, sounds, notifications, network settle rule. | `photon-api`, `elementium-client`, `elementium-matrixrtc`, `elementium-platform`, `elementium-types`, `elementium-web` |
| `photon-native` | The native call stack that the binaries share: `RealCallBuilder`, devices, native encoders, screen capture, stream share, share control and publish. | `photon-core`, `elementium-client`, `elementium-matrixrtc`, `elementium-platform`, `elementium-types`, `elementium-codec`, `elementium-media`, `elementium-screen`, `elementium-webrtc` |
| `photon-bevy` | The Bevy GUI: views, scene, XR, share indicator, Bevy adapter. Its only binary is the Bevy app. | `photon-api`, `photon-core`, `photon-native`, `elementium-client`, `elementium-matrixrtc`, `elementium-platform`, `elementium-types`, `elementium-network`, `elementium-keyring`, `elementium-web`, `elementium-codec`, `elementium-media`, `elementium-screen`, `elementium-webrtc` |
| `photon-iced` | The iced GUI spike. Unbuilt areas are `Unsupported<NotYetBuilt>`. The binary needs the `bin` feature. | `photon-api`, `photon-core` (optional), `elementium-client` (optional), `elementium-keyring`, `elementium-platform`, `elementium-types` |
| `photon-headless` | The binary with no window and no renderer. It restores the session, syncs, and joins calls with `--join`. Used for measurements and tests. | `photon-api`, `photon-core`, `photon-native`, `elementium-client` (optional), `elementium-keyring`, `elementium-network`, `elementium-platform`, `elementium-types` |
| `elementium-client` | Matrix client over matrix-sdk. SQLite store natively, IndexedDB in the browser. | `photon-api`, `elementium-matrixrtc`, `elementium-platform`, `elementium-types` |
| `elementium-matrixrtc` | Native MatrixRTC signalling: membership, transport discovery, SFU grant, call keys. | `elementium-platform`, `elementium-types` |
| `elementium-platform` | Platform back-end traits: screen, audio, codec, call media, secrets, XR. | `elementium-types` |
| `elementium-types` | Shared types with no heavy dependencies. | none |
| `elementium-codec` | Codec wrappers: Opus, VP8/VP9, H.264 bitstream, pixel conversion. | `elementium-platform`, `elementium-types` |
| `elementium-media` | Native audio and video capture and playback. | `elementium-codec`, `elementium-platform`, `elementium-types` |
| `elementium-screen` | Screen capture: Wayland portal and PipeWire; X11, macOS and Windows through xcap. | `elementium-media`, `elementium-codec`, `elementium-platform`, `elementium-types` |
| `elementium-webrtc` | WebRTC engine (str0m, sans I/O) and LiveKit SFU client. | `elementium-codec`, `elementium-e2ee`, `elementium-media`, `elementium-platform`, `elementium-types` |
| `elementium-e2ee` | LiveKit-compatible E2EE frame encryption for MatrixRTC calls. | `elementium-types` |
| `elementium-network` | Watches the host network for changes that break open connections. | `elementium-platform` |
| `elementium-keyring` | Secret storage: OS keyring with an encrypted-file fallback. | `elementium-platform`, `elementium-types` |
| `elementium-web` | Browser implementations of the platform traits, for wasm32. | `elementium-e2ee`, `elementium-platform`, `elementium-types` |
| `elementium-observability-test` | In-memory `tracing` capture fixture. Dev-only. | none |

## Path dependencies

The native back-end crates (`elementium-codec`, `-media`, `-screen`, `-webrtc`) are one node below.
An arrow to that node stands for the members the table lists for that crate.

```mermaid
graph TD
  bevy["photon-bevy"]
  iced["photon-iced"]
  headless["photon-headless"]
  native["photon-native"]
  core["photon-core"]
  api["photon-api"]
  client["elementium-client"]
  rtc["elementium-matrixrtc"]
  platform["elementium-platform"]
  types["elementium-types"]
  web["elementium-web"]
  backends["native back-ends: elementium-codec, -media, -screen, -webrtc"]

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
- `photon-bevy` reaches `matrix-sdk` only through `elementium-client`.
- `photon-api`, `photon-core`, `photon-native` and `photon-headless` name no GUI toolkit.
- Those four crates may not depend on `bevy`, `winit`, `iced` or `wgpu`.
- Only the GUI binaries, `photon-headless` and `photon-native` may depend on `photon-core`.
- `photon-core` may not depend on `elementium-webrtc`, `elementium-media` or `elementium-codec`.
- Each binary injects those back-ends through the `elementium-platform` traits.
- Only `photon-core` may enable the `implementor` feature of `photon-api`.
