//! The memory that Photon and a child share: a section without a name.

use std::io;
use std::os::windows::io::OwnedHandle;
use std::ptr::{self, NonNull};

use windows_sys::Win32::Foundation::{
    HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};

use super::{check, owned, raw};
use crate::view::{View, room};
use crate::wire::MediaKind;

/// The buffer shared with a child, and the section it is a view of.
pub struct SharedMemory {
    view: View,
    section: OwnedHandle,
}

impl SharedMemory {
    /// New memory for a child of `kind`, all zero. A child can inherit its handle.
    pub fn new(kind: MediaKind) -> io::Result<Self> {
        let size = room(kind)?;
        let size = u32::try_from(size).map_err(io::Error::other)?;
        #[allow(unsafe_code, reason = "a section has no safe wrapper")]
        // SAFETY: a section without a file or a name; the handle is new and nobody else's.
        let section = unsafe {
            let section = owned(CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                0,
                size,
                ptr::null(),
            ))?;
            check(SetHandleInformation(
                raw(&section),
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
            section
        };
        Self::map(section, kind)
    }

    /// Map a `section` that [`Self::new`] made for `kind`. One that is smaller cannot be mapped.
    pub fn map(section: OwnedHandle, kind: MediaKind) -> io::Result<Self> {
        let len = room(kind)?;
        #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
        // SAFETY: a new view at an address the system picks.
        let start =
            unsafe { MapViewOfFile(raw(&section), FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, len) };
        let start = NonNull::new(start.Value.cast()).ok_or_else(io::Error::last_os_error)?;
        #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
        // SAFETY: that is the mapping just made, which only `drop` takes away.
        let view = unsafe { View::new(start, len) };
        Ok(Self { view, section })
    }

    pub const fn section(&self) -> &OwnedHandle {
        &self.section
    }

    pub const fn view(&self) -> &View {
        &self.view
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        let view = MEMORY_MAPPED_VIEW_ADDRESS {
            Value: self.view.start().as_ptr().cast(),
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
        let end = u32::try_from(memory.view().len()).unwrap();
        memory.view().write(end - 3, &[1, 2, 3]).unwrap();
        assert_eq!(memory.view().read(end - 4, 4).unwrap(), [0, 1, 2, 3]);
        assert!(memory.view().write(end - 3, &[0; 4]).is_err());
        assert!(memory.view().read(end, 1).is_err());
        assert!(memory.view().read(u32::MAX, u32::MAX).is_err());
    }
}
