//! The seam between the shared host and one operating system's sandbox.

use std::fmt;
use std::io;
use std::time::Duration;

#[cfg(target_os = "linux")]
use photon_codec::vaapi::prime::PrimeError;
use photon_types::dmabuf::{DmaBufLease, LeaseReturns};
use thiserror::Error;

use crate::wire::{Layers, LentPicture, MediaKind, Reply, Request, SetupStep, WireError};

/// Starts confined decoder children. One implementation per operating system.
pub trait DecoderSandbox: Send + Sync {
    /// Start a child for `kind` and wait until it reports that it is confined.
    ///
    /// # Errors
    ///
    /// [`SpawnError`] when no confined child is running afterwards. There is nothing to fall
    /// back to: without a child, nothing is decoded.
    fn spawn(&self, kind: MediaKind) -> Result<Started, SpawnError>;
}

/// A child that is confined and waiting.
pub struct Started {
    pub link: Box<dyn DecoderLink>,
    pub layers: Layers,
}

/// The line to one running child. Dropping it ends the child.
pub trait DecoderLink: Send {
    /// Put `packet` in the shared buffer and send `request`. Never waits for the child.
    ///
    /// # Errors
    ///
    /// [`LinkError`]; the child is of no more use after any of them.
    fn send(&mut self, request: Request, packet: &[u8]) -> Result<(), LinkError>;

    /// Wait up to `patience` for the child's next reply.
    ///
    /// # Errors
    ///
    /// As [`Self::send`].
    fn receive(&mut self, patience: Duration) -> Result<Reply, LinkError>;

    /// A private copy of the first `len` bytes of the output part of the shared buffer. A
    /// copy, so that what was checked is what is used even if the child keeps writing.
    ///
    /// # Errors
    ///
    /// As [`Self::send`].
    fn output(&mut self, len: u32) -> Result<Vec<u8>, LinkError>;

    /// Take the picture the last reply lent, once its buffers are what it says they are.
    /// Dropping it hands it back through `returns`.
    ///
    /// # Errors
    ///
    /// [`LentError`], always where no child can lend pictures.
    fn lent(
        &mut self,
        _picture: &LentPicture,
        _returns: &LeaseReturns,
    ) -> Result<DmaBufLease, LentError> {
        Err(LentError::Count(0))
    }

    /// Stop the child, if it has not stopped by itself, and say how it ended.
    fn end(&mut self) -> ChildEnd;
}

/// How a child ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChildEnd {
    Exited {
        code: i32,
    },
    Signalled {
        signal: i32,
    },
    /// It made a system call that decoding does not need. Either our list is missing one, or
    /// a packet took the decoder over.
    ForbiddenCall,
    /// The same, and it said which call: its number, and its second argument.
    ForbiddenCallTo {
        call: u32,
        second: u32,
    },
    /// The system would not say.
    Unknown,
}

impl fmt::Display for ChildEnd {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exited { code } => write!(f, "exited with code {code}"),
            Self::Signalled { signal } => write!(f, "was ended by signal {signal}"),
            Self::ForbiddenCall => f.write_str("was stopped at a forbidden system call"),
            Self::ForbiddenCallTo { call, second } => {
                write!(f, "was stopped at forbidden system call {call}")?;
                if is_ioctl(*call) {
                    write!(f, ", an ioctl with request {second:#010x}")?;
                }
                Ok(())
            }
            Self::Unknown => f.write_str("ended in an unknown way"),
        }
    }
}

#[cfg(target_os = "linux")]
fn is_ioctl(call: u32) -> bool {
    i64::from(call) == libc::SYS_ioctl
}

#[cfg(not(target_os = "linux"))]
const fn is_ioctl(_: u32) -> bool {
    false
}

/// Why the line to a child failed.
#[derive(Debug, Error)]
pub enum LinkError {
    #[error("the decoder child closed its end")]
    Closed,
    #[error("the decoder child did not answer in time")]
    TimedOut,
    #[error("the decoder child sent a message it cannot have meant")]
    Malformed(#[from] WireError),
    #[error("the shared buffer or the socket failed")]
    Io(#[from] io::Error),
}

/// Why a lent picture was not taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LentError {
    #[error("it came with {0} buffers")]
    Count(usize),
    #[error("what came with it is not a graphics buffer")]
    NotABuffer,
    #[error("its pixel order {0:#018x} is not one this takes")]
    Modifier(u64),
    #[cfg(target_os = "linux")]
    #[error("it does not fit its buffers")]
    Layout(#[source] PrimeError),
}

/// Why no confined child is running.
#[derive(Debug, Error)]
pub enum SpawnError {
    #[error("could not create the socket and buffer shared with the decoder child")]
    Channel(#[source] io::Error),
    #[error("could not start the decoder child")]
    Start(#[source] io::Error),
    #[error("the decoder child could not be confined: {step:?} failed")]
    Setup {
        step: SetupStep,
        #[source]
        source: io::Error,
    },
    #[error("the decoder child {end} before it was ready")]
    NotReady {
        end: ChildEnd,
        #[source]
        source: LinkError,
    },
    #[error("the decoder child's first message was {0:?}")]
    WrongGreeting(Reply),
    /// It reported that it is running without the layers it must have.
    #[error("the decoder child is not confined enough: {0:?}")]
    Unconfined(Layers),
    /// Photon has no sandbox for this system yet, and does not decode without one.
    #[error("there is no decoder sandbox for this system yet")]
    Unsupported,
    #[error("the thread that starts decoder children is gone")]
    NoStarter,
}
