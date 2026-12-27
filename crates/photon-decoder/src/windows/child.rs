//! The decoder child: see that it is confined, then decode what arrives until the pipe closes.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read as _, Write as _};
use std::os::windows::io::{FromRawHandle as _, OwnedHandle, RawHandle};
use std::process::ExitCode;

use super::confine::confine;
use super::memory::SharedMemory;
use crate::serve::{Line, serve};
use crate::wire::{MediaKind, REQUEST_BYTES, Reply, Request};

/// Run as a decoder child until Photon closes the pipe. The handles follow in `arguments`.
#[must_use]
pub fn run(kind: MediaKind, arguments: impl Iterator<Item = OsString>) -> ExitCode {
    let Ok(channel) = Channel::from_arguments(kind, arguments) else {
        return ExitCode::from(2);
    };
    let ready = match confine(kind) {
        Ok(layers) => channel.reply(Reply::Ready { layers }),
        Err(error) => {
            // Nobody is left to tell if this fails too; the exit code still says it.
            let _ = channel.reply(Reply::SetupFailed {
                step: error.step,
                errno: error.source.raw_os_error().unwrap_or(0).cast_unsigned(),
            });
            return ExitCode::from(3);
        }
    };
    match ready.and_then(|()| serve(kind, &channel)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(4),
    }
}

/// Both ends of the conversation with Photon.
pub struct Channel {
    pipe: File,
    memory: SharedMemory,
}

impl Channel {
    /// Take over the pipe and the shared memory, whose handles Photon wrote after the kind.
    ///
    /// # Errors
    ///
    /// [`io::ErrorKind::InvalidInput`] if `arguments` does not start with two handles, or the
    /// system's error if the second is not the shared memory.
    pub fn from_arguments(
        kind: MediaKind,
        mut arguments: impl Iterator<Item = OsString>,
    ) -> io::Result<Self> {
        let mut handle = || {
            let number = arguments.next()?.to_str()?.parse::<usize>().ok()?;
            let handle: RawHandle = std::ptr::with_exposed_provenance_mut(number);
            #[allow(unsafe_code, reason = "a handle that was inherited is only a number")]
            // SAFETY: Photon started this process with these two handles for it alone, and
            // nothing else here has looked at the arguments. Anyone else who starts it with
            // other numbers only spoils a process of their own.
            (number != 0).then(|| unsafe { OwnedHandle::from_raw_handle(handle) })
        };
        let (Some(pipe), Some(section)) = (handle(), handle()) else {
            return Err(io::ErrorKind::InvalidInput.into());
        };
        Ok(Self {
            pipe: File::from(pipe),
            memory: SharedMemory::map(section, kind)?,
        })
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
        (&self.pipe).write_all(bytes)
    }

    /// The next request, or `None` once Photon has closed the pipe.
    ///
    /// # Errors
    ///
    /// The system's error, or [`io::ErrorKind::InvalidData`] for bytes that are no request.
    pub fn next(&self) -> io::Result<Option<Request>> {
        let mut bytes = [0; REQUEST_BYTES];
        let got = (&self.pipe).read(&mut bytes)?;
        if got == 0 {
            return Ok(None);
        }
        Request::from_bytes(bytes.get(..got).unwrap_or_default())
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
