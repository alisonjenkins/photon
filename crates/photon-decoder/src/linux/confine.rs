//! Gives up everything a decoder does not need.

use std::collections::BTreeMap;
use std::io;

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
    fn library<E: std::error::Error + Send + Sync + 'static>(step: SetupStep) -> impl Fn(E) -> Self {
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
pub fn confine(kind: MediaKind) -> Result<Layers, ConfineError> {
    // Landlock and seccomp bind the calling thread; another thread would stay free.
    let process = ProcessFacts::read().map_err(ConfineError::at(SetupStep::SingleThread))?;
    if process.threads != 1 {
        return Err(ConfineError {
            step: SetupStep::SingleThread,
            source: io::Error::other(format!("{} threads are running", process.threads)),
        });
    }
    let landlock = deny_files_and_network()?;
    limit_resources(kind, &process)?;
    let filters = [refused_calls(), allowed_calls()];
    for filter in filters {
        let filter = filter.map_err(ConfineError::library(SetupStep::Syscalls))?;
        seccompiler::apply_filter(&filter).map_err(ConfineError::library(SetupStep::Syscalls))?;
    }
    Ok(landlock.with(Layers::LIMITS).with(Layers::SYSCALLS))
}

/// What `/proc` says about this process, read while it can still be opened.
struct ProcessFacts {
    threads: u64,
    address_space: u64,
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
        })
    }
}

/// Handle every access right Landlock knows and grant none.
///
/// A kernel without Landlock, or with an older one, is reported in the layers rather than
/// refused: seccomp already denies the calls that open files and sockets.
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

fn limit_resources(kind: MediaKind, process: &ProcessFacts) -> Result<(), ConfineError> {
    let limits = [
        // On top of what is mapped now: the executable and its libraries count too.
        (
            Resource::As,
            process.address_space.saturating_add(kind.memory_budget()),
        ),
        (Resource::Nofile, 0),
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
    Ok(())
}

/// Opening a file fails, rather than ending the process: libvpx asks glibc how many
/// processors there are, and glibc looks in `/sys` and copes when it cannot.
///
/// The kernel applies the strictest answer of all filters, so this one wins over the
/// allowance [`allowed_calls`] makes for it.
fn refused_calls() -> Result<BpfProgram, seccompiler::BackendError> {
    let refused = libc::EACCES.unsigned_abs();
    SeccompFilter::new(
        BTreeMap::from([(libc::SYS_openat, Vec::new())]),
        SeccompAction::Allow,
        SeccompAction::Errno(refused),
        TargetArch::try_from(std::env::consts::ARCH)?,
    )?
    .try_into()
}

/// The system calls decoding makes. Any other ends the process.
fn allowed_calls() -> Result<BpfProgram, seccompiler::BackendError> {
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
        let not_executable = SeccompCondition::new(
            2,
            SeccompCmpArgLen::Dword,
            SeccompCmpOp::MaskedEq(exec),
            0,
        )?;
        rules.insert(call, vec![SeccompRule::new(vec![not_executable])?]);
    }
    // `abort` signals its own thread. Nobody else's.
    let own = u64::from(std::process::id());
    let to_itself = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, own)?;
    rules.insert(libc::SYS_tgkill, vec![SeccompRule::new(vec![to_itself])?]);

    SeccompFilter::new(
        rules,
        SeccompAction::KillProcess,
        SeccompAction::Allow,
        TargetArch::try_from(std::env::consts::ARCH)?,
    )?
    .try_into()
}
