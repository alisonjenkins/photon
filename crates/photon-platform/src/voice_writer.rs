//! Writing down what is said in a voice message, on this computer.

use std::sync::Arc;

use crate::voice_player::VoiceClip;
use crate::voice_player::VoiceRun;

/// What a writer says while it writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VoiceWords {
    /// All the words so far.
    SoFar(String),
    /// The message was heard to its end, and these are all its words.
    All(String),
    /// Nothing more is written, for this reason.
    Failed { reason: String },
}

/// Where a writer says how it goes. Called from a thread of the writer's own.
pub type TellWords = Arc<dyn Fn(VoiceWords) + Send + Sync>;

/// Writes down voice messages, with the model that a [`Captioner`](crate::captions::Captioner)
/// keeps.
pub trait VoiceWriter: Send + Sync {
    /// Write down `clip`, telling `tell`, until the run is dropped. Returns at once. One that
    /// is asked for while another is written waits for it.
    fn write(&self, clip: VoiceClip, tell: TellWords) -> VoiceRun;
}
