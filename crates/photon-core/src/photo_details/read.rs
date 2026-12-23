//! Reading numbers and runs of bytes that may not be there.

use super::Unreadable;

/// The `len` bytes at `at`.
pub fn take(bytes: &[u8], at: usize, len: usize) -> Result<&[u8], Unreadable> {
    let end = at.checked_add(len).ok_or(Unreadable)?;
    bytes.get(at..end).ok_or(Unreadable)
}

/// The big-endian number in the `len` bytes at `at`; none is 0.
pub fn number(bytes: &[u8], at: usize, len: usize) -> Result<usize, Unreadable> {
    let mut wide = [0; 8];
    let from = wide.len().checked_sub(len).ok_or(Unreadable)?;
    wide.get_mut(from..)
        .ok_or(Unreadable)?
        .copy_from_slice(take(bytes, at, len)?);
    usize::try_from(u64::from_be_bytes(wide)).map_err(|_| Unreadable)
}

/// `a + b`, for places in a file that says where its own parts are.
pub fn plus(a: usize, b: usize) -> Result<usize, Unreadable> {
    a.checked_add(b).ok_or(Unreadable)
}
