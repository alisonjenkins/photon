//! Decoding a whole video file, as fast as it goes: to write it anew, not to watch it.

use std::ops::ControlFlow;
use std::time::Duration;

use photon_types::I420Frame;

use crate::video_player::VideoClip;

/// Decodes the pictures of a file where a fault in the decoder cannot reach the account.
pub trait VideoReader: Send + Sync {
    /// Gives `take` each picture of `clip`, upright and in the order they are shown, with when
    /// it is shown. Blocks until the last one, or until `take` breaks.
    ///
    /// `false` when some could not be decoded, or `take` broke.
    fn read(
        &self,
        clip: &VideoClip,
        take: &mut dyn FnMut(Duration, I420Frame) -> ControlFlow<()>,
    ) -> bool;
}
