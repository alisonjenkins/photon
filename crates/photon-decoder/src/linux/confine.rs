//! Gives up everything a decoder does not need.

use std::collections::BTreeMap;
use std::io;

#[cfg(target_os = "linux")]
use landlock::{
    ABI, Access as _, AccessFs, AccessNet, CompatLevel, Compatible as _, LandlockStatus, Ruleset,
    RulesetAttr as _, RulesetStatus, Scope,
};
use rustix::process::{DumpableBehavior, Resource, Rlimit, Signal};
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch,
};
use thiserror::Error;

use super::descriptors::close_inherited;
#[cfg(target_os = "android")]
use crate::decode::SoftwareDecoder;
#[cfg(target_os = "android")]
use crate::wire::TrackCodec;
use crate::wire::{Layers, MediaKind, SetupStep};

/// Why the child is not confined. It must exit without reading a packet.
#[derive(Debug, Error)]
#[error("{step:?} failed")]
pub struct ConfineError {
    pub step: SetupStep,
    #[source]
    pub source: io::Error,
}

impl ConfineError {
    fn at<E: Into<io::Error>>(step: SetupStep) -> impl Fn(E) -> Self {
        move |source| Self {
            step,
            source: source.into(),
        }
    }

    /// For a library whose error is not one of the system's.
    pub(super) fn library<E: std::error::Error + Send + Sync + 'static>(
        step: SetupStep,
    ) -> impl Fn(E) -> Self {
        move |source| Self {
            step,
            source: io::Error::other(source),
        }
    }
}

/// First step: keep only standard input, output and error, and die with Photon.
///
/// # Errors
///
/// [`ConfineError`] naming the step.
pub fn drop_inherited() -> Result<(), ConfineError> {
    close_inherited().map_err(ConfineError::at(SetupStep::Descriptors))?;
    let privileges = ConfineError::at(SetupStep::Privileges);
    // A decoder stuck in a loop would not notice that the socket closed.
    rustix::process::set_parent_process_death_signal(Some(Signal::KILL)).map_err(&privileges)?;
    // No core dump of anyone's picture, and no other process of this user may look inside.
    rustix::process::set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(&privileges)?;
    rustix::thread::set_no_new_privs(true).map_err(&privileges)
}

/// Last step: from here on this process can decode, answer, and nothing else.
///
/// Everything the child needs must be open already.
///
/// # Errors
///
/// [`ConfineError`] naming the step. Steps already taken are not undone.
#[cfg(target_os = "linux")]
pub fn confine(kind: MediaKind) -> Result<Layers, ConfineError> {
    // Landlock and seccomp bind the calling thread; another thread would stay free. A graphics
    // driver has threads of its own: they are in the first Landlock domain (see `card`), and
    // the system call list is put on them too.
    let process = ProcessFacts::read().map_err(ConfineError::at(SetupStep::SingleThread))?;
    if process.threads != 1 && kind != MediaKind::VideoOnCard {
        return Err(ConfineError {
            step: SetupStep::SingleThread,
            source: io::Error::other(format!("{} threads are running", process.threads)),
        });
    }
    let landlock = deny_files_and_network()?;
    limit_resources(kind, &process)?;
    filter_calls(kind)?;
    Ok(landlock.with(Layers::LIMITS).with(Layers::SYSCALLS))
}

/// As on Linux, without Landlock: an app may not make its calls, and trying ends the process.
/// The child keeps the app's user, so the system call list is what stands between a decoder
/// and the app's files.
///
/// # Errors
///
/// [`ConfineError`] naming the step. Steps already taken are not undone.
#[cfg(target_os = "android")]
pub fn confine(kind: MediaKind) -> Result<Layers, ConfineError> {
    if kind == MediaKind::VideoOnCard {
        return Err(ConfineError {
            step: SetupStep::Syscalls,
            source: io::ErrorKind::Unsupported.into(),
        });
    }
    warm_up(kind);
    default_crash_signals().map_err(ConfineError::at(SetupStep::Syscalls))?;
    let process = ProcessFacts::read().map_err(ConfineError::at(SetupStep::SingleThread))?;
    if process.threads != 1 {
        return Err(ConfineError {
            step: SetupStep::SingleThread,
            source: io::Error::other(format!("{} threads are running", process.threads)),
        });
    }
    limit_resources(kind, &process)?;
    filter_calls(kind)?;
    Ok(Layers::default()
        .with(Layers::LIMITS)
        .with(Layers::SYSCALLS))
}

/// The codec libraries ask the system once what the processor can do, which they cannot later.
/// None of them has seen a byte of anyone's.
#[cfg(target_os = "android")]
fn warm_up(kind: MediaKind) {
    let codecs: &[TrackCodec] = if kind.is_video() {
        &[TrackCodec::Vp8, TrackCodec::Vp9, TrackCodec::H264]
    } else {
        &[TrackCodec::Opus]
    };
    for codec in codecs {
        // One that does not start here will not later, and says so then.
        drop(SoftwareDecoder::new(*codec));
    }
}

/// Let a crash simply end the process. Android gives every program a handler that starts a
/// helper to write a report, which the system call list would stop: the crash would then be
/// reported as a forbidden call.
#[cfg(target_os = "android")]
#[allow(unsafe_code, reason = "setting a signal's action has no safe wrapper")]
fn default_crash_signals() -> io::Result<()> {
    for signal in [
        libc::SIGABRT,
        libc::SIGBUS,
        libc::SIGFPE,
        libc::SIGILL,
        libc::SIGSEGV,
        libc::SIGTRAP,
    ] {
        // SAFETY: the default action runs no code of this process, and no other thread exists
        // that could be relying on the old one.
        if unsafe { libc::signal(signal, libc::SIG_DFL) } == libc::SIG_ERR {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

fn filter_calls(kind: MediaKind) -> Result<(), ConfineError> {
    let filters = [refused_calls(kind), allowed_calls(kind)];
    for filter in filters {
        let filter = filter.map_err(ConfineError::library(SetupStep::Syscalls))?;
        seccompiler::apply_filter_all_threads(&filter)
            .map_err(ConfineError::library(SetupStep::Syscalls))?;
    }
    Ok(())
}

/// What `/proc` says about this process, read while it can still be opened.
struct ProcessFacts {
    threads: u64,
    address_space: u64,
    /// Memory it can write to that is its own.
    #[cfg(target_os = "android")]
    data: u64,
}

impl ProcessFacts {
    fn read() -> io::Result<Self> {
        let status = std::fs::read_to_string("/proc/self/status")?;
        let field = |name: &str| {
            status
                .lines()
                .find_map(|line| line.strip_prefix(name))
                .and_then(|value| value.split_whitespace().next())
                .ok_or_else(|| io::Error::other(format!("/proc/self/status has no {name}")))?
                .parse::<u64>()
                .map_err(io::Error::other)
        };
        Ok(Self {
            threads: field("Threads:")?,
            address_space: field("VmSize:")?.saturating_mul(1024),
            #[cfg(target_os = "android")]
            data: field("VmData:")?.saturating_mul(1024),
        })
    }
}

/// Handle every access right Landlock knows and grant none.
///
/// A kernel without Landlock, or with an older one, is reported in the layers rather than
/// refused: seccomp already denies the calls that open files and sockets.
#[cfg(target_os = "linux")]
fn deny_files_and_network() -> Result<Layers, ConfineError> {
    const NEWEST: ABI = ABI::V6;
    let failed = ConfineError::library(SetupStep::Landlock);
    let status = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(NEWEST))
        .and_then(|rules| rules.handle_access(AccessNet::from_all(NEWEST)))
        .and_then(|rules| rules.scope(Scope::from_all(NEWEST)))
        .and_then(Ruleset::create)
        .and_then(landlock::RulesetCreated::restrict_self)
        .map_err(failed)?;
    let mut layers = Layers::default();
    if status.ruleset == RulesetStatus::NotEnforced {
        return Ok(layers);
    }
    if let LandlockStatus::Available { effective_abi, .. } = status.landlock {
        layers = layers.with(Layers::FILES);
        if effective_abi >= ABI::V4 {
            layers = layers.with(Layers::NETWORK);
        }
    }
    Ok(layers)
}

/// One more than the highest descriptor that may be opened. The card's driver makes new ones
/// for the pictures it lends and for the card itself.
const fn descriptors(kind: MediaKind) -> u64 {
    match kind {
        MediaKind::Audio | MediaKind::Video => 0,
        MediaKind::VideoOnCard => 1024,
    }
}

fn limit_resources(kind: MediaKind, process: &ProcessFacts) -> Result<(), ConfineError> {
    let limits = [
        // On top of what is mapped now: the executable and its libraries count too.
        (
            Resource::As,
            process.address_space.saturating_add(kind.memory_budget()),
        ),
        (Resource::Nofile, descriptors(kind)),
        (Resource::Nproc, 0),
        (Resource::Core, 0),
    ];
    for (resource, limit) in limits {
        let limit = Rlimit {
            current: Some(limit),
            maximum: Some(limit),
        };
        rustix::process::setrlimit(resource, limit).map_err(ConfineError::at(SetupStep::Limits))?;
    }
    // Android's allocator sets aside far more address space at the start than it uses, and
    // can fill it without coming near the limit above. This one counts what is written to.
    #[cfg(target_os = "android")]
    {
        let limit = process.data.saturating_add(kind.memory_budget());
        let limit = Rlimit {
            current: Some(limit),
            maximum: Some(limit),
        };
        rustix::process::setrlimit(Resource::Data, limit)
            .map_err(ConfineError::at(SetupStep::Limits))?;
    }
    Ok(())
}

/// Opening a file fails, rather than ending the process: libvpx asks glibc how many
/// processors there are, and glibc looks in `/sys` and copes when it cannot.
///
/// The kernel applies the strictest answer of all filters, so this one wins over the
/// allowance [`allowed_calls`] makes for it.
///
/// A graphics driver also sets where and how eagerly its threads run, and carries on when it
/// cannot. A decoder needs neither, so both fail as well.
fn refused_calls(kind: MediaKind) -> Result<BpfProgram, seccompiler::BackendError> {
    let refused = libc::EACCES.unsigned_abs();
    let calls: &[libc::c_long] = match kind {
        MediaKind::Audio | MediaKind::Video => &[libc::SYS_openat],
        MediaKind::VideoOnCard => &[
            libc::SYS_openat,
            libc::SYS_sched_setaffinity,
            libc::SYS_setpriority,
        ],
    };
    #[cfg_attr(
        not(target_os = "android"),
        allow(unused_mut, reason = "Android adds one")
    )]
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        calls.iter().map(|&call| (call, Vec::new())).collect();
    // Bionic's allocator names its memory for the report of who uses how much. It does
    // without the name when refused.
    #[cfg(target_os = "android")]
    rules.insert(libc::SYS_prctl, vec![naming_memory()?]);
    // No socket is ever made: see `reaching_the_log`.
    #[cfg(target_os = "android")]
    rules.insert(libc::SYS_socket, vec![reaching_the_log()?]);
    SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(refused),
        TargetArch::try_from(std::env::consts::ARCH)?,
    )?
    .try_into()
}

/// `prctl(PR_SET_VMA, ...)` and no other `prctl`.
#[cfg(target_os = "android")]
fn naming_memory() -> Result<SeccompRule, seccompiler::BackendError> {
    let name = u64::from(libc::PR_SET_VMA.unsigned_abs());
    let naming = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, name)?;
    SeccompRule::new(vec![naming])
}

/// `socket(AF_UNIX, SOCK_DGRAM, ...)`: how bionic reaches the system's log, which it does to
/// say that an allocation failed. Refused like opening a file, it says nothing and carries on;
/// left to the list, running out of memory would look like a forbidden call.
#[cfg(target_os = "android")]
fn reaching_the_log() -> Result<SeccompRule, seccompiler::BackendError> {
    // The low bits say what sort of socket; the rest are flags.
    const SORT: u64 = 0xf;
    let family = u64::from(libc::AF_UNIX.unsigned_abs());
    let sort = u64::from(libc::SOCK_DGRAM.unsigned_abs());
    SeccompRule::new(vec![
        SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, family)?,
        SeccompCondition::new(1, SeccompCmpArgLen::Dword, SeccompCmpOp::MaskedEq(SORT), sort)?,
    ])
}

/// The system calls decoding makes. Any other ends the process.
fn allowed_calls(kind: MediaKind) -> Result<BpfProgram, seccompiler::BackendError> {
    /// Allowed whatever the arguments.
    const PLAIN: [libc::c_long; 25] = [
        // The socket and the shared buffer. `write` is for a panic's message, which goes
        // nowhere: standard error is /dev/null.
        libc::SYS_recvfrom,
        libc::SYS_sendto,
        libc::SYS_pread64,
        libc::SYS_pwrite64,
        libc::SYS_write,
        // Always refused; see `refused_calls`.
        libc::SYS_openat,
        // Memory.
        libc::SYS_brk,
        libc::SYS_madvise,
        libc::SYS_mremap,
        libc::SYS_munmap,
        // Locks, clocks and hash seeds.
        libc::SYS_clock_getres,
        libc::SYS_clock_gettime,
        libc::SYS_futex,
        libc::SYS_getrandom,
        libc::SYS_gettid,
        libc::SYS_getpid,
        libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity,
        // Ending, by returning or by a crash.
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_restart_syscall,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
    ];
    let mut rules: BTreeMap<i64, Vec<SeccompRule>> =
        PLAIN.into_iter().map(|call| (call, Vec::new())).collect();

    // New or changed memory must not be executable. Argument 2 is `prot` in both calls.
    let exec = u64::from(rustix::mm::ProtFlags::EXEC.bits());
    for call in [libc::SYS_mmap, libc::SYS_mprotect] {
        let not_executable =
            SeccompCondition::new(2, SeccompCmpArgLen::Dword, SeccompCmpOp::MaskedEq(exec), 0)?;
        rules.insert(call, vec![SeccompRule::new(vec![not_executable])?]);
    }
    // `abort` signals its own thread. Nobody else's.
    let own = u64::from(std::process::id());
    let to_itself = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, own)?;
    // Bionic's `abort`, which a failed allocation ends in, signals its own thread this way.
    #[cfg(target_os = "android")]
    rules.insert(
        libc::SYS_rt_tgsigqueueinfo,
        vec![SeccompRule::new(vec![to_itself.clone()])?],
    );
    rules.insert(libc::SYS_tgkill, vec![SeccompRule::new(vec![to_itself])?]);

    // How bionic writes what went wrong with an allocation. `write` in several pieces, which
    // reaches nothing `write` does not.
    #[cfg(target_os = "android")]
    rules.insert(libc::SYS_writev, Vec::new());
    // Asked while bionic reports the same. It answers only who this process already is.
    #[cfg(target_os = "android")]
    rules.insert(libc::SYS_getuid, Vec::new());
    // Always refused; see `refused_calls`.
    #[cfg(target_os = "android")]
    rules.insert(libc::SYS_prctl, vec![naming_memory()?]);
    #[cfg(target_os = "android")]
    rules.insert(libc::SYS_socket, vec![reaching_the_log()?]);

    let otherwise = match kind {
        MediaKind::Audio | MediaKind::Video => SeccompAction::KillProcess,
        // Never started; see `confine`.
        #[cfg(target_os = "android")]
        MediaKind::VideoOnCard => SeccompAction::KillProcess,
        #[cfg(target_os = "linux")]
        MediaKind::VideoOnCard => {
            rules.extend(driver_calls()?);
            // The call is not made either way; this way the child can say which it was.
            SeccompAction::Trap
        }
    };
    SeccompFilter::new(
        rules,
        otherwise,
        SeccompAction::Allow,
        TargetArch::try_from(std::env::consts::ARCH)?,
    )?
    .try_into()
}

/// What a graphics driver needs on top, once it is loaded, as `just vaapi-syscall-trace`
/// showed for Mesa's radeonsi.
#[cfg(target_os = "linux")]
fn driver_calls() -> Result<BTreeMap<i64, Vec<SeccompRule>>, seccompiler::BackendError> {
    /// Requests to the card (`d`) and to a buffer it shares (`b`), as `type << 8 | number`.
    /// The size and direction in the other half vary with the version of the driver, and the
    /// kernel goes by the number alone.
    const REQUESTS: [u64; 18] = [
        0x6400, // VERSION
        0x6409, // GEM_CLOSE
        0x640c, // GET_CAP
        0x642d, // PRIME_HANDLE_TO_FD
        0x6440, // AMDGPU_GEM_CREATE
        0x6441, // AMDGPU_GEM_MMAP
        0x6442, // AMDGPU_CTX
        0x6443, // AMDGPU_BO_LIST
        0x6444, // AMDGPU_CS
        0x6445, // AMDGPU_INFO
        0x6446, // AMDGPU_GEM_METADATA
        0x6447, // AMDGPU_GEM_WAIT_IDLE
        0x6448, // AMDGPU_GEM_VA
        0x6449, // AMDGPU_WAIT_CS
        0x64bf, // SYNCOBJ_CREATE
        0x64c0, // SYNCOBJ_DESTROY
        0x64c3, // SYNCOBJ_WAIT
        0x6201, // DMA_BUF_SET_NAME
    ];
    /// Whether two descriptors are the same file, since Linux 6.10.
    const F_DUPFD_QUERY: u64 = 1027;

    let argument = |index: u8, compare: SeccompCmpOp, value: u64| {
        SeccompCondition::new(index, SeccompCmpArgLen::Dword, compare, value)
            .and_then(|condition| SeccompRule::new(vec![condition]))
    };
    let requests = REQUESTS
        .into_iter()
        .map(|request| argument(1, SeccompCmpOp::MaskedEq(0xffff), request));
    // `F_GETFD` only reads a flag. A debug build of Rust's library asks for it before it closes
    // a descriptor.
    let descriptor = [
        u64::from(libc::F_DUPFD_CLOEXEC.unsigned_abs()),
        u64::from(libc::F_GETFD.unsigned_abs()),
        F_DUPFD_QUERY,
    ]
    .into_iter()
    .map(|command| argument(1, SeccompCmpOp::Eq, command));
    let name = u64::from(libc::PR_SET_NAME.unsigned_abs());
    Ok(BTreeMap::from([
        (libc::SYS_ioctl, requests.collect::<Result<_, _>>()?),
        (libc::SYS_fcntl, descriptor.collect::<Result<_, _>>()?),
        (libc::SYS_close, Vec::new()),
        // Its threads were just started, and set themselves up on their own time.
        (libc::SYS_prctl, vec![argument(0, SeccompCmpOp::Eq, name)?]),
        (libc::SYS_rseq, Vec::new()),
        // Lent pictures are descriptors, and only this call carries them. The socket is
        // connected to Photon and there is no other.
        (libc::SYS_sendmsg, Vec::new()),
        (libc::SYS_set_robust_list, Vec::new()),
        // Always refused; see `refused_calls`.
        (libc::SYS_sched_setaffinity, Vec::new()),
        (libc::SYS_setpriority, Vec::new()),
    ]))
}
