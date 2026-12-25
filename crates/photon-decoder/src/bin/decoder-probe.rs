//! Test children for `tests/sandbox.rs`: the real decoder child, one that misbehaves, and one
//! that tries what the sandbox must stop. Not shipped.

use std::io;
use std::process::ExitCode;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1).peekable();
    if arguments
        .peek()
        .is_some_and(|first| first == photon_decoder::DECODER_ARGUMENT)
    {
        return photon_decoder::run_as_decoder_child(arguments)
            .unwrap_or_else(|| ExitCode::from(2));
    }
    let arguments: Vec<String> = arguments.filter_map(|a| a.into_string().ok()).collect();
    probe::run(&arguments)
}

/// Shared by the probes: it worked, the system said no, or the probe itself is broken.
fn outcome(result: &io::Result<()>) -> ExitCode {
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::from(10),
    }
}

#[cfg(not(target_os = "linux"))]
mod probe {
    pub fn run(_: &[String]) -> std::process::ExitCode {
        super::outcome(&Err(std::io::ErrorKind::Unsupported.into()))
    }
}

#[cfg(target_os = "linux")]
mod probe {
    use std::fs::File;
    use std::io;
    use std::net::{TcpStream, UdpSocket};
    use std::os::fd::AsFd as _;
    use std::os::unix::net::UnixStream;
    use std::process::{Command, ExitCode};
    use std::time::Duration;

    use photon_decoder::linux::child::Channel;
    use photon_decoder::linux::confine::{confine, drop_inherited};
    use photon_decoder::wire::{
        Layers, LentPicture, LentPlane, MediaKind, REPLY_BYTES, Reply, Request,
    };

    use super::outcome;

    pub fn run(arguments: &[String]) -> ExitCode {
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["--try", what, "free"] => outcome(&attempt(what)),
            ["--try", what, kind] => {
                let Some(kind) = MediaKind::from_argument(kind) else {
                    return ExitCode::from(11);
                };
                if drop_inherited().is_err() || confine(kind).is_err() {
                    return ExitCode::from(12);
                }
                outcome(&attempt(what))
            }
            ["--hostile", how, kind] => MediaKind::from_argument(kind)
                .map_or_else(|| ExitCode::from(11), |kind| outcome(&hostile(how, kind))),
            _ => ExitCode::from(11),
        }
    }

    /// One thing a decoder has no business doing.
    fn attempt(what: &str) -> io::Result<()> {
        match what {
            "nothing" => Ok(()),
            "read-a-file" => File::open("/etc/passwd").map(drop),
            "write-a-file" => {
                let path = std::env::temp_dir().join(format!("probe-{}", std::process::id()));
                File::create(&path)?;
                std::fs::remove_file(path)
            }
            "list-a-folder" => std::fs::read_dir("/").map(drop),
            "udp-socket" => UdpSocket::bind("127.0.0.1:0").map(drop),
            // Refused by whoever is not listening, which already took a socket.
            "tcp-connect" => match TcpStream::connect("127.0.0.1:9") {
                Err(error) if error.kind() != io::ErrorKind::ConnectionRefused => Err(error),
                _ => Ok(()),
            },
            "unix-socket" => UnixStream::pair().map(drop),
            "run-a-program" => Command::new("/bin/true").status().map(drop),
            "start-a-thread" => std::thread::Builder::new()
                .spawn(|| {})?
                .join()
                .map_err(|_| io::Error::other("the thread panicked")),
            "signal-photon" => {
                let parent = rustix::process::getppid().ok_or(io::ErrorKind::NotFound)?;
                Ok(rustix::process::test_kill_process(parent)?)
            }
            "slow-a-thread" => unsafe_calls::slow_a_thread(),
            "move-a-thread" => {
                let anywhere = rustix::thread::sched_getaffinity(None)?;
                Ok(rustix::thread::sched_setaffinity(None, &anywhere)?)
            }
            "more-privileges" => Ok(rustix::thread::set_no_new_privs(true)?),
            "executable-memory" => unsafe_calls::executable_memory(),
            "make-memory-executable" => unsafe_calls::make_executable(),
            "trace" => unsafe_calls::trace(),
            "too-much-memory" => {
                let mut hoard: Vec<u8> = Vec::new();
                hoard
                    .try_reserve_exact(2 * 1024 * 1024 * 1024)
                    .map_err(io::Error::other)
            }
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    #[allow(unsafe_code, reason = "the calls being tried have no safe form")]
    mod unsafe_calls {
        use std::io;
        use std::ptr;

        use rustix::mm::{MapFlags, MprotectFlags, ProtFlags};

        const PAGE: usize = 4096;

        pub fn executable_memory() -> io::Result<()> {
            let prot = ProtFlags::READ | ProtFlags::EXEC;
            // SAFETY: a new private mapping at an address the kernel picks; never used.
            unsafe { rustix::mm::mmap_anonymous(ptr::null_mut(), PAGE, prot, MapFlags::PRIVATE) }?;
            Ok(())
        }

        pub fn make_executable() -> io::Result<()> {
            let prot = ProtFlags::READ | ProtFlags::WRITE;
            // SAFETY: a new private mapping at an address the kernel picks, whose protection
            // is then changed whole; nothing else knows of it.
            unsafe {
                let page =
                    rustix::mm::mmap_anonymous(ptr::null_mut(), PAGE, prot, MapFlags::PRIVATE)?;
                rustix::mm::mprotect(page, PAGE, MprotectFlags::READ | MprotectFlags::EXEC)?;
            }
            Ok(())
        }

        /// Its own, by the call that could name anyone's.
        pub fn slow_a_thread() -> io::Result<()> {
            // SAFETY: takes three numbers.
            let result = unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 1) };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }

        /// Asks to be traced rather than tracing Photon, which would stop the test.
        pub fn trace() -> io::Result<()> {
            // SAFETY: PTRACE_TRACEME ignores its other arguments.
            let result = unsafe { libc::ptrace(libc::PTRACE_TRACEME, 0, 0, 0) };
            if result == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        }
    }

    const fn lent(modifier: u64) -> LentPicture {
        LentPicture {
            width: 64,
            height: 64,
            modifier,
            planes: [plane_at(0), plane_at(4096)],
            generation: 1,
            surface: 1,
        }
    }

    const fn plane_at(offset: u32) -> LentPlane {
        LentPlane {
            object: 0,
            offset,
            pitch: 64,
        }
    }

    /// A child that greets like a real one and then does something else. Not confined: the
    /// parent has to stand up to it either way.
    fn hostile(how: &str, kind: MediaKind) -> io::Result<()> {
        let channel = Channel::from_standard_streams()?;
        let layers = Layers::SYSCALLS.with(Layers::LIMITS);
        if how == "forbidden-ioctl" {
            channel.report_forbidden_calls()?;
            confine(kind).map_err(io::Error::other)?;
        }
        match how {
            "silent-start" => std::thread::sleep(Duration::from_mins(1)),
            "no-greeting" => return channel.reply(Reply::Nothing { seq: 0 }),
            "unconfined" => {
                return channel.reply(Reply::Ready {
                    layers: Layers::LIMITS,
                });
            }
            "gone" => return Ok(()),
            _ => channel.reply(Reply::Ready { layers })?,
        }
        while let Some(request) = channel.next()? {
            let Request::Decode { seq, .. } = request else {
                continue;
            };
            let square = |side, stride| Reply::Picture {
                seq,
                width: side,
                height: side,
                y_stride: stride,
                uv_stride: stride,
            };
            match how {
                "exit" => return Ok(()),
                // Any request that is not one to a card.
                "forbidden-ioctl" => {
                    rustix::termios::tcgetwinsize(io::stdin())?;
                }
                "abort" => std::process::abort(),
                "stuck" => std::thread::sleep(Duration::from_mins(1)),
                "short-message" => channel.send(&[5])?,
                "long-message" => channel.send(&[5; REPLY_BYTES * 40])?,
                "garbage" => channel.send(&[0xAA; REPLY_BYTES])?,
                "wrong-question" => channel.reply(Reply::Nothing {
                    seq: seq.wrapping_add(1),
                })?,
                "huge-picture" => channel.reply(square(16_000, 16_000))?,
                "wrapping-picture" => channel.reply(square(16_384, u32::MAX))?,
                "narrow-rows" => channel.reply(square(64, 8))?,
                "too-many-samples" => channel.reply(Reply::Samples {
                    seq,
                    samples: u32::MAX - 1,
                })?,
                "not-a-number" => {
                    channel.write_output(kind, &f32::NAN.to_le_bytes().repeat(2))?;
                    channel.reply(Reply::Samples { seq, samples: 2 })?;
                }
                "flood" => loop {
                    channel.reply(Reply::Nothing { seq })?;
                },
                // A lent picture that is no graphics buffer, that is not there, and that is
                // in an order the GPU would read more than the picture for.
                "lends-a-file" => {
                    let file = File::open("/proc/self/exe")?;
                    channel.lend(seq, lent(0), &[file.as_fd()])?;
                }
                "lends-nothing" => channel.reply(Reply::Lent {
                    seq,
                    picture: lent(0),
                })?,
                "lends-compressed" => {
                    let file = File::open("/dev/null")?;
                    channel.lend(seq, lent(0x0200_0000_0000_2901), &[file.as_fd()])?;
                }
                "ready-again" => channel.reply(Reply::Ready { layers })?,
                _ => return Err(io::ErrorKind::InvalidInput.into()),
            }
        }
        Ok(())
    }
}
