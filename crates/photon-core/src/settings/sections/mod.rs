//! The settings pages whose data lives in the core. A GUI shows them from the published
//! pages; the pages still on the Bevy side move here one at a time.

pub mod account;
pub mod appearance;
#[cfg(not(target_arch = "wasm32"))]
mod authorities;
mod all_sound;
pub mod backup;
mod call_overlay;
pub mod calls;
pub mod camera;
mod heard_first;
pub mod hidden_reactions;
pub mod language;
mod lower_others;
#[cfg(not(target_arch = "wasm32"))]
pub mod network;
pub mod notifications;
#[cfg(not(target_arch = "wasm32"))]
pub mod obs;
#[cfg(not(target_arch = "wasm32"))]
mod own_certificate;
pub mod privacy;
pub mod ring_ask;
pub mod ring_speaker;
pub mod search;
mod share_clip;
pub mod shortcuts;
pub mod sounds;
pub mod startup;
pub mod streamer;
pub mod telemetry;
pub mod time;
mod video_format;
pub mod voice;
