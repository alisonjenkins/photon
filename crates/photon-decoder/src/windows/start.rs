//! Starting a program that is confined from its first instruction.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::mem::size_of_val;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use windows::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName;
use windows::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
use windows::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTUPINFOEXW,
    UpdateProcThreadAttribute,
};
use windows::Win32::System::WindowsProgramming::{
    PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT, PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
};
use windows::core::{HSTRING, PCWSTR, PWSTR};

use super::confine::memory_limit;
use super::{raw, system_error};
use crate::wire::MediaKind;

/// `PROCESS_CREATION_MITIGATION_POLICY_*_ALWAYS_ON` of `winbase.h`, each of which is a pair of
/// bits. The `windows` crate has only the first three.
const MITIGATIONS: u64 = {
    // No executing data, and no overwriting how exceptions are handled.
    let data = 0b101;
    let force_relocate = 1 << 8;
    let heap_terminate = 1 << 12;
    let bottom_up_aslr = 1 << 16;
    let high_entropy_aslr = 1 << 20;
    let strict_handles = 1 << 24;
    // The whole of the windowing and drawing part of the system.
    let no_win32k = 1 << 28;
    let no_extension_points = 1 << 32;
    let no_dynamic_code = 1 << 36;
    let only_microsoft_libraries = 1 << 44;
    let no_fonts = 1 << 48;
    let no_remote_images = 1 << 52;
    let no_low_label_images = 1 << 56;
    let prefer_system32 = 1 << 60;
    data | force_relocate
        | heap_terminate
        | bottom_up_aslr
        | high_entropy_aslr
        | strict_handles
        | no_win32k
        | no_extension_points
        | no_dynamic_code
        | only_microsoft_libraries
        | no_fonts
        | no_remote_images
        | no_low_label_images
        | prefer_system32
};

/// The exit code of a child that Photon ended.
const KILLED: u32 = 1;

/// A process, and the job that ends it when the last handle to the job is gone.
pub struct Confined {
    pub process: OwnedHandle,
    job: OwnedHandle,
}

/// Start `program arguments... <kind> <handles...>` with nothing but `handles`.
pub fn start(
    program: &Path,
    arguments: &[OsString],
    kind: MediaKind,
    handles: [&OwnedHandle; 2],
) -> io::Result<Confined> {
    let job = job(kind).map_err(|error| system_error(&error))?;
    let container = Container::new().map_err(|error| system_error(&error))?;
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: container.0,
        ..Default::default()
    };
    let inherited = handles.map(raw);
    let jobs = [raw(&job)];
    let mut attributes = Attributes::<6>::new()?;
    attributes.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
    // Else what every AppContainer may open would be open to this one too.
    attributes.set(
        PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
        &PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT,
    )?;
    attributes.set(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &MITIGATIONS)?;
    attributes.set(
        PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
        &PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
    )?;
    attributes.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &inherited)?;
    attributes.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = u32::try_from(size_of_val(&startup)).map_err(io::Error::other)?;
    startup.lpAttributeList = attributes.list();

    let numbers = handles.map(|handle| OsString::from(handle.as_raw_handle().addr().to_string()));
    let mut line = command_line(
        [program.as_os_str()]
            .into_iter()
            .chain(arguments.iter().map(OsString::as_os_str))
            .chain([OsStr::new(kind.as_argument())])
            .chain(numbers.iter().map(OsString::as_os_str)),
    )?;
    let (environment, folder) = surroundings()?;
    let mut started = PROCESS_INFORMATION::default();
    #[allow(
        unsafe_code,
        reason = "the standard library cannot start a confined process"
    )]
    // SAFETY: every string ends in zero, `line` can be written to, and `environment` ends in
    // two. `startup` starts with the plain structure whose size says that it is the longer
    // one. What the attributes point to lives until they are dropped.
    unsafe {
        CreateProcessW(
            &HSTRING::from(program.as_os_str()),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW,
            Some(environment.as_ptr().cast()),
            &HSTRING::from(folder.as_os_str()),
            (&raw const startup).cast(),
            &raw mut started,
        )
        .map_err(|error| system_error(&error))?;
        // SAFETY: both are new and nobody else's.
        drop(OwnedHandle::from_raw_handle(started.hThread.0));
        Ok(Confined {
            process: OwnedHandle::from_raw_handle(started.hProcess.0),
            job,
        })
    }
}

pub fn kill(child: &Confined) {
    #[allow(unsafe_code, reason = "jobs have no safe wrapper")]
    // SAFETY: borrows a handle that is open. It fails only when nothing is left to end.
    let _ = unsafe { TerminateJobObject(raw(&child.job), KILLED) };
}

/// Of a process that is over.
pub fn exit_code(process: &OwnedHandle) -> Option<i32> {
    let mut code = 0;
    #[allow(unsafe_code, reason = "processes have no safe wrapper")]
    // SAFETY: borrows a handle that is open and fills in a number.
    unsafe { GetExitCodeProcess(raw(process), &raw mut code) }.ok()?;
    Some(code.cast_signed())
}

/// A job for one process that ends with the job, and may only have so much memory.
fn job(kind: MediaKind) -> windows::core::Result<OwnedHandle> {
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    limits.BasicLimitInformation.ActiveProcessLimit = 1;
    limits.ProcessMemoryLimit = usize::try_from(memory_limit(kind)).unwrap_or(usize::MAX);
    #[allow(unsafe_code, reason = "jobs have no safe wrapper")]
    // SAFETY: the handle is new and nobody else's; the structure is the one this class takes,
    // and as large as it is said to be.
    unsafe {
        let job = CreateJobObjectW(None, PCWSTR::null())?;
        let job = OwnedHandle::from_raw_handle(job.0);
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of_val(&limits)).unwrap_or_default(),
        )?;
        Ok(job)
    }
}

/// The identity of an AppContainer.
struct Container(PSID);

impl Container {
    /// One that nothing on this computer has heard of, so nothing is open to it. Each child
    /// has its own, so that they cannot touch each other either.
    fn new() -> windows::core::Result<Self> {
        static STARTED: AtomicU32 = AtomicU32::new(0);
        let started = STARTED.fetch_add(1, Relaxed);
        let name = format!("Photon.Decoder.{}.{started}", std::process::id());
        #[allow(unsafe_code, reason = "AppContainers have no safe wrapper")]
        // SAFETY: the name ends in zero. The SID is freed when this is dropped.
        unsafe { DeriveAppContainerSidFromAppContainerName(&HSTRING::from(name)) }.map(Self)
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        #[allow(unsafe_code, reason = "AppContainers have no safe wrapper")]
        // SAFETY: made by the call that says to free it with this one, and freed once.
        unsafe {
            FreeSid(self.0);
        }
    }
}

/// Up to `N` settings for a new process. They are borrowed for `'a`, as the list points to them.
struct Attributes<'a, const N: usize> {
    /// Aligned for the pointers in it.
    list: Vec<usize>,
    borrowed: std::marker::PhantomData<&'a c_void>,
}

impl<'a, const N: usize> Attributes<'a, N> {
    fn new() -> io::Result<Self> {
        let count = u32::try_from(N).map_err(io::Error::other)?;
        let mut bytes = 0;
        #[allow(unsafe_code, reason = "attribute lists have no safe wrapper")]
        // SAFETY: the first call only says how much room is needed, which it calls a failure;
        // the second gets a list that has it.
        unsafe {
            let _ = InitializeProcThreadAttributeList(None, count, None, &raw mut bytes);
            let mut list = vec![0; bytes.div_ceil(size_of::<usize>())];
            let start = LPPROC_THREAD_ATTRIBUTE_LIST(list.as_mut_ptr().cast());
            InitializeProcThreadAttributeList(Some(start), count, None, &raw mut bytes)
                .map_err(|error| system_error(&error))?;
            Ok(Self {
                list,
                borrowed: std::marker::PhantomData,
            })
        }
    }

    const fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.list.as_mut_ptr().cast())
    }

    fn set<T>(&mut self, attribute: u32, value: &'a T) -> io::Result<()> {
        let attribute = usize::try_from(attribute).map_err(io::Error::other)?;
        #[allow(unsafe_code, reason = "attribute lists have no safe wrapper")]
        // SAFETY: the list was initialised, and `value` outlives it. The system refuses a size
        // that is not the attribute's.
        unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                attribute,
                Some(std::ptr::from_ref(value).cast()),
                size_of_val(value),
                None,
                None,
            )
        }
        .map_err(|error| system_error(&error))
    }
}

impl<const N: usize> Drop for Attributes<'_, N> {
    fn drop(&mut self) {
        #[allow(unsafe_code, reason = "attribute lists have no safe wrapper")]
        // SAFETY: initialised in `new`, and deleted once.
        unsafe {
            DeleteProcThreadAttributeList(self.list());
        }
    }
}

/// The environment and the folder of a child. Tokens and paths in Photon's are none of its
/// business; where the system lies is all its libraries need.
fn surroundings() -> io::Result<(Vec<u16>, PathBuf)> {
    let root = std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?;
    let mut environment: Vec<u16> = OsStr::new("SystemRoot=").encode_wide().collect();
    environment.extend(root.encode_wide());
    environment.extend([0, 0]);
    Ok((environment, Path::new(&root).join("System32")))
}

/// `arguments` as one line that ends in zero. None of them needs more than quotes around it:
/// one with a quote in it, or a backslash before the closing one, is refused.
fn command_line<'a>(arguments: impl Iterator<Item = &'a OsStr>) -> io::Result<Vec<u16>> {
    const QUOTE: u16 = 0x22;
    const BACKSLASH: u16 = 0x5c;
    const SPACE: u16 = 0x20;
    let mut line = Vec::new();
    for argument in arguments {
        let argument: Vec<u16> = argument.encode_wide().collect();
        let plain = !argument.contains(&0) && !argument.contains(&QUOTE);
        if !plain || argument.last() == Some(&BACKSLASH) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        line.push(QUOTE);
        line.extend(argument);
        line.extend([QUOTE, SPACE]);
    }
    line.push(0);
    Ok(line)
}
