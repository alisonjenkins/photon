//! The microphone's processing chain (spec 020): which stages run, in what order, on each
//! frame the microphone sends, and the gate that decides when it is let through.
//!
//! The chain makes a stage only when it is turned on and drops it when it is turned off, so
//! a stage that is off costs nothing. A stage that fails is left out for the rest of the
//! chain's life and the audio goes on without it.

mod board;
mod chain;
mod gate;
mod noisy;
mod reference;
mod send;
mod overhear;
mod silent;
mod talk;
mod tape;
mod upstream;

pub use noisy::{NoiseMeter, NoisyMic};
pub use board::CallSounds;
pub use chain::{ChainReport, VoiceChain};
pub use gate::Gate;
pub use reference::{AllSoundListener, PlayedReference};
pub use send::{MicVoice, VoiceControl, VoiceProcessor};
pub use overhear::{OverhearChoice, Overheard};
pub use silent::SilentMic;
pub use talk::TalkGate;
pub use tape::CallTape;
pub use upstream::{UpstreamFinding, in_effect, upstream_note, upstream_vm};
