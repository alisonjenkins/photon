pub mod audio_pipeline;
pub mod e2ee_io;
pub mod engine;
pub mod error;
pub mod inbound_links;
pub mod keyframe_needs;
pub mod livekit;
pub mod peer_connection;
pub mod stun;
pub mod video_pipeline;
#[cfg(feature = "whip-ingest")]
pub mod whip;
pub mod wire_readings;

pub use audio_pipeline::{
    start_playback as start_audio_playback,
    start_playback_with_diagnostics as start_audio_playback_with_diagnostics,
};
pub use e2ee_io::EncryptionPolicy;
pub use engine::{IoCommand, LiveKitCallMedia, LiveKitMediaSession, WebRtcEngine};
pub use error::WebRtcError;
pub use livekit::{LiveKitRoom, RoomEvent};
pub use peer_connection::{PcEvent, PeerConnectionHandle};

// Re-export E2EE types used by callers
pub use photon_e2ee::{E2eeContext, E2eeOptions};
