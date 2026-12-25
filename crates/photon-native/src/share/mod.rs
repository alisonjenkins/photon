//! Screen sharing without a GUI: the publish path, the transcoder, the audio gate and the
//! indicator state. The share controls ([`control`]) wire them together for one call.

pub mod audio;
pub mod control;
pub mod feed;
pub mod follow;
pub mod indicator;
pub mod passthrough;
pub mod picker;
pub mod preview;
pub mod publish;
pub mod sound;
pub mod transcode;
