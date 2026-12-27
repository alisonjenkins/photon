//! The decoder child: confine, then decode what arrives until the socket closes.
//!
//! Standard input is the socket and standard output the shared buffer, so nothing has to be
//! named on the command line and no descriptor number has to be trusted.

use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::fd::AsFd as _;
use std::process::ExitCode;

use super::check;
use super::confine::{ConfineError, confine, drop_inherited};
use super::memory::SharedMemory;
use crate::serve::{Line, serve};
use crate::wire::{Layers, MediaKind, REQUEST_BYTES, Reply, Request, SetupStep};

/// Seconds a packet may take before the system ends the child. Photon gives up on it much
/// earlier, but a Photon that is gone cannot.
const LONGEST_PACKET: u32 = 10;

/// Run as a decoder child until Photon closes the socket.
#[must_use]
pub fn run(kind: MediaKind) -> ExitCode {
    let channel = match set_up(kind) {
        Ok((channel, layers)) => channel.reply(Reply::Ready { layers }).map(|()| channel),
        Err((error, channel)) => {
            if let Some(channel) = channel {
                // Nobody is left to tell if this fails too; the exit code still says it.
                let _ = channel.reply(Reply::SetupFailed {
                    step: error.step,
                    errno: error.source.raw_os_error().unwrap_or(0).cast_unsigned(),
                });
            }
            return ExitCode::from(3);
        }
    };
    match channel.and_then(|channel| serve(kind, &channel)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(4),
    }
}

fn set_up(kind: MediaKind) -> Result<(Channel, Layers), (ConfineError, Option<Channel>)> {
    drop_inherited().map_err(|error| (error, None))?;
    let channel = Channel::from_standard_streams(kind)
        .map_err(|error| (ConfineError::at(SetupStep::Descriptors)(error), None))?;
    match confine(kind) {
        Ok(layers) => Ok((channel, layers)),
        Err(error) => Err((error, Some(channel))),
    }
}

/// Both ends of the conversation with Photon.
pub struct Channel {
    /// Read and written as a file: that needs no call that could also reach the network.
    socket: File,
    memory: SharedMemory,
}

impl Channel {
    /// Take over standard input and output, which then lead nowhere, so a library that prints
    /// cannot write to Photon.
    ///
    /// # Errors
    ///
    /// The system's error if they are not a socket and the shared buffer for `kind`.
    pub fn from_standard_streams(kind: MediaKind) -> io::Result<Self> {
        let socket = File::from(io::stdin().as_fd().try_clone_to_owned()?);
        let memory = SharedMemory::map(io::stdout().as_fd(), kind)?;
        #[allow(unsafe_code, reason = "standard streams cannot be replaced safely")]
        // SAFETY: takes numbers of descriptors that are always open and that nothing owns.
        unsafe {
            check(libc::dup2(2, 0))?;
            check(libc::dup2(2, 1))?;
        }
        Ok(Self { socket, memory })
    }

    /// # Errors
    ///
    /// The system's error, when Photon is gone.
    pub fn reply(&self, reply: Reply) -> io::Result<()> {
        self.send(&reply.to_bytes())
    }

    /// Send any bytes at all, which only a child that misbehaves on purpose needs.
    ///
    /// # Errors
    ///
    /// As [`Self::reply`].
    pub fn send(&self, bytes: &[u8]) -> io::Result<()> {
        (&self.socket).write_all(bytes)
    }

    /// The next request, or `None` once Photon has closed the socket.
    ///
    /// # Errors
    ///
    /// The system's error, or [`io::ErrorKind::InvalidData`] for bytes that are no request.
    pub fn next(&self) -> io::Result<Option<Request>> {
        end_in(0);
        let mut bytes = [0; REQUEST_BYTES];
        match (&self.socket).read_exact(&mut bytes) {
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
            result => result?,
        }
        end_in(LONGEST_PACKET);
        Request::from_bytes(&bytes)
            .map(Some)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Write `bytes` where Photon looks for what a packet of `kind` decoded to.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidInput`] if they do not fit.
    pub fn write_output(&self, kind: MediaKind, bytes: &[u8]) -> io::Result<()> {
        self.memory.view().write(kind.packet_room(), bytes)
    }
}

/// Let the system end this process in `seconds`, or never for 0.
fn end_in(seconds: u32) {
    #[allow(unsafe_code, reason = "alarms have no safe wrapper")]
    // SAFETY: takes a number. Nothing here handles the signal, which then ends the process.
    unsafe {
        libc::alarm(seconds);
    }
}

impl Line for Channel {
    fn next(&self) -> io::Result<Option<Request>> {
        Self::next(self)
    }

    fn packet(&self, len: u32) -> io::Result<Vec<u8>> {
        self.memory.view().read(0, len)
    }

    fn write_output(&self, kind: MediaKind, bytes: &[u8]) -> io::Result<()> {
        Self::write_output(self, kind, bytes)
    }

    fn reply(&self, reply: Reply) -> io::Result<()> {
        Self::reply(self, reply)
    }
}
