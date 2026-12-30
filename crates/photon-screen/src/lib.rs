pub mod listed;
#[cfg(target_os = "linux")]
pub mod portal;
pub mod program_sound;
pub mod share;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod source_end;
pub mod traits;
pub mod window_owner;
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod xcap_capture;

#[cfg(target_os = "linux")]
pub mod niri;

#[cfg(target_os = "linux")]
pub mod wayland;
#[cfg(target_os = "linux")]
pub mod x11;

#[cfg(target_os = "windows")]
pub mod windows;
#[cfg(target_os = "windows")]
pub mod windows_audio;

pub use share::{ShareBackend, ShareError, ShareSession, ShareSource, start_share, start_x11_share};
pub use traits::ScreenCapturer;
