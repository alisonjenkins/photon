pub mod audio_pipeline;
mod blocking_recv;
pub mod direct;
pub mod e2ee_io;
pub mod engine;
pub mod error;
pub mod keyframe_needs;
pub mod livekit;
pub mod locked_tracks;
pub mod media_socket;
pub mod peer_connection;
pub mod relay_paths;
pub mod socket_reader;
pub mod stun;
pub mod tcp_paths;
pub mod video_pipeline;
pub mod voice_arrivals;
mod voice_delay;
#[cfg(test)]
mod voice_through_loss;
#[cfg(feature = "whip-ingest")]
pub mod whip;

pub use e2ee_io::EncryptionPolicy;
pub use engine::{IoCommand, LiveKitCallMedia, LiveKitMediaSession, WebRtcEngine};
pub use error::WebRtcError;
pub use livekit::{LiveKitRoom, RoomEvent};
pub use peer_connection::{PcEvent, PeerConnectionHandle};

// Re-export E2EE types used by callers
pub use photon_e2ee::{E2eeContext, E2eeOptions};
