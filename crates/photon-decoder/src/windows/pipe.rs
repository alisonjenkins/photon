//! Photon's end of the pipe to a child. It keeps whole messages, and no wait is without end.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher as _, Hasher as _};
use std::io;
use std::os::windows::io::OwnedHandle;
use std::ptr;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_MORE_DATA, ERROR_NO_DATA, ERROR_OPERATION_ABORTED,
    ERROR_PIPE_NOT_CONNECTED, GENERIC_READ, GENERIC_WRITE, HANDLE_FLAG_INHERIT,
    SetHandleInformation, WAIT_OBJECT_0, WIN32_ERROR,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_SHARE_NONE,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
    WriteFile,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows_sys::Win32::System::Pipes::{
    CreateNamedPipeW, PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE,
    PIPE_WAIT, SetNamedPipeHandleState,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::core::BOOL;

use super::{check, owned, raw, wide};
use crate::link::LinkError;
use crate::wire::{REPLY_BYTES, WireError};

/// Room for messages nobody has read yet. One is out at a time.
const QUEUE_BYTES: u32 = 4096;

pub struct Pipe {
    handle: OwnedHandle,
    /// Set by the system when a read or a write is over.
    done: OwnedHandle,
}

/// What a read or a write came to.
enum Ended {
    Moved(usize),
    /// The message was longer than the space for it.
    TooLong,
    /// Not in time, and it has been called off.
    Late,
    Closed,
}

impl Pipe {
    /// Photon's end and the child's, which a child can inherit.
    pub fn pair() -> io::Result<(Self, OwnedHandle)> {
        let name = wide(unused_name());
        #[allow(unsafe_code, reason = "named pipes have no safe wrapper")]
        // SAFETY: the name ends in zero and outlives the calls; each handle is new and nobody
        // else's.
        unsafe {
            let ours = owned(CreateNamedPipeW(
                name.as_ptr(),
                // Fails if anyone else has made a pipe of this name.
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                QUEUE_BYTES,
                QUEUE_BYTES,
                0,
                ptr::null(),
            ))?;
            // The only instance, so from here on nobody else can connect to it.
            let theirs = owned(CreateFileW(
                name.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_NONE,
                ptr::null(),
                OPEN_EXISTING,
                SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                ptr::null_mut(),
            ))?;
            check(SetNamedPipeHandleState(
                raw(&theirs),
                &PIPE_READMODE_MESSAGE,
                ptr::null(),
                ptr::null(),
            ))?;
            check(SetHandleInformation(
                raw(&theirs),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
            let done = owned(CreateEventW(ptr::null(), 1, 0, ptr::null()))?;
            Ok((Self { handle: ours, done }, theirs))
        }
    }

    /// Send one message, unless it cannot be queued at once: the child has stopped reading.
    pub fn send(&mut self, message: &[u8]) -> Result<(), LinkError> {
        match self.exchange(Direction::Out(message), Duration::ZERO, None)? {
            Ended::Moved(sent) if sent == message.len() => Ok(()),
            Ended::Moved(_) | Ended::TooLong | Ended::Late => Err(LinkError::TimedOut),
            Ended::Closed => Err(LinkError::Closed),
        }
    }

    /// Wait up to `patience` for one message, or for `child` to end.
    pub fn receive(
        &mut self,
        patience: Duration,
        child: &OwnedHandle,
    ) -> Result<[u8; REPLY_BYTES], LinkError> {
        let mut bytes = [0; REPLY_BYTES];
        let expected = REPLY_BYTES;
        match self.exchange(Direction::In(&mut bytes), patience, Some(child))? {
            Ended::Moved(REPLY_BYTES) => Ok(bytes),
            Ended::Moved(got) => Err(WireError::Length { got, expected }.into()),
            Ended::TooLong => {
                let got = expected.saturating_add(1);
                Err(WireError::Length { got, expected }.into())
            }
            Ended::Late => Err(LinkError::TimedOut),
            Ended::Closed => Err(LinkError::Closed),
        }
    }

    /// One read or write. Whatever happens, the system is done with the buffer on return.
    fn exchange(
        &mut self,
        direction: Direction<'_>,
        patience: Duration,
        child: Option<&OwnedHandle>,
    ) -> io::Result<Ended> {
        let pipe = raw(&self.handle);
        let mut request = OVERLAPPED {
            hEvent: raw(&self.done),
            ..Default::default()
        };
        #[allow(unsafe_code, reason = "overlapped calls have no safe wrapper")]
        // SAFETY: `request` and the buffer in `direction` stay where they are until the system
        // is done with them: either the call ended at once, or it is called off if it is late
        // and then waited for without a limit, which the calling off makes short. `&mut self`
        // keeps `done` to this one request.
        unsafe {
            let (none, request) = (ptr::null_mut(), &raw mut request);
            let started = match direction {
                Direction::Out(bytes) => {
                    WriteFile(pipe, bytes.as_ptr(), length(bytes)?, none, request)
                }
                Direction::In(bytes) => {
                    ReadFile(pipe, bytes.as_mut_ptr(), length(bytes)?, none, request)
                }
            };
            match failure(started) {
                None | Some(ERROR_MORE_DATA) => {}
                Some(ERROR_IO_PENDING) => {
                    wait(&self.done, child, patience);
                    // If it is over by now, there is nothing to call off.
                    CancelIoEx(pipe, request);
                }
                Some(error) => return ended(error),
            }
            let mut moved = 0;
            match failure(GetOverlappedResult(pipe, request, &raw mut moved, 1)) {
                None => Ok(Ended::Moved(
                    usize::try_from(moved).map_err(io::Error::other)?,
                )),
                // The pipe closes with the child, unless some other program happened to
                // inherit the child's end too.
                Some(ERROR_OPERATION_ABORTED) if child.is_some_and(has_ended) => Ok(Ended::Closed),
                Some(ERROR_OPERATION_ABORTED) => Ok(Ended::Late),
                Some(error) => ended(error),
            }
        }
    }
}

/// Why the call that has just returned `result` failed, if it did.
fn failure(result: BOOL) -> Option<WIN32_ERROR> {
    let error = check(result).err()?;
    Some(error.raw_os_error().unwrap_or_default().cast_unsigned())
}

fn length(bytes: &[u8]) -> io::Result<u32> {
    u32::try_from(bytes.len()).map_err(io::Error::other)
}

enum Direction<'a> {
    In(&'a mut [u8]),
    Out(&'a [u8]),
}

fn ended(error: WIN32_ERROR) -> io::Result<Ended> {
    match error {
        ERROR_MORE_DATA => Ok(Ended::TooLong),
        ERROR_BROKEN_PIPE | ERROR_NO_DATA | ERROR_PIPE_NOT_CONNECTED => Ok(Ended::Closed),
        error => Err(io::Error::from_raw_os_error(error.cast_signed())),
    }
}

/// Until `done` is set, `child` ends or `patience` is over, whichever is first.
fn wait(done: &OwnedHandle, child: Option<&OwnedHandle>, patience: Duration) {
    let patience = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX - 1);
    let handles = [raw(done), child.map_or_else(|| raw(done), raw)];
    let count = if child.is_some() { 2 } else { 1 };
    #[allow(unsafe_code, reason = "waiting has no safe wrapper")]
    // SAFETY: borrows handles that are open, as many as there are. Why it returned is looked at
    // by the caller.
    unsafe {
        WaitForMultipleObjects(count, handles.as_ptr(), 0, patience);
    }
}

/// Whether the process `child` is over.
pub fn has_ended(child: &OwnedHandle) -> bool {
    ends_within(child, Duration::ZERO)
}

/// Whether the process `child` is over before `patience` is.
pub fn ends_within(child: &OwnedHandle, patience: Duration) -> bool {
    let patience = u32::try_from(patience.as_millis()).unwrap_or(u32::MAX - 1);
    #[allow(unsafe_code, reason = "waiting has no safe wrapper")]
    // SAFETY: borrows a handle that is open.
    let woken = unsafe { WaitForSingleObject(raw(child), patience) };
    woken == WAIT_OBJECT_0
}

/// A pipe has to have a name for the child's end to be opened by. Nobody else learns it, and
/// one instance is all there is.
fn unused_name() -> String {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let mut random = RandomState::new().build_hasher();
    random.write_u32(std::process::id());
    let (made, random) = (MADE.fetch_add(1, Relaxed), random.finish());
    format!(
        r"\\.\pipe\photon-decoder-{}-{made}-{random:016x}",
        std::process::id()
    )
}
