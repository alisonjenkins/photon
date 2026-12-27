//! Memory that Photon and a child share, always read and written by copy.

use std::io;
use std::ptr::{self, NonNull};

use crate::wire::MediaKind;

/// A mapping of the shared buffer: [`MediaKind::packet_room`], then
/// [`MediaKind::output_room`].
///
/// No reference into it is ever made, as the other side may write at any time: bytes are
/// copied out, and only the copy is looked at.
pub struct View {
    start: NonNull<u8>,
    len: usize,
}

// SAFETY: a mapping belongs to the process and not to a thread.
#[allow(unsafe_code, reason = "a mapping can be used from any thread")]
unsafe impl Send for View {}

#[allow(unsafe_code, reason = "copies in and out of a mapping")]
impl View {
    /// # Safety
    ///
    /// `start` must be a mapping of `len` bytes, readable and writable, that stays for as long
    /// as the view does and that nothing makes references into.
    pub const unsafe fn new(start: NonNull<u8>, len: usize) -> Self {
        Self { start, len }
    }

    pub const fn start(&self) -> NonNull<u8> {
        self.start
    }

    #[cfg(any(target_os = "macos", test))]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// The `len` bytes from `at`, as they are now.
    pub fn read(&self, at: u32, len: u32) -> io::Result<Vec<u8>> {
        let (at, len) = self.within(at, usize::try_from(len).map_err(io::Error::other)?)?;
        let mut bytes = Vec::with_capacity(len);
        // SAFETY: `within` keeps the source inside the mapping, which lives as long as `self`;
        // the vector has room for `len` bytes, which the copy sets. The other side may be
        // writing them meanwhile, and then the copy holds some mixture, which is as good as
        // anything else it could have written.
        unsafe {
            ptr::copy_nonoverlapping(self.start.as_ptr().add(at), bytes.as_mut_ptr(), len);
            bytes.set_len(len);
        }
        Ok(bytes)
    }

    pub fn write(&self, at: u32, bytes: &[u8]) -> io::Result<()> {
        let (at, len) = self.within(at, bytes.len())?;
        // SAFETY: as in `read`, the other way round. `bytes` is not in the mapping, as nothing
        // makes references into it.
        unsafe {
            ptr::copy_nonoverlapping(bytes.as_ptr(), self.start.as_ptr().add(at), len);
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

/// How large the buffer shared with a child of `kind` is.
pub fn room(kind: MediaKind) -> io::Result<usize> {
    kind.packet_room()
        .checked_add(kind.output_room())
        .and_then(|room| usize::try_from(room).ok())
        .ok_or_else(|| io::ErrorKind::InvalidInput.into())
}
