//! Turns speech into words on this computer (spec 021 B16).
//!
//! [`SpeechModel`] holds the model, which is loaded once from the files of
//! [`files`](mod@files) and shared. A [`Listener`] is one person's voice: it takes their
//! sound as it comes and gives the words so far.

pub mod files;
mod listener;
mod loudness;
mod model;
mod spectrum;
mod thin;
mod words;

pub use listener::{Heard, Listener};
pub use model::{ModelBytes, SpeechError, SpeechModel};
pub use thin::Thinner;

/// The samples a second the model reads.
pub const RATE: u32 = 16_000;
