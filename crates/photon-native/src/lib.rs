//! The native call stack behind the contracts (spec 016, R17, T065).
//!
//! `photon-core` may not link the concrete call back-ends, so each binary injects them at
//! its wiring point. This crate is that wiring, written once: the device, encoder, capture
//! and share code that used to live in `photon-bevy`, free of any GUI toolkit
//! (`scripts/check-crate-boundaries.sh` refuses `bevy`, `winit`, `iced` and `wgpu` here).
//! A binary builds a call from these parts the same way whichever front end it has.

pub mod allocator;
#[cfg(target_os = "linux")]
pub mod awake;
#[cfg(target_os = "linux")]
pub mod camera_effects;
#[cfg(target_os = "linux")]
pub mod captions;
pub mod clipboard;
#[cfg(target_os = "linux")]
mod computer_sound;
#[cfg(target_os = "linux")]
mod desktop_entry;
#[cfg(target_os = "linux")]
pub mod device_check;
#[cfg(target_os = "linux")]
pub mod devices;
pub mod diagnostics_buffer;
pub mod diagnostics_export;
#[cfg(target_os = "linux")]
pub mod dictionaries;
#[cfg(target_os = "linux")]
pub mod do_not_disturb;
#[cfg(not(target_arch = "wasm32"))]
pub mod direct;
pub mod files;
#[cfg(target_os = "linux")]
pub mod games;
#[cfg(not(target_arch = "wasm32"))]
pub mod idle;
pub mod links;
pub mod logging;
#[cfg(target_os = "linux")]
pub mod matrix_links;
pub mod memory;
pub mod memory_in_call;
#[cfg(target_os = "linux")]
mod model_file;
#[cfg(target_os = "linux")]
pub mod music;

#[cfg(target_os = "linux")]
pub mod native_encoders;
#[cfg(not(target_arch = "wasm32"))]
pub mod network;
pub mod notify;
#[cfg(all(feature = "otlp", not(target_arch = "wasm32")))]
pub mod otlp;
#[cfg(target_os = "linux")]
pub mod obs;
#[cfg(target_os = "linux")]
pub mod other_apps;
#[cfg(target_os = "linux")]
pub mod outside_keys;
#[cfg(target_os = "linux")]
pub mod overlay;
#[cfg(target_os = "linux")]
pub mod real;
#[cfg(target_os = "linux")]
pub mod recorder;
pub mod running;
#[cfg(target_os = "linux")]
pub mod screen;
#[cfg(target_os = "linux")]
pub mod screen_input;
#[cfg(target_os = "linux")]
pub mod screen_reader;
pub mod screenshot;
#[cfg(target_os = "linux")]
pub mod secrets;
#[cfg(not(target_arch = "wasm32"))]
pub mod background;
#[cfg(not(target_arch = "wasm32"))]
pub mod own_sounds;
#[cfg(target_arch = "wasm32")]
mod page_files;
#[cfg(target_os = "linux")]
pub mod settings_files;
pub mod share;
pub mod sounds;
#[cfg(target_os = "linux")]
pub mod speakers;
#[cfg(target_os = "linux")]
pub mod speech;
#[cfg(target_os = "linux")]
pub mod start_at_login;
pub mod stream_share;
#[cfg(target_os = "linux")]
pub mod translator;
#[cfg(target_os = "linux")]
pub mod tray;
#[cfg(target_os = "linux")]
pub mod upstream;
#[cfg(target_os = "linux")]
pub mod video_player;
#[cfg(target_os = "linux")]
pub mod video_reader;
#[cfg(target_os = "linux")]
pub mod voice;
#[cfg(target_os = "linux")]
pub mod voice_player;
#[cfg(target_os = "linux")]
pub mod voice_writer;
#[cfg(target_os = "linux")]
pub mod wire;

/// Run as the confined child that decodes a call's media, if this start was asked to be one.
///
/// Every binary that makes calls does this first in `main` (spec 010); without it, calls
/// have neither sound nor pictures from others.
#[cfg(target_os = "linux")]
#[must_use]
pub fn run_as_decoder_child() -> Option<std::process::ExitCode> {
    photon_decoder::run_as_decoder_child(std::env::args_os().skip(1))
}

/// Whether the desktop session is Wayland, from the two variables session managers set.
#[cfg(target_os = "linux")]
#[must_use]
pub fn wayland_session() -> bool {
    let session_type = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let display = std::env::var("WAYLAND_DISPLAY").unwrap_or_default();
    is_wayland_session(&session_type, &display)
}

#[cfg(target_os = "linux")]
fn is_wayland_session(session_type: &str, wayland_display: &str) -> bool {
    session_type == "wayland" || !wayland_display.is_empty()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::is_wayland_session;

    #[test]
    fn a_wayland_session_is_named_by_either_variable() {
        assert!(is_wayland_session("wayland", ""));
        assert!(is_wayland_session("", "wayland-0"));
        assert!(!is_wayland_session("x11", ""));
    }
}
