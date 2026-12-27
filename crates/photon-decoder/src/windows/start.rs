//! Starting a program that is confined from its first instruction.

use std::ffi::{OsStr, OsString, c_void};
use std::io;
use std::mem::size_of_val;
use std::os::windows::ffi::OsStrExt as _;
use std::os::windows::io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    FreeSid, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SECURITY_CAPABILITIES,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    LPPROC_THREAD_ATTRIBUTE_LIST, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTUPINFOEXW,
    UpdateProcThreadAttribute,
};
use windows_sys::Win32::System::WindowsProgramming::{
    PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT, PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
};
use windows_sys::core::HRESULT;
use windows_sys::w;

use super::confine::memory_limit;
use super::{check, owned, raw, wide};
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

/// `ERROR_ALREADY_EXISTS` as the calls about containers return it.
const ALREADY_EXISTS: HRESULT = 0x8007_00b7_u32.cast_signed();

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
    let job = job(kind)?;
    let container = Container::new(kind)?;
    let capabilities = SECURITY_CAPABILITIES {
        AppContainerSid: container.0,
        ..Default::default()
    };
    let inherited = handles.map(raw);
    let jobs = [raw(&job)];
    let mut attributes = Attributes::new(6)?;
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
        std::iter::once(program.as_os_str())
            .chain(arguments.iter().map(OsString::as_os_str))
            .chain([OsStr::new(kind.as_argument())])
            .chain(numbers.iter().map(OsString::as_os_str)),
    )?;
    let (environment, folder) = surroundings()?;
    let descriptor = Closed::new()?;
    let closed = descriptor.attributes()?;
    let mut started = PROCESS_INFORMATION::default();
    #[allow(
        unsafe_code,
        reason = "the standard library cannot start a confined process"
    )]
    // SAFETY: every string ends in zero, `line` can be written to, and `environment` ends in
    // two. `startup` starts with the plain structure whose size says that it is the longer
    // one. What the attributes point to lives until they are dropped.
    unsafe {
        check(CreateProcessW(
            wide(program).as_ptr(),
            line.as_mut_ptr(),
            &raw const closed,
            &raw const closed,
            1,
            // Not even a console without a window: the system starts a process to run one.
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | DETACHED_PROCESS,
            environment.as_ptr().cast(),
            wide(folder).as_ptr(),
            (&raw const startup).cast(),
            &raw mut started,
        ))?;
        // SAFETY: both are new and nobody else's.
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok(Confined {
            process: OwnedHandle::from_raw_handle(started.hProcess),
            job,
        })
    }
}

pub fn kill(child: &Confined) {
    #[allow(unsafe_code, reason = "jobs have no safe wrapper")]
    // SAFETY: borrows a handle that is open. It fails only when nothing is left to end.
    unsafe {
        TerminateJobObject(raw(&child.job), KILLED);
    }
}

/// Of a process that is over.
pub fn exit_code(process: &OwnedHandle) -> Option<i32> {
    let mut code = 0;
    #[allow(unsafe_code, reason = "processes have no safe wrapper")]
    // SAFETY: borrows a handle that is open and fills in a number.
    check(unsafe { GetExitCodeProcess(raw(process), &raw mut code) }).ok()?;
    Some(code.cast_signed())
}

/// A job for one process that ends with the job, and may only have so much memory.
fn job(kind: MediaKind) -> io::Result<OwnedHandle> {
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
        let job = owned(CreateJobObjectW(ptr::null(), ptr::null()))?;
        check(SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            u32::try_from(size_of_val(&limits)).unwrap_or_default(),
        ))?;
        Ok(job)
    }
}

/// The identity of an `AppContainer`.
struct Container(PSID);

impl Container {
    /// The one for children of `kind`, which is given nothing. The system starts no process in
    /// one that this user has no profile for, so the first child makes it and it stays.
    ///
    /// A profile comes with a folder and some settings that its processes may write to. The
    /// child cannot: it gives up the level of trust they ask for (`confine.rs`).
    fn new(kind: MediaKind) -> io::Result<Self> {
        // Two threads that make the same one at once can both fail.
        static MAKING: Mutex<()> = Mutex::new(());
        let _making = MAKING.lock().unwrap_or_else(PoisonError::into_inner);
        let name = wide(format!("Photon.Decoder.{}", kind.as_argument()));
        let about = w!("Decodes media in Photon");
        let mut sid = ptr::null_mut();
        #[allow(unsafe_code, reason = "AppContainers have no safe wrapper")]
        // SAFETY: the strings end in zero. The SID is freed when this is dropped.
        let result = unsafe {
            match CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                about,
                ptr::null(),
                0,
                &raw mut sid,
            ) {
                ALREADY_EXISTS => {
                    DeriveAppContainerSidFromAppContainerName(name.as_ptr(), &raw mut sid)
                }
                made => made,
            }
        };
        if result < 0 {
            return Err(io::Error::from_raw_os_error(result));
        }
        Ok(Self(sid))
    }
}

/// Who may open the child from outside: the system, and so none of this user's programs and no
/// other child. Photon has the handle that starting it gave.
struct Closed(PSECURITY_DESCRIPTOR);

impl Closed {
    fn new() -> io::Result<Self> {
        let mut descriptor = ptr::null_mut();
        #[allow(unsafe_code, reason = "security descriptors have no safe wrapper")]
        // SAFETY: the string is a constant. The descriptor is freed when this is dropped.
        unsafe {
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                w!("D:P(A;;GA;;;SY)"),
                SDDL_REVISION_1,
                &raw mut descriptor,
                ptr::null_mut(),
            ))?;
        }
        Ok(Self(descriptor))
    }

    fn attributes(&self) -> io::Result<SECURITY_ATTRIBUTES> {
        Ok(SECURITY_ATTRIBUTES {
            nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        })
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        #[allow(unsafe_code, reason = "security descriptors have no safe wrapper")]
        // SAFETY: made by the call that says to free it with this one, and freed once.
        unsafe {
            LocalFree(self.0);
        }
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

/// Settings for a new process. They are borrowed for `'a`, as the list points to them.
struct Attributes<'a> {
    /// Aligned for the pointers in it.
    list: Vec<usize>,
    borrowed: std::marker::PhantomData<&'a c_void>,
}

impl<'a> Attributes<'a> {
    /// Room for `count` of them.
    fn new(count: u32) -> io::Result<Self> {
        let mut bytes = 0;
        #[allow(unsafe_code, reason = "attribute lists have no safe wrapper")]
        // SAFETY: the first call only says how much room is needed, which it calls a failure;
        // the second gets a list that has it.
        unsafe {
            InitializeProcThreadAttributeList(ptr::null_mut(), count, 0, &raw mut bytes);
            let mut list = vec![0; bytes.div_ceil(size_of::<usize>())];
            check(InitializeProcThreadAttributeList(
                list.as_mut_ptr().cast(),
                count,
                0,
                &raw mut bytes,
            ))?;
            Ok(Self {
                list,
                borrowed: std::marker::PhantomData,
            })
        }
    }

    const fn list(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.list.as_mut_ptr().cast()
    }

    fn set<T>(&mut self, attribute: u32, value: &'a T) -> io::Result<()> {
        let attribute = usize::try_from(attribute).map_err(io::Error::other)?;
        #[allow(unsafe_code, reason = "attribute lists have no safe wrapper")]
        // SAFETY: the list was initialised, and `value` outlives it. The system refuses a size
        // that is not the attribute's.
        unsafe {
            check(UpdateProcThreadAttribute(
                self.list(),
                0,
                attribute,
                ptr::from_ref(value).cast(),
                size_of_val(value),
                ptr::null_mut(),
                ptr::null(),
            ))
        }
    }
}

impl Drop for Attributes<'_> {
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
    // Sorted, as the system wants them. It starts nothing in an `AppContainer` without the
    // first, which it then points at the container's own folder, as it does `TEMP` and `TMP`.
    let mut environment = Vec::new();
    for name in ["LOCALAPPDATA", "SystemRoot", "TEMP", "TMP"] {
        environment.extend(OsStr::new(name).encode_wide());
        environment.extend(OsStr::new("=").encode_wide());
        environment.extend(wide(&root));
    }
    environment.push(0);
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
