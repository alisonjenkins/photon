//! The memory that Photon and a child share: a shared memory object whose name is gone before
//! the child starts.

use std::collections::hash_map::RandomState;
use std::ffi::CString;
use std::hash::{BuildHasher as _, Hasher as _};
use std::io;
use std::os::fd::{AsFd as _, AsRawFd as _, BorrowedFd, FromRawFd as _, OwnedFd};
use std::ptr::{self, NonNull};

use super::check;
use crate::view::{View, room};
use crate::wire::MediaKind;

/// For this user alone.
#[cfg(target_os = "macos")]
const MODE: libc::c_int = 0o600;
/// For this user alone.
#[cfg(not(target_os = "macos"))]
const MODE: libc::mode_t = 0o600;

/// The buffer shared with a child.
pub struct SharedMemory {
    view: View,
}

impl SharedMemory {
    /// New memory for a child of `kind`, all zero, and the descriptor to give the child.
    pub fn new(kind: MediaKind) -> io::Result<(Self, OwnedFd)> {
        // There is no shared memory without a name here. Nobody else learns this one.
        let name = CString::new(format!(
            "/photon-{:016x}",
            RandomState::new().build_hasher().finish()
        ))?;
        let size = libc::off_t::try_from(room(kind)?).map_err(io::Error::other)?;
        #[allow(unsafe_code, reason = "shared memory has no safe wrapper")]
        // SAFETY: the name ends in zero and outlives the calls; the descriptor is new and
        // nobody else's.
        let object = unsafe {
            let flags = libc::O_RDWR | libc::O_CREAT | libc::O_EXCL;
            let object = check(libc::shm_open(name.as_ptr(), flags, MODE))?;
            let object = OwnedFd::from_raw_fd(object);
            check(libc::shm_unlink(name.as_ptr()))?;
            // Neither side can change the size later, so no access to the mapping can fail:
            // Photon hands the descriptor on, and the child closes it before it reads a packet.
            // macOS lets this be done only once anyway.
            check(libc::ftruncate(object.as_raw_fd(), size))?;
            object
        };
        Ok((Self::map(object.as_fd(), kind)?, object))
    }

    /// Map an `object` that [`Self::new`] made for `kind`.
    pub fn map(object: BorrowedFd<'_>, kind: MediaKind) -> io::Result<Self> {
        let len = room(kind)?;
        #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
        // SAFETY: a new mapping at an address the system picks, which only `drop` takes away
        // and which nothing makes references into.
        let view = unsafe {
            let access = libc::PROT_READ | libc::PROT_WRITE;
            let shared = libc::MAP_SHARED;
            let start = libc::mmap(ptr::null_mut(), len, access, shared, object.as_raw_fd(), 0);
            if start == libc::MAP_FAILED {
                return Err(io::Error::last_os_error());
            }
            let start = NonNull::new(start.cast()).ok_or(io::ErrorKind::AddrNotAvailable)?;
            View::new(start, len)
        };
        Ok(Self { view })
    }

    pub const fn view(&self) -> &View {
        &self.view
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        #[allow(unsafe_code, reason = "a mapping has no safe wrapper")]
        // SAFETY: the mapping `map` made, which nothing points into once `self` is gone.
        unsafe {
            libc::munmap(self.view.start().as_ptr().cast(), self.view.len());
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn both_sides_see_what_is_written_and_both_have_all_of_it() {
        let (ours, object) = SharedMemory::new(MediaKind::Audio).unwrap();
        let theirs = SharedMemory::map(object.as_fd(), MediaKind::Audio).unwrap();
        let end = u32::try_from(ours.view().len()).unwrap();
        ours.view().write(end - 3, &[1, 2, 3]).unwrap();
        assert_eq!(theirs.view().read(end - 4, 4).unwrap(), [0, 1, 2, 3]);
        assert!(ours.view().write(end - 3, &[0; 4]).is_err());
        assert!(ours.view().read(u32::MAX, u32::MAX).is_err());
    }
}
