//! Writing down what the people in a call say, on this computer.

use std::sync::Arc;

/// A piece of the speech model that has to be fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelPart {
    pub name: String,
    pub url: String,
    pub bytes: u64,
}

/// Takes one [`ModelPart`] as it arrives. Dropped before [`Self::finish`], it leaves nothing.
pub trait PartWriter: Send {
    /// # Errors
    /// The reason, in words for the user, when it cannot be kept or is longer than it says.
    fn write(&mut self, bytes: &[u8]) -> Result<(), String>;

    /// Keeps the part, once it is found to be whole and the one expected.
    ///
    /// # Errors
    /// The reason, in words for the user, when it is not.
    fn finish(self: Box<Self>) -> Result<(), String>;
}

/// Something about the captions, from any thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptionNews {
    /// `user_id` is saying `text`: all of a line so far, which is done once `ended`.
    Said {
        user_id: Arc<str>,
        text: String,
        ended: bool,
    },
    /// The model is read, and what is said from now on is written down.
    Listening,
    /// Nothing more is written down, for this reason.
    Failed { reason: String },
}

pub type TellCaptions = Arc<dyn Fn(CaptionNews) + Send + Sync>;

/// Writes down speech.
pub trait Captioner: Send + Sync {
    /// What is not on this computer yet of the speech model.
    fn missing(&self) -> Vec<ModelPart>;

    /// Makes room for `part`.
    ///
    /// # Errors
    /// The reason, in words for the user, when it cannot be kept here.
    fn begin(&self, part: &ModelPart) -> Result<Box<dyn PartWriter>, String>;

    /// How many bytes of the model are on this computer.
    fn kept_bytes(&self) -> u64;

    /// Deletes the model from this computer. What listens now goes on.
    ///
    /// # Errors
    /// The reason, in words for the user, when it is still here.
    fn forget(&self) -> Result<(), String>;

    /// Writes down the call from now on, telling `tell`, until [`Self::stop`]. Returns at
    /// once; the model is read on a thread of its own.
    fn listen(&self, tell: TellCaptions);

    /// Stops, and lets go of the model.
    fn stop(&self);
}
