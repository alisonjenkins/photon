//! A decoded picture lent out of a hardware decoder as DMA-BUFs.
//!
//! The decoder keeps decoding into a fixed pool of surfaces, so a picture shown from GPU
//! memory has to stop the decoder writing into its surface until the GPU has read it. A
//! [`DmaBufLease`] is that promise: while it lives, the decoder leaves the surface alone;
//! dropping it hands the surface back through [`LeaseReturns`].
//!
//! The lease owns duplicates of the surface's fds rather than borrowing the decoder's, so it
//! can outlive the decode call and, later, cross a process boundary.

use std::fmt;
#[cfg(unix)]
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::mpsc;

/// Most planes a lent picture has: NV12 has two.
pub const MAX_PLANES: usize = 4;

/// Which surface a lease holds: the decode session that made it and the surface's id in it.
///
/// A session that is rebuilt (a new picture size) gets a new generation, so a lease returned
/// late cannot free a surface of the new session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LeaseKey {
    pub generation: u64,
    pub surface: u32,
}

/// One plane of a lent picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmaBufPlane {
    /// Index into the lease's fds.
    pub object: usize,
    pub offset: u32,
    pub pitch: u32,
}

/// The pixel layout of a lent picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DmaBufLayout {
    /// DRM fourcc of the whole picture, such as NV12.
    pub fourcc: u32,
    /// DRM format modifier every plane shares.
    pub modifier: u64,
    /// The size to show. The surface may be larger: decoders pad to whole macroblocks.
    pub width: u32,
    pub height: u32,
}

/// Why a lease could not be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseError {
    /// No planes, or more than [`MAX_PLANES`].
    PlaneCount(usize),
    /// A plane names an fd the lease does not have.
    MissingObject { plane: usize, object: usize },
}

impl fmt::Display for LeaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PlaneCount(n) => {
                write!(f, "a lent picture needs 1 to {MAX_PLANES} planes, not {n}")
            }
            Self::MissingObject { plane, object } => {
                write!(
                    f,
                    "plane {plane} names buffer object {object}, which the lease does not hold"
                )
            }
        }
    }
}

impl std::error::Error for LeaseError {}

/// The decoder's end: makes leases and collects the surfaces they hand back.
#[derive(Debug)]
pub struct LeaseReturns {
    // Only lending uses it, and only unix can lend.
    #[cfg_attr(not(unix), allow(dead_code))]
    sender: mpsc::Sender<LeaseKey>,
    receiver: mpsc::Receiver<LeaseKey>,
}

impl Default for LeaseReturns {
    fn default() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self { sender, receiver }
    }
}

impl LeaseReturns {
    /// Lend surface `key` as `fds` laid out as `planes`.
    ///
    /// # Errors
    ///
    /// [`LeaseError`] when the planes do not fit the fds. Nothing is lent then, so the
    /// surface stays free.
    #[cfg(unix)]
    pub fn lend(
        &self,
        key: LeaseKey,
        layout: DmaBufLayout,
        fds: Vec<OwnedFd>,
        planes: &[DmaBufPlane],
    ) -> Result<DmaBufLease, LeaseError> {
        if planes.is_empty() || planes.len() > MAX_PLANES {
            return Err(LeaseError::PlaneCount(planes.len()));
        }
        if let Some((plane, p)) = planes
            .iter()
            .enumerate()
            .find(|(_, p)| p.object >= fds.len())
        {
            return Err(LeaseError::MissingObject {
                plane,
                object: p.object,
            });
        }
        Ok(DmaBufLease {
            layout,
            fds,
            planes: planes.to_vec(),
            release: Release {
                key,
                to: self.sender.clone(),
            },
        })
    }

    /// Every surface handed back since the last call.
    pub fn returned(&self) -> impl Iterator<Item = LeaseKey> + '_ {
        self.receiver.try_iter()
    }
}

/// Hands the surface back when dropped.
#[derive(Debug)]
struct Release {
    key: LeaseKey,
    to: mpsc::Sender<LeaseKey>,
}

impl Drop for Release {
    fn drop(&mut self) {
        // A decoder that has gone has no surface left to free, so a failed send is fine.
        let _ = self.to.send(self.key);
    }
}

/// A decoded picture in GPU memory, held out of the decoder's pool until dropped.
///
/// Drop it once the GPU has finished reading it, not when the read is submitted: the
/// decoder writes the next picture into the same surface as soon as it is back.
#[derive(Debug)]
pub struct DmaBufLease {
    layout: DmaBufLayout,
    #[cfg(unix)]
    fds: Vec<OwnedFd>,
    #[cfg(not(unix))]
    #[allow(dead_code)]
    fds: Vec<std::convert::Infallible>,
    planes: Vec<DmaBufPlane>,
    release: Release,
}

impl DmaBufLease {
    #[must_use]
    pub const fn layout(&self) -> &DmaBufLayout {
        &self.layout
    }

    #[must_use]
    pub fn planes(&self) -> &[DmaBufPlane] {
        &self.planes
    }

    #[must_use]
    pub const fn key(&self) -> LeaseKey {
        self.release.key
    }

    /// The buffer object a plane lives in. Always `Some` for a plane of this lease.
    #[cfg(unix)]
    #[must_use]
    pub fn fd(&self, object: usize) -> Option<BorrowedFd<'_>> {
        self.fds.get(object).map(AsFd::as_fd)
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::indexing_slicing, clippy::expect_used)]

    use super::*;

    const NV12: u32 = 0x3231_564e;
    const KEY: LeaseKey = LeaseKey {
        generation: 3,
        surface: 5,
    };
    const LAYOUT: DmaBufLayout = DmaBufLayout {
        fourcc: NV12,
        modifier: 0,
        width: 64,
        height: 48,
    };

    fn fd() -> OwnedFd {
        OwnedFd::from(std::fs::File::open("/dev/null").expect("open /dev/null"))
    }

    const fn nv12_planes() -> [DmaBufPlane; 2] {
        [
            DmaBufPlane {
                object: 0,
                offset: 0,
                pitch: 64,
            },
            DmaBufPlane {
                object: 0,
                offset: 64 * 48,
                pitch: 64,
            },
        ]
    }

    #[test]
    fn dropping_a_lease_hands_its_surface_back() {
        let returns = LeaseReturns::default();
        let lease = returns
            .lend(KEY, LAYOUT, vec![fd()], &nv12_planes())
            .expect("lend");
        assert_eq!(
            returns.returned().count(),
            0,
            "a live lease is not returned"
        );
        drop(lease);
        assert_eq!(returns.returned().collect::<Vec<_>>(), vec![KEY]);
        assert_eq!(
            returns.returned().count(),
            0,
            "each return is reported once"
        );
    }

    #[test]
    fn a_lease_exposes_what_was_lent() {
        let returns = LeaseReturns::default();
        let lease = returns
            .lend(KEY, LAYOUT, vec![fd()], &nv12_planes())
            .expect("lend");
        assert_eq!(*lease.layout(), LAYOUT);
        assert_eq!(lease.planes(), nv12_planes());
        assert_eq!(lease.key(), KEY);
        assert!(lease.fd(0).is_some());
        assert!(lease.fd(1).is_none());
    }

    #[test]
    fn a_plane_outside_the_fds_is_refused_and_nothing_is_returned() {
        let returns = LeaseReturns::default();
        let mut planes = nv12_planes();
        planes[1].object = 1;
        assert_eq!(
            returns.lend(KEY, LAYOUT, vec![fd()], &planes).err(),
            Some(LeaseError::MissingObject {
                plane: 1,
                object: 1
            })
        );
        assert_eq!(returns.returned().count(), 0, "a refused lend lent nothing");
    }

    #[test]
    fn plane_counts_outside_one_to_four_are_refused() {
        let returns = LeaseReturns::default();
        assert_eq!(
            returns.lend(KEY, LAYOUT, vec![fd()], &[]).err(),
            Some(LeaseError::PlaneCount(0))
        );
        let five = [nv12_planes()[0]; 5];
        assert_eq!(
            returns.lend(KEY, LAYOUT, vec![fd()], &five).err(),
            Some(LeaseError::PlaneCount(5))
        );
    }

    #[test]
    fn a_lease_outliving_its_decoder_drops_quietly() {
        let returns = LeaseReturns::default();
        let lease = returns
            .lend(KEY, LAYOUT, vec![fd()], &nv12_planes())
            .expect("lend");
        drop(returns);
        drop(lease);
    }
}
