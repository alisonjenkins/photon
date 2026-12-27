//! Photon's side of a decoder child on macOS, OpenBSD or FreeBSD: starting it, and the line to it.

use std::ffi::OsString;
use std::io::{self, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use super::memory::SharedMemory;
use crate::DECODER_ARGUMENT;
use crate::link::{ChildEnd, DecoderLink, DecoderSandbox, LinkError, SpawnError, Started};
use crate::wire::{Layers, MediaKind, REPLY_BYTES, Reply, Request};

/// How long a child may take to start and confine itself.
const START_PATIENCE: Duration = Duration::from_secs(5);
/// How long a child that has closed its socket gets to finish exiting, so that its own reason
/// is the one reported.
const EXIT_PATIENCE: Duration = Duration::from_millis(100);
/// How long a request may wait for room in the socket. One is out at a time, so there is room
/// unless the child has stopped reading.
const SEND_PATIENCE: Duration = Duration::from_millis(1);

/// The decoder child's program, next to Photon's own.
const PROGRAM: &str = "photon-decoder";

/// Starts `photon-decoder`, which confines itself.
#[derive(Debug, Clone)]
pub struct UnixSandbox {
    program: PathBuf,
    arguments: Vec<OsString>,
}

impl Default for UnixSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl UnixSandbox {
    /// Children run the `photon-decoder` that lies next to this executable. Without it, no
    /// child starts and nothing is decoded.
    #[must_use]
    pub fn new() -> Self {
        let program = std::env::current_exe().map_or_else(
            |error| {
                tracing::error!(%error, "cannot tell where the decoder's program is");
                PathBuf::new()
            },
            |photon| photon.with_file_name(PROGRAM),
        );
        Self::with_program(program, [DECODER_ARGUMENT])
    }

    /// Children run `program arguments... <kind>`.
    #[must_use]
    pub fn with_program(
        program: impl Into<PathBuf>,
        arguments: impl IntoIterator<Item = impl Into<OsString>>,
    ) -> Self {
        Self {
            program: program.into(),
            arguments: arguments.into_iter().map(Into::into).collect(),
        }
    }

    /// The command keeps the child's ends open, and with them the socket: it goes before
    /// anything is read.
    fn start(&self, kind: MediaKind, socket: UnixStream, memory: OwnedFd) -> io::Result<Child> {
        Command::new(&self.program)
            .args(&self.arguments)
            .arg(kind.as_argument())
            // Tokens and paths in the environment are none of the child's business.
            .env_clear()
            .current_dir("/")
            .stdin(OwnedFd::from(socket))
            .stdout(memory)
            .stderr(Stdio::null())
            .spawn()
    }
}

impl DecoderSandbox for UnixSandbox {
    fn spawn(&self, kind: MediaKind) -> Result<Started, SpawnError> {
        // Decoding on the graphics card needs a child that may use its driver.
        if kind == MediaKind::VideoOnCard {
            return Err(SpawnError::Unsupported);
        }
        let (socket, theirs) = UnixStream::pair().map_err(SpawnError::Channel)?;
        socket
            .set_write_timeout(Some(SEND_PATIENCE))
            .map_err(SpawnError::Channel)?;
        let (memory, object) = SharedMemory::new(kind).map_err(SpawnError::Channel)?;
        let child = self
            .start(kind, theirs, object)
            .map_err(SpawnError::Start)?;
        let mut link = UnixLink {
            child: Some(child),
            socket,
            memory,
            kind,
            closed: false,
        };
        let greeting = link
            .receive(START_PATIENCE)
            .map_err(|source| SpawnError::NotReady {
                end: link.end(),
                source,
            })?;
        match greeting {
            Reply::Ready { layers }
                if layers.has(
                    Layers::FILES
                        .with(Layers::NETWORK)
                        .with(Layers::SYSCALLS)
                        .with(Layers::LIMITS),
                ) =>
            {
                Ok(Started {
                    link: Box::new(link),
                    layers,
                })
            }
            Reply::Ready { layers } => Err(SpawnError::Unconfined(layers)),
            Reply::SetupFailed { step, errno } => Err(SpawnError::Setup {
                step,
                source: io::Error::from_raw_os_error(errno.cast_signed()),
            }),
            other => Err(SpawnError::WrongGreeting(other)),
        }
    }
}

/// The line to one child.
struct UnixLink {
    /// `None` once it has ended.
    child: Option<Child>,
    /// A stream: not every one of these systems has a socket that keeps messages whole and also says when the
    /// other end is gone. Every message has the same length, so nothing is lost by that.
    socket: UnixStream,
    memory: SharedMemory,
    kind: MediaKind,
    /// The child has closed its end.
    closed: bool,
}

impl UnixLink {
    fn read_reply(&mut self, patience: Duration) -> Result<Reply, LinkError> {
        let until = Instant::now().checked_add(patience);
        let mut bytes = [0; REPLY_BYTES];
        let mut got = 0;
        while let Some(rest) = bytes.get_mut(got..).filter(|rest| !rest.is_empty()) {
            let left = until.map_or(patience, |until| {
                until.saturating_duration_since(Instant::now())
            });
            // Zero would mean without end.
            if left.is_zero() {
                return Err(LinkError::TimedOut);
            }
            self.socket.set_read_timeout(Some(left))?;
            match self.socket.read(rest) {
                Ok(0) => return Err(LinkError::Closed),
                Ok(more) => got = got.saturating_add(more),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(socket_error(error)),
            }
        }
        Ok(Reply::from_bytes(&bytes)?)
    }
}

/// A closed socket is the child's end, not a failure of the socket.
fn socket_error(error: io::Error) -> LinkError {
    use io::ErrorKind::{BrokenPipe, ConnectionReset, TimedOut, WouldBlock};
    match error.kind() {
        BrokenPipe | ConnectionReset => LinkError::Closed,
        WouldBlock | TimedOut => LinkError::TimedOut,
        _ => LinkError::Io(error),
    }
}

impl DecoderLink for UnixLink {
    fn send(&mut self, request: Request, packet: &[u8]) -> Result<(), LinkError> {
        if u32::try_from(packet.len()).map_or(true, |len| len > self.kind.packet_room()) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
        }
        self.memory.view().write(0, packet)?;
        self.socket
            .write_all(&request.to_bytes())
            .map_err(socket_error)
    }

    fn receive(&mut self, patience: Duration) -> Result<Reply, LinkError> {
        let received = self.read_reply(patience);
        self.closed = matches!(received, Err(LinkError::Closed));
        received
    }

    fn output(&mut self, len: u32) -> Result<Vec<u8>, LinkError> {
        Ok(self.memory.view().read(self.kind.packet_room(), len)?)
    }

    fn end(&mut self) -> ChildEnd {
        let Some(mut child) = self.child.take() else {
            return ChildEnd::Unknown;
        };
        let until = Instant::now().checked_add(EXIT_PATIENCE);
        while self.closed
            && until.is_some_and(|until| Instant::now() < until)
            && matches!(child.try_wait(), Ok(None))
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Changes nothing for one that is already ending: it keeps its own reason.
        if let Err(error) = child.kill() {
            tracing::warn!(%error, "could not stop a decoder child");
        }
        match child.wait() {
            Ok(status) => match (status.signal(), status.code()) {
                (Some(signal), _) => ChildEnd::Signalled { signal },
                (None, Some(code)) => ChildEnd::Exited { code },
                (None, None) => ChildEnd::Unknown,
            },
            Err(error) => {
                tracing::warn!(%error, "could not learn how a decoder child ended");
                ChildEnd::Unknown
            }
        }
    }
}

impl Drop for UnixLink {
    fn drop(&mut self) {
        if self.child.is_some() {
            let _ = self.end();
        }
    }
}
