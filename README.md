# Photon

A Matrix client written in Rust, drawn in 3D with Bevy, with MatrixRTC calls and screen
sharing (video and audio) over a LiveKit SFU.

It runs as a desktop app. A browser build is in progress (`just web-build-iced`),
and XR headsets are the target after that.

The browser build of `main` is hosted at <https://alisonjenkins.github.io/photon/>
(`.github/workflows/web-pages.yml`). It draws with WebGPU or WebGL2, which current browsers
have; calls also need WebRTC encoded transforms.

## Downloads

[Releases](https://github.com/alisonjenkins/photon/releases) has the desktop app: one AppImage
file for Linux, and a zip for Windows (`.github/workflows/release.yml`). `preview` is replaced by the newest build of
`main`. A tag `v1.2.3`, with the same version in `Cargo.toml`, makes a release that stays.

## Running it

```sh
nix develop      # the toolchain and native libraries
just dev         # the desktop app, with developer conveniences
just test        # the workspace tests
just             # every other recipe
```

`just dev-hot` runs the Bevy GUI with hot patching. `just dev-hot-follow` runs the desktop client,
`photon-iced`, and rebuilds and restarts it as `main` moves.

### Mute or save a clip from a key while another window has the keyboard

`photon-iced --toggle-mute` and `photon-iced --toggle-deafen` press that button in the Photon that
is already running. `photon-iced --save-clip` saves the last moments of what you share to Downloads.
Bind them to keys in the desktop's own settings; in niri's `config.kdl`:

```kdl
binds {
    Mod+Shift+M { spawn "photon-iced" "--toggle-mute"; }
    Mod+Shift+D { spawn "photon-iced" "--toggle-deafen"; }
    Mod+Shift+C { spawn "photon-iced" "--save-clip"; }
}
```

## Layout

| Path | What |
|---|---|
| `crates/photon-bevy` | The Bevy GUI: views, scene, XR |
| `crates/photon-api`, `photon-core` | The GUI contract and the headless core behind it |
| `crates/photon-native`, `photon-headless`, `photon-iced` | The native call stack, the no-window binary, and the iced GUI spike |
| `crates/photon-client` | The Matrix client, over matrix-rust-sdk |
| `crates/photon-webrtc`, `-media`, `-codec`, `-e2ee`, `-screen` | The native media and WebRTC back-ends |
| `crates/photon-matrixrtc` | MatrixRTC membership and SFU authorisation |
| `crates/photon-weak-network` | `just test-weak-network`: [calls on a simulated weak network](crates/photon-weak-network/README.md) |
| `frontend/tests`, `test-env` | The call harness: a local homeserver and SFU, with Element Web and Element Call participants as the far end |
| `specs/` | Specs, plans and task lists |
| `docs/` | Notes on observability and past investigations; [crate map](docs/architecture/crates.md) |

## The test harness

The only Element code left is the harness's far end: an unmodified Element Web release,
downloaded by `test-env/fetch-element-web.sh`, so calls are checked against a real
Element Call. See `test-env/README.md`.
