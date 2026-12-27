//! Photon's side of a Windows decoder child: starting it, and the line to it.

use std::ffi::OsString;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

use super::memory::SharedMemory;
use super::pipe::{Pipe, ends_within};
use super::start::{Confined, exit_code, kill, start};
use crate::DECODER_ARGUMENT;
use crate::link::{ChildEnd, DecoderLink, DecoderSandbox, LinkError, SpawnError, Started};
use crate::wire::{Layers, MediaKind, Reply, Request};

/// How long a child may take to start and look at its confinement.
const START_PATIENCE: Duration = Duration::from_secs(5);
/// How long a child that has closed its pipe gets to finish exiting, so that its own reason
/// is the one reported.
const EXIT_PATIENCE: Duration = Duration::from_millis(100);
/// How long one that was killed may take to be gone. The system does not need it.
const KILL_PATIENCE: Duration = Duration::from_secs(1);

/// The decoder child's program, next to Photon's own.
const PROGRAM: &str = "photon-decoder.exe";

/// Starts `photon-decoder.exe` confined by an `AppContainer`, a job object and the system's own
/// restrictions on what a process may do.
#[derive(Debug, Clone)]
pub struct WindowsSandbox {
    program: PathBuf,
    arguments: Vec<OsString>,
}

impl Default for WindowsSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl WindowsSandbox {
    /// Children run the `photon-decoder.exe` that lies next to this executable. Without it, no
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

    /// Children run `program arguments... <kind> <pipe> <memory>`.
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
}

impl DecoderSandbox for WindowsSandbox {
    fn spawn(&self, kind: MediaKind) -> Result<Started, SpawnError> {
        // Decoding on the graphics card needs a child that may use its driver.
        if kind == MediaKind::VideoOnCard {
            return Err(SpawnError::Unsupported);
        }
        let (pipe, theirs) = Pipe::pair().map_err(SpawnError::Channel)?;
        let memory = SharedMemory::new(kind).map_err(SpawnError::Channel)?;
        let child = start(
            &self.program,
            &self.arguments,
            kind,
            [&theirs, memory.section()],
        )
        .map_err(SpawnError::Start)?;
        // The child has its own; with this one open, the pipe would not close with it.
        drop(theirs);
        let mut link = WindowsLink {
            child,
            pipe,
            memory,
            kind,
            closed: false,
            end: None,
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

/// The line to one child. The job in `child` ends it when this is dropped, or Photon ends.
struct WindowsLink {
    child: Confined,
    pipe: Pipe,
    memory: SharedMemory,
    kind: MediaKind,
    /// The child has closed its end.
    closed: bool,
    end: Option<ChildEnd>,
}

impl DecoderLink for WindowsLink {
    fn send(&mut self, request: Request, packet: &[u8]) -> Result<(), LinkError> {
        if u32::try_from(packet.len()).map_or(true, |len| len > self.kind.packet_room()) {
            return Err(io::Error::from(io::ErrorKind::InvalidInput).into());
        }
        self.memory.view().write(0, packet)?;
        self.pipe.send(&request.to_bytes())
    }

    fn receive(&mut self, patience: Duration) -> Result<Reply, LinkError> {
        let received = self.pipe.receive(patience, &self.child.process);
        self.closed = matches!(received, Err(LinkError::Closed));
        Ok(Reply::from_bytes(&received?)?)
    }

    fn output(&mut self, len: u32) -> Result<Vec<u8>, LinkError> {
        Ok(self.memory.view().read(self.kind.packet_room(), len)?)
    }

    fn end(&mut self) -> ChildEnd {
        if let Some(end) = self.end {
            return end;
        }
        if !(self.closed && ends_within(&self.child.process, EXIT_PATIENCE)) {
            kill(&self.child);
        }
        let end = if ends_within(&self.child.process, KILL_PATIENCE) {
            exit_code(&self.child.process)
                .map_or(ChildEnd::Unknown, |code| ChildEnd::Exited { code })
        } else {
            ChildEnd::Unknown
        };
        *self.end.insert(end)
    }
}
