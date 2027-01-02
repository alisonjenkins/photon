//! The call machinery that has moved out of the Bevy app (spec 016 step 11).

#[cfg(not(target_arch = "wasm32"))]
mod camera_sizes;
pub mod connection;
pub mod camera_relief;
pub mod controls;
pub mod cut_off;
pub mod delayed_leave;
pub mod diagnostics;
pub mod door;
pub mod frames;
mod grant_race;
pub mod heard_first;
pub mod indicator;
pub mod key_delivery;
mod key_asks;
pub mod keys;
pub mod locked_media;
#[cfg(not(target_arch = "wasm32"))]
pub mod media_pipeline;
pub mod left_alone;
pub mod members;
pub mod mute_asks;
mod taken_out;
pub mod mic_muted;
pub mod missing_servers;
pub mod multi_sfu;
mod others_sharing;
pub mod outgoing;
pub mod owner;
pub mod participants;
pub mod paused;
pub mod peer_words;
pub mod presence_feed;
pub mod pump;
#[cfg(not(target_arch = "wasm32"))]
mod quiet_mic;
mod recovery;
pub mod remote;
pub mod running_time;
pub mod screen_control;
pub mod session;
pub mod share_cut;
pub mod share_marks;
mod share_pause;
pub mod sights;
pub mod state;
pub mod status;
pub mod tiles;
pub mod topic;
pub mod stage;
pub mod unsupported;
#[cfg(not(target_arch = "wasm32"))]
mod upload_fit;
pub mod video_quality;
mod waiting;
pub mod watch_together;
pub mod weak_links;
