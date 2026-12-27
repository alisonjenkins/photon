//! Memory that Photon and a child share, always read and written by copy.

use std::io;
use std::os::windows::io::{FromRawHandle as _, OwnedHandle};
use std::ptr::{self, NonNull};

use windows::Win32::Foundation::{HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows::core::PCWSTR;

use super::{raw, system_error};
use crate::wire::MediaKind;

/// The shared buffer: [`MediaKind::packet_room`], then [`MediaKind::output_room`].
///
/// No reference into it is ever made, as the other side may write at any time: bytes are
/// copied out, and only the copy is looked at.
pub struct SharedMemory {
    view: NonNull<u8>,
    len: usize,
    section: OwnedHandle,
}

// SAFETY: the view belongs to the process and not to a thread.
#[allow(unsafe_code, reason = "a mapping can be used from any thread")]
unsafe impl Send for SharedMemory {}

impl SharedMemory {
    /// New memory for a child of `kind`, all zero. A child can inherit its handle.
    pub fn new(kind: MediaKind) -> io::Result<Self> {
        let size = room(kind)?;
        let size = u32::try_from(size).map_err(io::Error::other)?;
        #[allow(unsafe_code, reason = "a section has no safe wrapper")]
        // SAFETY: a section without a file or a name; the handle is new and nobody else's.
        let section = unsafe {
            let section = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                size,
                PCWSTR::null(),
            )
            .map_err(|error| system_error(&error))?;
            let section = OwnedHandle::from_raw_handle(section.0);
            SetHandleInformation(raw(&section), HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT)
                .map_err(|error| system_error(&error))?;
            section
        };
        Self::map(section, kind)
    }

    /// Map a `section` that [`Self::new`] made for `kind`. One that is smaller cannot be mapped.
    pub fn map(section: OwnedHandle, kind: MediaKind) -> io::Result<Self> {
        let len = room(kind)?;
        #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
        // SAFETY: a new view at an address the system picks.
        let view =
            unsafe { MapViewOfFile(raw(&section), FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, len) };
        let view = NonNull::new(view.Value.cast()).ok_or_else(io::Error::last_os_error)?;
        Ok(Self { view, len, section })
    }

    pub const fn section(&self) -> &OwnedHandle {
        &self.section
    }

    /// The `len` bytes from `at`, as they are now.
    pub fn read(&self, at: u32, len: u32) -> io::Result<Vec<u8>> {
        let (at, len) = self.within(at, usize::try_from(len).map_err(io::Error::other)?)?;
        let mut bytes = Vec::with_capacity(len);
        #[allow(unsafe_code, reason = "copies out of a mapping")]
        // SAFETY: `within` keeps the source inside the view, which lives as long as `self`; the
        // vector has room for `len` bytes, which the copy sets. The other side may be writing
        // them meanwhile, and then the copy holds some mixture, which is as good as anything
        // else it could have written.
        unsafe {
            ptr::copy_nonoverlapping(self.view.as_ptr().add(at), bytes.as_mut_ptr(), len);
            bytes.set_len(len);
        }
        Ok(bytes)
    }

    pub fn write(&self, at: u32, bytes: &[u8]) -> io::Result<()> {
        let (at, len) = self.within(at, bytes.len())?;
        #[allow(unsafe_code, reason = "copies into a mapping")]
        // SAFETY: as in `read`, the other way round. `bytes` is not in the view, as nothing
        // makes references into it.
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), self.view.as_ptr().add(at), len);
        }
        Ok(())
    }

    fn within(&self, at: u32, len: usize) -> io::Result<(usize, usize)> {
        let at = usize::try_from(at).map_err(io::Error::other)?;
        at.checked_add(len)
            .filter(|end| *end <= self.len)
            .map(|_| (at, len))
            .ok_or_else(|| io::ErrorKind::InvalidInput.into())
    }
}

fn room(kind: MediaKind) -> io::Result<usize> {
    kind.packet_room()
        .checked_add(kind.output_room())
        .and_then(|room| usize::try_from(room).ok())
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.view.as_ptr().cast(),
        };
        #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
        // SAFETY: the view `map` made, which nothing points into once `self` is gone.
        let _ = unsafe { UnmapViewOfFile(view) };
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn what_is_written_is_read_and_nothing_outside_can_be() {
        let memory = SharedMemory::new(MediaKind::Audio).unwrap();
        let end = u32::try_from(memory.len).unwrap();
        memory.write(end - 3, &[1, 2, 3]).unwrap();
        assert_eq!(memory.read(end - 4, 4).unwrap(), [0, 1, 2, 3]);
        assert!(memory.write(end - 3, &[0; 4]).is_err());
        assert!(memory.read(end, 1).is_err());
        assert!(memory.read(u32::MAX, u32::MAX).is_err());
    }
}
