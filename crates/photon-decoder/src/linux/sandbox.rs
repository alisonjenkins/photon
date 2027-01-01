//! Photon's side of a Linux decoder child: starting it, and the line to it.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::fs::FileExt as _;
use std::os::unix::process::ExitStatusExt as _;
#[cfg(target_os = "android")]
use std::path::Path;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use photon_types::dmabuf::{DmaBufLease, LeaseReturns, MAX_PLANES};
use rustix::event::{PollFd, PollFlags, Timespec};
use rustix::fs::{MemfdFlags, SealFlags};
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SendFlags, SocketFlags,
    SocketType,
};

use crate::DECODER_ARGUMENT;
use crate::link::{
    ChildEnd, DecoderLink, DecoderSandbox, LentError, LinkError, SpawnError, Started,
};
use crate::wire::{Layers, LentPicture, MediaKind, REPLY_BYTES, Reply, Request};

/// How long a child may take to start and confine itself.
const START_PATIENCE: Duration = Duration::from_secs(5);
/// How long a child that has closed its socket gets to finish exiting, so that its own reason
/// is the one reported.
const EXIT_PATIENCE: Duration = Duration::from_millis(100);

/// Freed memory a child keeps for the next picture, in bytes: 32 MiB, the most glibc takes.
const KEPT_MEMORY: &str = "33554432";

/// The decoder child's program as the Android package carries it: with a library's name, or
/// the installer would not unpack it.
#[cfg(target_os = "android")]
const PACKAGED: &str = "libphoton_decoder.so";

/// Where the package's native code was unpacked to.
#[cfg(target_os = "android")]
static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();

/// Say where the decoder child's program is, before the first decoder is made. Only the first
/// answer counts. Until there is one, nothing is decoded.
#[cfg(target_os = "android")]
pub fn set_program_directory(directory: &Path) {
    // A second one would be the same: the package does not move while it runs.
    let _ = DIRECTORY.set(directory.to_path_buf());
}

/// Starts this executable again as a decoder child confined by seccomp and Landlock.
///
/// On Android the child is a program in the package, and there is no Landlock.
#[derive(Debug, Clone)]
pub struct LinuxSandbox {
    program: PathBuf,
    arguments: Vec<OsString>,
}

impl Default for LinuxSandbox {
    fn default() -> Self {
        Self::new()
    }
}

impl LinuxSandbox {
    /// Children run this very executable, whose `main` must call
    /// [`crate::run_as_decoder_child`].
    #[cfg(target_os = "linux")]
    #[must_use]
    pub fn new() -> Self {
        // Not the path: an update may have replaced or removed the file, and the child has to
        // be the same build as this process.
        Self::with_program("/proc/self/exe", [DECODER_ARGUMENT])
    }

    /// Children run the program in the directory given to [`set_program_directory`]. Without
    /// one there is no child, and so no decoding.
    #[cfg(target_os = "android")]
    #[must_use]
    pub fn new() -> Self {
        // An app's process is Java's, so it cannot be run again; and of the files an app may
        // run, only those the installer unpacked.
        let program = DIRECTORY.get().map(|directory| directory.join(PACKAGED));
        Self::with_program(program.unwrap_or_default(), [DECODER_ARGUMENT])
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

    fn command(&self, kind: MediaKind) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(&self.arguments)
            .arg(kind.as_argument())
            // Tokens and paths in the environment are none of the child's business. The
            // library path is: the Nix shell finds the codec libraries through it.
            .env_clear()
            // Every picture is freed before the next is decoded. By default glibc hands that
            // memory back and faults it in again each time, about 1 ms for a 720p picture.
            .env("MALLOC_TRIM_THRESHOLD_", KEPT_MEMORY)
            .env("MALLOC_MMAP_THRESHOLD_", KEPT_MEMORY)
            .current_dir("/")
            .stderr(Stdio::null());
        // The C++ library the codecs need lies next to the program.
        #[cfg(target_os = "android")]
        if let Some(directory) = self.program.parent() {
            command.env("LD_LIBRARY_PATH", directory);
        }
        #[cfg(target_os = "linux")]
        if let Some(path) = std::env::var_os("LD_LIBRARY_PATH") {
            command.env("LD_LIBRARY_PATH", path);
        }
        if kind == MediaKind::VideoOnCard {
            // Mesa would keep compiled shaders in the user's cache folder, out of reach.
            command.env("MESA_SHADER_CACHE_DISABLE", "true");
        }
        command
    }
}

impl DecoderSandbox for LinuxSandbox {
    fn spawn(&self, kind: MediaKind) -> Result<Started, SpawnError> {
        // No program yet, and no graphics card's decoder on Android at all.
        #[cfg(target_os = "android")]
        if self.program.as_os_str().is_empty() || kind == MediaKind::VideoOnCard {
            return Err(SpawnError::Unsupported);
        }
        let (socket, buffer, stdin, stdout) = channel(kind).map_err(SpawnError::Channel)?;
        let mut command = self.command(kind);
        command.stdin(stdin).stdout(stdout);
        let child = start(command)?;
        let mut link = LinuxLink {
            child: Some(child),
            socket,
            buffer,
            kind,
            closed: false,
            attached: Vec::new(),
        };
        let greeting = link
            .receive(START_PATIENCE)
            .map_err(|source| SpawnError::NotReady {
                end: link.end(),
                source,
            })?;
        match greeting {
            Reply::Ready { layers } if layers.has(Layers::SYSCALLS.with(Layers::LIMITS)) => {
                Ok(Started {
                    link: Box::new(link),
                    layers,
                })
            }
            Reply::Ready { layers } => Err(SpawnError::Unconfined(layers)),
            Reply::SetupFailed { step, errno } => Err(SpawnError::Setup {
                step,
                source: i32::try_from(errno)
                    .map_or_else(io::Error::other, io::Error::from_raw_os_error),
            }),
            other => Err(SpawnError::WrongGreeting(other)),
        }
    }
}

/// The socket and buffer Photon keeps, and the same two for the child.
fn channel(kind: MediaKind) -> io::Result<(OwnedFd, File, Stdio, Stdio)> {
    // Whole messages, and an end that closes when the other process does.
    let (ours, theirs) = rustix::net::socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )?;
    let memory = rustix::fs::memfd_create(
        "photon-decoder",
        MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING,
    )?;
    let size = u64::from(kind.packet_room()).saturating_add(u64::from(kind.output_room()));
    rustix::fs::ftruncate(&memory, size)?;
    // Neither side can change the size, so no read here can come up short.
    rustix::fs::fcntl_add_seals(
        &memory,
        SealFlags::SHRINK | SealFlags::GROW | SealFlags::SEAL,
    )?;
    let buffer = File::from(memory);
    let for_child = buffer.try_clone()?;
    Ok((ours, buffer, Stdio::from(theirs), Stdio::from(for_child)))
}

type StartJob = (Command, mpsc::Sender<io::Result<Child>>);

/// Start `command` from a thread that lives as long as Photon.
///
/// The child asks the kernel to kill it with its parent, and the kernel takes the *thread*
/// that started it for the parent. A call's own threads come and go.
fn start(command: Command) -> Result<Child, SpawnError> {
    static STARTER: OnceLock<Mutex<mpsc::Sender<StartJob>>> = OnceLock::new();
    let starter = STARTER.get_or_init(|| {
        let (jobs, queue) = mpsc::channel::<StartJob>();
        let thread = std::thread::Builder::new()
            .name("decoder-starter".into())
            .spawn(move || {
                for (mut command, answer) in queue {
                    // Nobody waiting any more means nobody to run the child for: dropping
                    // its socket with the command ends it.
                    let _ = answer.send(command.spawn());
                }
            });
        if let Err(error) = thread {
            tracing::error!(%error, "no thread to start decoder children from");
        }
        Mutex::new(jobs)
    });
    let (answer, child) = mpsc::channel();
    starter
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .send((command, answer))
        .map_err(|_| SpawnError::NoStarter)?;
    child
        .recv()
        .map_err(|_| SpawnError::NoStarter)?
        .map_err(SpawnError::Start)
}

/// The line to one child.
struct LinuxLink {
    /// `None` once it has ended.
    child: Option<Child>,
    socket: OwnedFd,
    buffer: File,
    kind: MediaKind,
    /// The child has closed its end.
    closed: bool,
    /// Descriptors that came with the last message.
    attached: Vec<OwnedFd>,
}

impl LinuxLink {
    /// Wait until the socket has something to read, or `deadline`.
    fn wait_readable(&self, deadline: Instant) -> Result<(), LinkError> {
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let timeout = Timespec {
                tv_sec: i64::try_from(left.as_secs()).unwrap_or(i64::MAX),
                tv_nsec: left.subsec_nanos().into(),
            };
            let mut waiting = [PollFd::new(&self.socket, PollFlags::IN)];
            match rustix::event::poll(&mut waiting, Some(&timeout)) {
                Ok(0) => return Err(LinkError::TimedOut),
                Ok(_) => return Ok(()),
                Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(LinkError::Io(error.into())),
            }
        }
    }
}

/// A closed socket is the child's end, not a failure of the socket.
fn socket_error(error: rustix::io::Errno) -> LinkError {
    use rustix::io::Errno;
    match error {
        Errno::PIPE | Errno::CONNRESET => LinkError::Closed,
        // It has stopped reading. One request is out at a time, so this is no ordinary queue.
        Errno::AGAIN => LinkError::TimedOut,
        other => LinkError::Io(other.into()),
    }
}

impl DecoderLink for LinuxLink {
    fn send(&mut self, request: Request, packet: &[u8]) -> Result<(), LinkError> {
        self.buffer.write_all_at(packet, 0)?;
        rustix::net::send(
            &self.socket,
            &request.to_bytes(),
            SendFlags::NOSIGNAL | SendFlags::DONTWAIT,
        )
        .map_err(socket_error)?;
        Ok(())
    }

    fn receive(&mut self, patience: Duration) -> Result<Reply, LinkError> {
        let now = Instant::now();
        self.wait_readable(now.checked_add(patience).unwrap_or(now))?;
        let mut bytes = [0; REPLY_BYTES];
        // `TRUNC` makes the second length the message's own, so a longer one cannot pass for
        // a good one.
        let flags = RecvFlags::DONTWAIT | RecvFlags::TRUNC | RecvFlags::CMSG_CLOEXEC;
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(MAX_PLANES))];
        let mut attached = RecvAncillaryBuffer::new(&mut space);
        let sent = {
            let mut into = [IoSliceMut::new(&mut bytes)];
            rustix::net::recvmsg(&self.socket, &mut into, &mut attached, flags)
                .map_err(socket_error)?
                .bytes
        };
        // More than fit are closed by the kernel. What came with the last message goes too.
        self.attached = attached
            .drain()
            .filter_map(|message| match message {
                RecvAncillaryMessage::ScmRights(fds) => Some(fds),
                _ => None,
            })
            .flatten()
            .collect();
        if sent == 0 {
            self.closed = true;
            return Err(LinkError::Closed);
        }
        if sent != REPLY_BYTES {
            return Err(LinkError::Malformed(crate::wire::WireError::Length {
                got: sent,
                expected: REPLY_BYTES,
            }));
        }
        Ok(Reply::from_bytes(&bytes)?)
    }

    /// No child on Android has a graphics card to lend from.
    #[cfg(target_os = "android")]
    fn lent(&mut self, _: &LentPicture, _: &LeaseReturns) -> Result<DmaBufLease, LentError> {
        self.attached.clear();
        Err(LentError::NotABuffer)
    }

    #[cfg(target_os = "linux")]
    fn lent(
        &mut self,
        picture: &LentPicture,
        returns: &LeaseReturns,
    ) -> Result<DmaBufLease, LentError> {
        super::lent::take(picture, std::mem::take(&mut self.attached), returns)
    }

    fn output(&mut self, len: u32) -> Result<Vec<u8>, LinkError> {
        let len = usize::try_from(len).map_err(io::Error::other)?;
        let start = u64::from(self.kind.packet_room());
        // Into memory that was never zeroed: this runs for every picture. The vector may have
        // room for more than was asked, and then more is read; that is cut off below.
        let mut bytes = Vec::with_capacity(len);
        while bytes.len() < len {
            let at = u64::try_from(bytes.len())
                .ok()
                .and_then(|read| start.checked_add(read))
                .ok_or(io::ErrorKind::InvalidInput)
                .map_err(io::Error::from)?;
            match rustix::io::pread(&self.buffer, rustix::buffer::spare_capacity(&mut bytes), at) {
                Ok(0) => return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into()),
                Ok(_) | Err(rustix::io::Errno::INTR) => {}
                Err(error) => return Err(LinkError::Io(error.into())),
            }
        }
        bytes.truncate(len);
        Ok(bytes)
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
                (Some(libc::SIGSYS), _) => ChildEnd::ForbiddenCall,
                #[cfg(target_os = "linux")]
                (None, Some(super::trap::EXIT_CODE)) => ChildEnd::ForbiddenCall,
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

impl Drop for LinuxLink {
    fn drop(&mut self) {
        if self.child.is_some() {
            let _ = self.end();
        }
    }
}
