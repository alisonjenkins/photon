pub mod audio_capture;
pub mod audio_debug_dump;
pub mod audio_events;
pub mod audio_playback;
#[cfg(target_os = "linux")]
mod audio_thread;
pub mod auto_gain;
pub mod camera;
mod capture_queue;
pub mod captured_frame;
pub mod device_enumeration;
pub mod device_holders;
pub mod even_loudness;
pub mod fake_camera;
pub mod fake_mic;
pub mod mjpeg;
pub mod nokhwa_camera;
#[cfg(target_os = "linux")]
pub mod other_apps;
pub mod panning;
#[cfg(target_os = "linux")]
pub mod pipewire_audio;
#[cfg(target_os = "linux")]
mod pipewire_camera;
#[cfg(target_os = "linux")]
pub mod pipewire_capture;
#[cfg(target_os = "linux")]
pub mod pipewire_nodes;
#[cfg(target_os = "linux")]
mod pipewire_source;
#[cfg(any(target_os = "linux", windows))]
pub mod computer_sound;
pub mod playback_tap;
mod playout_depth;
pub mod sound_effects;
#[cfg(windows)]
mod speaker_loopback;
pub mod speakers;
pub mod stream_config;
pub mod stretch;
pub mod upright;
#[cfg(target_os = "linux")]
pub mod upstream;
pub mod video_source;
pub mod voice_tap;
