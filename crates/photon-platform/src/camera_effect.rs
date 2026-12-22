//! The camera's background effect (spec 020, lane C1): what goes behind the person, and the
//! back-end that puts it there.
//!
//! The core decides which backdrop is in effect and runs the effect on each camera picture
//! just before it is encoded, in place. An effect that fails is dropped until the choice
//! changes, and the camera goes on as captured, so no error here ever stops the camera.

use std::sync::Arc;

use photon_types::I420Frame;

use crate::{MaybeSend, MaybeSync};

/// What goes behind the person.
#[derive(Debug, Clone)]
pub enum Backdrop {
    /// The camera's own background, blurred; `strong` blurs further.
    Blur { strong: bool },
    /// One plain colour.
    Colour { red: u8, green: u8, blue: u8 },
    /// A picture, scaled to cover the frame.
    Picture(Arc<I420Frame>),
}

/// Two pictures are the same backdrop only when they are the same loaded picture: comparing
/// pixels would cost a frame's worth of reads to learn nothing the loader does not know.
impl PartialEq for Backdrop {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Blur { strong: a }, Self::Blur { strong: b }) => a == b,
            (
                Self::Colour {
                    red: r1,
                    green: g1,
                    blue: b1,
                },
                Self::Colour {
                    red: r2,
                    green: g2,
                    blue: b2,
                },
            ) => (r1, g1, b1) == (r2, g2, b2),
            (Self::Picture(a), Self::Picture(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

impl Eq for Backdrop {}

/// Who the backdrop goes behind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum InFront {
    /// The person at the camera, and anyone about as large in the picture beside them.
    #[default]
    Nearest,
    /// Everyone the camera sees.
    Everyone,
}

/// Why an effect could not be made or could not process a picture.
#[derive(Debug, thiserror::Error)]
pub enum EffectError {
    /// This build has no way to find the person (no model, or no back-end at all).
    #[error("camera background effects are not part of this build")]
    NotBuilt,
    /// The back-end failed; `source` says how.
    #[error("the camera background effect failed")]
    Backend {
        #[source]
        source: crate::BoxError,
    },
}

/// Puts one backdrop behind the person, picture after picture. It keeps what it learns
/// between pictures (where the person was), so one is made per backdrop per call.
pub trait FrameEffect: MaybeSend {
    /// Change `frame` in place.
    ///
    /// # Errors
    /// [`EffectError`] when this picture could not be processed; it is then sent as it was.
    fn apply(&mut self, frame: &mut I420Frame) -> Result<(), EffectError>;
}

/// Makes effects. One per platform.
pub trait CameraEffectBackends: MaybeSend + MaybeSync {
    /// # Errors
    /// [`EffectError`] when the effect cannot be made, such as a model that will not load.
    fn effect(
        &self,
        backdrop: &Backdrop,
        in_front: InFront,
    ) -> Result<Box<dyn FrameEffect>, EffectError>;
}

/// A build with no background effects: every effect answers [`EffectError::NotBuilt`].
#[derive(Debug, Clone, Copy, Default)]
pub struct NoCameraEffects;

impl CameraEffectBackends for NoCameraEffects {
    fn effect(
        &self,
        _backdrop: &Backdrop,
        _in_front: InFront,
    ) -> Result<Box<dyn FrameEffect>, EffectError> {
        Err(EffectError::NotBuilt)
    }
}
