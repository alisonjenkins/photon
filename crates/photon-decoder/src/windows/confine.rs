//! What the child finds itself confined by, and the little it can still give up itself.
//!
//! Photon starts the child already confined (see `start.rs`). The child looks before it reads
//! a packet, so that a setting this system ignored is found out and not assumed.

use std::io;
use std::os::windows::io::{FromRawHandle as _, OwnedHandle};

use thiserror::Error;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows::Win32::Security::{
    GetTokenInformation, PSID, SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_ADJUST_DEFAULT,
    TOKEN_INFORMATION_CLASS, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TokenCapabilities,
    TokenIntegrityLevel, TokenIsAppContainer,
};
use windows::Win32::System::Diagnostics::Debug::{
    SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SetErrorMode,
};
use windows::Win32::System::JobObjects::{
    JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    QueryInformationJobObject,
};
use windows::Win32::System::SystemServices::SE_GROUP_INTEGRITY;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetProcessMitigationPolicy, OpenProcessToken, PROCESS_MITIGATION_POLICY,
    ProcessChildProcessPolicy, ProcessDynamicCodePolicy, ProcessSignaturePolicy,
    ProcessSystemCallDisablePolicy,
};
use windows::core::w;

use super::{raw, system_error};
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
    fn at(step: SetupStep) -> impl Fn(windows::core::Error) -> Self {
        move |source| Self {
            step,
            source: system_error(&source),
        }
    }
}

/// Give up what is left, and say what confines this process.
///
/// # Errors
///
/// [`ConfineError`] naming the step.
pub fn confine(kind: MediaKind) -> Result<Layers, ConfineError> {
    #[allow(unsafe_code, reason = "has no safe wrapper")]
    // SAFETY: takes two flags. No window when it crashes, and no report with someone's
    // picture in it.
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
    }
    let token = token().map_err(ConfineError::at(SetupStep::Privileges))?;
    distrust(&token).map_err(ConfineError::at(SetupStep::Privileges))?;

    let mut layers = Layers::default();
    // Every object is closed to an AppContainer that does not name it or its capabilities,
    // which goes for files and for the network alike.
    if first_word(&token, TokenIsAppContainer) == Some(1)
        && first_word(&token, TokenCapabilities) == Some(0)
    {
        layers = layers.with(Layers::FILES).with(Layers::NETWORK);
    }
    let policies = [
        ProcessSystemCallDisablePolicy,
        ProcessDynamicCodePolicy,
        ProcessSignaturePolicy,
        ProcessChildProcessPolicy,
    ];
    if policies.into_iter().all(is_on) {
        layers = layers.with(Layers::SYSCALLS);
    }
    let limits = limits().map_err(ConfineError::at(SetupStep::Limits))?;
    let needed = JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
    let basic = limits.BasicLimitInformation;
    if basic.LimitFlags.contains(needed)
        && basic.ActiveProcessLimit == 1
        && u64::try_from(limits.ProcessMemoryLimit).is_ok_and(|limit| limit <= memory_limit(kind))
    {
        layers = layers.with(Layers::LIMITS);
    }
    Ok(layers)
}

/// Memory of its own that a child may have, its code and stack included.
pub(super) const fn memory_limit(kind: MediaKind) -> u64 {
    const TO_START: u64 = 64 * 1024 * 1024;
    kind.memory_budget().saturating_add(TO_START)
}

fn token() -> windows::core::Result<OwnedHandle> {
    let mut token = HANDLE::default();
    #[allow(unsafe_code, reason = "tokens have no safe wrapper")]
    // SAFETY: the handle is new and nobody else's.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_ADJUST_DEFAULT,
            &raw mut token,
        )?;
        Ok(OwnedHandle::from_raw_handle(token.0))
    }
}

/// Take the lowest level of trust there is. Nothing can be written that does not ask for less.
fn distrust(token: &OwnedHandle) -> windows::core::Result<()> {
    let mut untrusted = PSID::default();
    #[allow(unsafe_code, reason = "tokens have no safe wrapper")]
    // SAFETY: the string is a constant; the label and the SID in it outlive the call. The SID
    // is never freed, which the few bytes of one call are not worth another call for.
    unsafe {
        ConvertStringSidToSidW(w!("S-1-16-0"), &raw mut untrusted)?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: untrusted,
                Attributes: SE_GROUP_INTEGRITY.cast_unsigned(),
            },
        };
        SetTokenInformation(
            raw(token),
            TokenIntegrityLevel,
            (&raw const label).cast(),
            u32::try_from(size_of_val(&label)).unwrap_or_default(),
        )
    }
}

/// The first 32 bits of what the token says about `class`: a yes or no, or a count.
fn first_word(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> Option<u32> {
    // Room for a list that has members, none of which is looked at.
    let mut words = [0_u64; 512];
    let mut len = 0;
    #[allow(unsafe_code, reason = "tokens have no safe wrapper")]
    // SAFETY: `words` is as large as it is said to be, and aligned for any of the structures.
    let result = unsafe {
        GetTokenInformation(
            raw(token),
            class,
            Some(words.as_mut_ptr().cast()),
            u32::try_from(size_of_val(&words)).unwrap_or_default(),
            &raw mut len,
        )
    };
    let [a, b, c, d, ..] = words.first()?.to_le_bytes();
    (result.is_ok() && len >= 4).then(|| u32::from_le_bytes([a, b, c, d]))
}

/// The policies asked about are each a word whose lowest bit says that it is in force.
fn is_on(policy: PROCESS_MITIGATION_POLICY) -> bool {
    let mut flags = 0_u32;
    #[allow(unsafe_code, reason = "has no safe wrapper")]
    // SAFETY: each of these policies is a structure of one 32-bit word.
    let result = unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            policy,
            (&raw mut flags).cast(),
            size_of_val(&flags),
        )
    };
    result.is_ok() && flags & 1 == 1
}

/// Of the job this process is in. Fails when it is in none.
fn limits() -> windows::core::Result<JOBOBJECT_EXTENDED_LIMIT_INFORMATION> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    #[allow(unsafe_code, reason = "jobs have no safe wrapper")]
    // SAFETY: the structure is the one this class fills in, and as large as it is said to be.
    unsafe {
        QueryInformationJobObject(
            None,
            JobObjectExtendedLimitInformation,
            (&raw mut limits).cast(),
            u32::try_from(size_of_val(&limits)).unwrap_or_default(),
            None,
        )?;
    }
    Ok(limits)
}
