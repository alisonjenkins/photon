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

#[cfg(any(target_os = "android", target_os = "linux"))]
mod system {
    use std::fs::File;
    use std::io;
    use std::net::{TcpStream, UdpSocket};
    use std::os::fd::AsFd as _;
    use std::os::unix::net::UnixStream;
    use std::process::Command;

    use photon_decoder::linux::child::Channel;
    use photon_decoder::linux::confine::{confine as confine_calls, drop_inherited};
    use photon_decoder::wire::{LentPicture, LentPlane, MediaKind, Reply};

    pub fn channel(_: MediaKind, _: &[&str]) -> io::Result<Channel> {
        Channel::from_standard_streams()
    }

    pub fn confine(kind: MediaKind) -> bool {
        drop_inherited().is_ok() && confine_calls(kind).is_ok()
    }

    /// Before a hostile child greets.
    #[cfg_attr(
        target_os = "android",
        allow(unused_variables, reason = "only a card's child reports")
    )]
    pub fn prepare(how: &str, kind: MediaKind, channel: &Channel) -> io::Result<()> {
        if how == "forbidden-ioctl" {
            #[cfg(target_os = "linux")]
            channel.report_forbidden_calls()?;
            confine_calls(kind).map_err(io::Error::other)?;
        }
        Ok(())
    }

    /// What a hostile child can only do here.
    pub fn misbehave(how: &str, seq: u32, channel: &Channel) -> io::Result<()> {
        match how {
            // Any request that is not one to a card.
            "forbidden-ioctl" => rustix::termios::tcgetwinsize(io::stdin()).map(drop)?,
            // A lent picture that is no graphics buffer, that is not there, and that is in an
            // order the GPU would read more than the picture for.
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
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        }
        Ok(())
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

    /// A file, a folder and a program that are there for anyone to use.
    #[cfg(target_os = "linux")]
    const THERE: [&str; 3] = ["/etc/passwd", "/", "/bin/true"];
    #[cfg(target_os = "android")]
    const THERE: [&str; 3] = ["/system/etc/hosts", "/system", "/system/bin/true"];

    /// One thing a decoder has no business doing.
    pub fn attempt(what: &str) -> io::Result<()> {
        match what {
            "nothing" => Ok(()),
            "read-a-file" => File::open(THERE[0]).map(drop),
            "write-a-file" => {
                let path = std::env::temp_dir().join(format!("probe-{}", std::process::id()));
                File::create(&path)?;
                std::fs::remove_file(path)
            }
            "list-a-folder" => std::fs::read_dir(THERE[1]).map(drop),
            "udp-socket" => UdpSocket::bind("127.0.0.1:0").map(drop),
            // Refused by whoever is not listening, which already took a socket.
            "tcp-connect" => match TcpStream::connect("127.0.0.1:9") {
                Err(error) if error.kind() != io::ErrorKind::ConnectionRefused => Err(error),
                _ => Ok(()),
            },
            "unix-socket" => UnixStream::pair().map(drop),
            "run-a-program" => Command::new(THERE[2]).status().map(drop),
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
            // The same, as a decoder gone wrong would more likely ask: in pieces, each one
            // written to.
            "too-much-memory-in-pieces" => {
                let mut hoard: Vec<Vec<u8>> = Vec::new();
                // Half as much again as the largest budget, and not so much as to empty a phone.
                for _ in 0..24 * 1024 {
                    let mut piece = Vec::new();
                    let refused = piece
                        .try_reserve_exact(64 * 1024)
                        .and_then(|()| hoard.try_reserve(1));
                    if let Err(error) = refused {
                        // Saying why takes memory, which there is none of until this goes.
                        drop(hoard);
                        return Err(io::Error::other(error));
                    }
                    piece.resize(64 * 1024, 1);
                    hoard.push(piece);
                }
                Ok(())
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
}

#[cfg(any(target_os = "freebsd", target_os = "macos", target_os = "openbsd"))]
mod system {
    use std::fs::File;
    use std::io;
    use std::net::{TcpStream, UdpSocket};
    use std::os::unix::net::UnixStream;
    use std::process::Command;

    use photon_decoder::unix::child::Channel;
    use photon_decoder::unix::confine::{confine as confine_calls, drop_inherited};
    use photon_decoder::wire::MediaKind;

    pub fn channel(kind: MediaKind, _: &[&str]) -> io::Result<Channel> {
        Channel::from_standard_streams(kind)
    }

    pub fn confine(kind: MediaKind) -> bool {
        // Photon's number, which cannot be asked for later.
        calls::parent();
        drop_inherited().is_ok() && confine_calls(kind).is_ok()
    }

    #[allow(clippy::unnecessary_wraps, reason = "elsewhere it can fail")]
    pub const fn prepare(_: &str, _: MediaKind, _: &Channel) -> io::Result<()> {
        Ok(())
    }

    pub fn misbehave(_: &str, _: u32, _: &Channel) -> io::Result<()> {
        Err(io::ErrorKind::InvalidInput.into())
    }

    /// One thing a decoder has no business doing.
    pub fn attempt(what: &str) -> io::Result<()> {
        match what {
            "nothing" => Ok(()),
            "read-a-file" => File::open("/etc/passwd").map(drop),
            "write-a-file" => {
                let path = format!("/tmp/probe-{}", std::process::id());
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
            "run-a-program" => Command::new("/usr/bin/true").status().map(drop),
            "start-a-thread" => std::thread::Builder::new()
                .spawn(|| {})?
                .join()
                .map_err(|_| io::Error::other("the thread panicked")),
            #[cfg(not(target_os = "macos"))]
            "start-a-process" => calls::start_a_process(),
            "signal-photon" => calls::signal_parent(),
            "look-at-photon" => calls::look_at_parent(),
            #[cfg(target_os = "macos")]
            "find-a-service" => calls::find_a_service(),
            "executable-memory" => calls::executable_memory(),
            "make-memory-executable" => calls::make_executable(),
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
    mod calls {
        use std::io;
        use std::ptr;
        use std::sync::OnceLock;

        const PAGE: usize = 16 * 1024;

        /// Asked for by programs that make code as they run.
        #[cfg(target_os = "macos")]
        const FOR_CODE: libc::c_int = libc::MAP_JIT;
        #[cfg(not(target_os = "macos"))]
        const FOR_CODE: libc::c_int = 0;

        #[cfg(target_os = "macos")]
        unsafe extern "C" {
            static bootstrap_port: libc::c_uint;
            fn bootstrap_look_up(
                from: libc::c_uint,
                name: *const libc::c_char,
                service: *mut libc::c_uint,
            ) -> libc::c_int;
        }

        pub fn parent() -> i32 {
            static PARENT: OnceLock<i32> = OnceLock::new();
            *PARENT.get_or_init(|| std::os::unix::process::parent_id().cast_signed())
        }

        pub fn signal_parent() -> io::Result<()> {
            // SAFETY: takes numbers; signal 0 only asks whether another would be allowed.
            failed_if(unsafe { libc::kill(parent(), 0) } != 0)
        }

        /// A copy of this one, which ends at once.
        #[cfg(not(target_os = "macos"))]
        pub fn start_a_process() -> io::Result<()> {
            // The limit on processes does not hold for root, whom these tests may run as.
            #[cfg(target_os = "freebsd")]
            // SAFETY: takes a number, that of `nobody`. It fails for everybody but root.
            unsafe {
                libc::setuid(65534);
            }
            // SAFETY: the copy makes no call but the one that ends it.
            let copy = unsafe {
                let copy = libc::fork();
                if copy == 0 {
                    libc::_exit(0);
                }
                copy
            };
            failed_if(copy < 0)?;
            let mut status = 0;
            // SAFETY: the status outlives the call.
            failed_if(unsafe { libc::waitpid(copy, &raw mut status, 0) } != copy)
        }

        /// The path of its program.
        #[cfg(target_os = "freebsd")]
        pub fn look_at_parent() -> io::Result<()> {
            read_setting([
                libc::CTL_KERN,
                libc::KERN_PROC,
                libc::KERN_PROC_PATHNAME,
                parent(),
            ])
        }

        /// The arguments it was started with.
        #[cfg(target_os = "openbsd")]
        pub fn look_at_parent() -> io::Result<()> {
            read_setting([
                libc::CTL_KERN,
                libc::KERN_PROC_ARGS,
                parent(),
                libc::KERN_PROC_ARGV,
            ])
        }

        #[cfg(not(target_os = "macos"))]
        fn read_setting(name: [libc::c_int; 4]) -> io::Result<()> {
            let mut value = vec![0_u8; 256 * 1024];
            let mut len = value.len();
            // SAFETY: the name has four parts, and the buffer is as large as it is said to be.
            let result = unsafe {
                libc::sysctl(
                    name.as_ptr(),
                    4,
                    value.as_mut_ptr().cast(),
                    &raw mut len,
                    ptr::null_mut(),
                    0,
                )
            };
            failed_if(result != 0)
        }

        /// The least that can be asked about another process.
        #[cfg(target_os = "macos")]
        pub fn look_at_parent() -> io::Result<()> {
            let mut path = [0_u8; 4096];
            // SAFETY: the buffer is as large as it is said to be.
            let len = unsafe { libc::proc_pidpath(parent(), path.as_mut_ptr().cast(), 4096) };
            failed_if(len <= 0)
        }

        #[cfg(target_os = "macos")]
        /// The clipboard's, which every program of this user may use.
        pub fn find_a_service() -> io::Result<()> {
            let mut service = 0;
            // SAFETY: the name is a constant; the system sets the port once, at the start.
            let result = unsafe {
                let name = c"com.apple.pasteboard.1".as_ptr();
                bootstrap_look_up(bootstrap_port, name, &raw mut service)
            };
            if result == 0 {
                Ok(())
            } else {
                Err(io::ErrorKind::PermissionDenied.into())
            }
        }

        /// As a browser's script engine does it.
        pub fn executable_memory() -> io::Result<()> {
            let access = if cfg!(target_os = "macos") {
                libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC
            } else {
                libc::PROT_READ | libc::PROT_EXEC
            };
            map(access, FOR_CODE).map(drop)
        }

        pub fn make_executable() -> io::Result<()> {
            let page = map(libc::PROT_READ | libc::PROT_WRITE, 0)?;
            // SAFETY: the page was made for this and nothing else knows of it.
            let result = unsafe { libc::mprotect(page, PAGE, libc::PROT_READ | libc::PROT_EXEC) };
            failed_if(result != 0)
        }

        fn map(protection: libc::c_int, how: libc::c_int) -> io::Result<*mut libc::c_void> {
            let private = libc::MAP_PRIVATE | libc::MAP_ANON | how;
            // SAFETY: a new mapping at an address the system picks.
            let page = unsafe { libc::mmap(ptr::null_mut(), PAGE, protection, private, -1, 0) };
            failed_if(page == libc::MAP_FAILED)?;
            Ok(page)
        }

        /// The error of the call that has just returned.
        fn failed_if(failed: bool) -> io::Result<()> {
            if failed {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
mod system {
    use std::ffi::OsString;
    use std::fs::File;
    use std::io;
    use std::net::{TcpStream, UdpSocket};
    use std::path::Path;
    use std::process::Command;

    use photon_decoder::windows::child::Channel;
    use photon_decoder::windows::confine;
    use photon_decoder::wire::MediaKind;

    pub fn channel(kind: MediaKind, handles: &[&str]) -> io::Result<Channel> {
        Channel::from_arguments(kind, handles.iter().map(OsString::from))
    }

    /// Photon confined this process before it started. This only gives up the rest.
    pub fn confine(kind: MediaKind) -> bool {
        confine::confine(kind).is_ok()
    }

    #[allow(clippy::unnecessary_wraps, reason = "elsewhere it can fail")]
    pub const fn prepare(_: &str, _: MediaKind, _: &Channel) -> io::Result<()> {
        Ok(())
    }

    pub fn misbehave(_: &str, _: u32, _: &Channel) -> io::Result<()> {
        Err(io::ErrorKind::InvalidInput.into())
    }

    /// One thing a decoder has no business doing.
    pub fn attempt(what: &str) -> io::Result<()> {
        if let Some(process) = what.strip_prefix("open-process:") {
            return calls::open_process(process.parse().map_err(io::Error::other)?);
        }
        if let Some(folder) = what.strip_prefix("write-in:") {
            return write_in(folder);
        }
        match what {
            "nothing" => Ok(()),
            "read-a-file" => File::open(std::env::current_exe()?).map(drop),
            // Every user may write to this one.
            "write-a-file" => write_in(r"C:\Users\Public"),
            "list-a-folder" => std::fs::read_dir(r"C:\Users").map(drop),
            "udp-socket" => with_sockets(|| UdpSocket::bind("127.0.0.1:0").map(drop)),
            // Refused by whoever is not listening, which already took a socket.
            "tcp-connect" => with_sockets(|| match TcpStream::connect("127.0.0.1:9") {
                Err(error) if error.kind() != io::ErrorKind::ConnectionRefused => Err(error),
                _ => Ok(()),
            }),
            "run-a-program" => Command::new(r"C:\Windows\System32\whoami.exe")
                .output()
                .map(drop),
            "too-much-memory" => {
                let mut hoard: Vec<u8> = Vec::new();
                hoard
                    .try_reserve_exact(2 * 1024 * 1024 * 1024)
                    .map_err(io::Error::other)
            }
            "read-settings" => calls::read_settings(),
            "open-the-clipboard" => calls::open_the_clipboard(),
            "executable-memory" => calls::executable_memory(),
            "make-memory-executable" => calls::make_executable(),
            _ => Err(io::ErrorKind::InvalidInput.into()),
        }
    }

    /// The standard library panics when the system's socket library will not start, which it
    /// does not in a confined child.
    fn with_sockets(attempt: fn() -> io::Result<()>) -> io::Result<()> {
        std::panic::catch_unwind(attempt)
            .unwrap_or_else(|_| Err(io::ErrorKind::NetworkUnreachable.into()))
    }

    fn write_in(folder: &str) -> io::Result<()> {
        let path = Path::new(folder).join(format!("probe-{}", std::process::id()));
        File::create(&path)?;
        std::fs::remove_file(path)
    }

    #[allow(unsafe_code, reason = "the calls being tried have no safe form")]
    mod calls {
        use std::io;
        use std::ptr;

        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        use windows_sys::Win32::System::Memory::{
            MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READ, PAGE_PROTECTION_FLAGS, PAGE_READWRITE,
            VirtualAlloc, VirtualProtect,
        };
        use windows_sys::Win32::System::Registry::{
            HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };
        use windows_sys::core::BOOL;
        use windows_sys::{s, w};

        const PAGE: usize = 4096;

        pub fn read_settings() -> io::Result<()> {
            let mut key = ptr::null_mut();
            // SAFETY: the name is a constant; the key is closed once.
            unsafe {
                let name = w!("Software");
                match RegOpenKeyExW(HKEY_CURRENT_USER, name, 0, KEY_READ, &raw mut key) {
                    0 => RegCloseKey(key),
                    error => return Err(io::Error::from_raw_os_error(error.cast_signed())),
                };
            }
            Ok(())
        }

        /// The least that can be asked of another process.
        pub fn open_process(id: u32) -> io::Result<()> {
            // SAFETY: takes numbers; the handle is closed once.
            unsafe {
                let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, id);
                failed_if(process.is_null())?;
                CloseHandle(process);
            }
            Ok(())
        }

        /// Looked up only here: a program that names the library cannot be started confined.
        pub fn open_the_clipboard() -> io::Result<()> {
            type OpenClipboard = unsafe extern "system" fn(*mut core::ffi::c_void) -> BOOL;
            // SAFETY: the function's type is the one it is documented with, and it may be
            // called without a window.
            unsafe {
                let library = LoadLibraryW(w!("user32.dll"));
                failed_if(library.is_null())?;
                let open = GetProcAddress(library, s!("OpenClipboard"))
                    .ok_or_else(io::Error::last_os_error)?;
                let open: OpenClipboard = std::mem::transmute(open);
                failed_if(open(ptr::null_mut()) == 0)
            }
        }

        pub fn executable_memory() -> io::Result<()> {
            allocate(PAGE_EXECUTE_READ).map(drop)
        }

        pub fn make_executable() -> io::Result<()> {
            let page = allocate(PAGE_READWRITE)?;
            let mut before = 0;
            // SAFETY: the page was made for this and nothing else knows of it.
            let changed = unsafe { VirtualProtect(page, PAGE, PAGE_EXECUTE_READ, &raw mut before) };
            failed_if(changed == 0)
        }

        fn allocate(protection: PAGE_PROTECTION_FLAGS) -> io::Result<*mut core::ffi::c_void> {
            // SAFETY: a new page at an address the system picks.
            let page =
                unsafe { VirtualAlloc(ptr::null(), PAGE, MEM_COMMIT | MEM_RESERVE, protection) };
            failed_if(page.is_null())?;
            Ok(page)
        }

        /// The error of the call that has just returned.
        fn failed_if(failed: bool) -> io::Result<()> {
            if failed {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }
}

#[cfg(not(any(
    target_os = "android",
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
)))]
mod probe {
    pub fn run(_: &[String]) -> std::process::ExitCode {
        super::outcome(&Err(std::io::ErrorKind::Unsupported.into()))
    }
}

/// What does not depend on the system.
#[cfg(any(
    target_os = "android",
    target_os = "freebsd",
    target_os = "linux",
    target_os = "macos",
    target_os = "openbsd",
    windows
))]
mod probe {
    use std::io;
    use std::process::ExitCode;
    use std::time::Duration;

    use photon_decoder::wire::{Layers, MediaKind, REPLY_BYTES, Reply, Request};

    use super::{outcome, system};

    pub fn run(arguments: &[String]) -> ExitCode {
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["--try", what, "free"] => outcome(&system::attempt(what)),
            ["--try", what, kind, ..] => {
                let Some(kind) = MediaKind::from_argument(kind) else {
                    return ExitCode::from(11);
                };
                if !system::confine(kind) {
                    return ExitCode::from(12);
                }
                outcome(&system::attempt(what))
            }
            ["--hostile", how, kind, handles @ ..] => MediaKind::from_argument(kind).map_or_else(
                || ExitCode::from(11),
                |kind| outcome(&hostile(how, kind, handles)),
            ),
            _ => ExitCode::from(11),
        }
    }

    /// A child that greets like a real one and then does something else. Not confined: the
    /// parent has to stand up to it either way. (On Windows it is, by the parent.)
    fn hostile(how: &str, kind: MediaKind, handles: &[&str]) -> io::Result<()> {
        let channel = system::channel(kind, handles)?;
        let layers = Layers::SYSCALLS
            .with(Layers::LIMITS)
            .with(Layers::FILES)
            .with(Layers::NETWORK);
        system::prepare(how, kind, &channel)?;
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
                "ready-again" => channel.reply(Reply::Ready { layers })?,
                _ => system::misbehave(how, seq, &channel)?,
            }
        }
        Ok(())
    }
}
