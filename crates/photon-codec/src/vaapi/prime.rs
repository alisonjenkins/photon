//! A decoded picture handed over as DMA-BUFs, and the checks on the driver's description of it.
//!
//! `vaExportSurfaceHandle` fills a `VADRMPRIMESurfaceDescriptor`: file descriptors, sizes,
//! a format modifier, and where each plane starts in which buffer. Every one of those
//! numbers comes from the driver and goes on to a GPU import in the GUI, so none is trusted.
//! [`validate`] is the whole of that check, kept free of FFI so it can be tested and fuzzed
//! without a GPU; [`Exported::take`] is the one place the descriptors become owned.

use std::ffi::c_int;
use std::fmt;
use std::os::fd::{AsFd, BorrowedFd, FromRawFd, OwnedFd};

/// `VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2` from `va/va_drmcommon.h`; libva-sys does not bind it.
pub const MEM_TYPE_DRM_PRIME_2: u32 = 0x4000_0000;

/// `VA_FOURCC_NV12` and `DRM_FORMAT_NV12`, which are the same four characters.
pub const NV12: u32 = u32::from_le_bytes(*b"NV12");

/// The array length the C struct gives objects, layers and planes.
const SLOTS: usize = 4;

/// One buffer object of a `VADRMPRIMESurfaceDescriptor`, laid out as in `va_drmcommon.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawObject {
    pub fd: c_int,
    pub size: u32,
    pub drm_format_modifier: u64,
}

/// One layer of a `VADRMPRIMESurfaceDescriptor`, laid out as in `va_drmcommon.h`.
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawLayer {
    pub drm_format: u32,
    pub num_planes: u32,
    pub object_index: [u32; SLOTS],
    pub offset: [u32; SLOTS],
    pub pitch: [u32; SLOTS],
}

/// `VADRMPRIMESurfaceDescriptor`, laid out as in `va_drmcommon.h` (libva 2.24).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawDescriptor {
    pub fourcc: u32,
    pub width: u32,
    pub height: u32,
    pub num_objects: u32,
    pub objects: [RawObject; SLOTS],
    pub num_layers: u32,
    pub layers: [RawLayer; SLOTS],
}

/// Where one plane of an exported picture lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimePlane {
    /// Index into [`Exported::fd`].
    pub object: usize,
    pub offset: u32,
    pub pitch: u32,
}

/// An exported NV12 picture's layout, once every number in it has been checked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimeLayout {
    pub width: u32,
    pub height: u32,
    /// The DRM format of the one composed layer: always [`NV12`] today.
    pub drm_format: u32,
    /// The DRM format modifier every plane shares.
    pub modifier: u64,
    /// Luma, then interleaved chroma.
    pub planes: [PrimePlane; 2],
}

/// Why a driver's export was not used. The picture is then read back on the CPU instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrimeError {
    /// The driver named no buffer objects, or more than the struct holds.
    ObjectCount(u32),
    /// A composed export has one layer; anything else is not what was asked for.
    LayerCount(u32),
    /// The surface is not NV12.
    Fourcc(u32),
    /// The layer is not NV12.
    LayerFormat(u32),
    /// NV12 has two planes.
    PlaneCount(u32),
    /// The picture is not the size the decoder made it, or has no area.
    Size {
        expected: (u32, u32),
        got: (u32, u32),
    },
    NegativeFd {
        object: usize,
    },
    /// Two objects share one descriptor, which would be closed twice.
    DuplicateFd {
        object: usize,
    },
    /// The driver did not say how large an object is, so no plane can be bounds-checked.
    UnknownObjectSize {
        object: usize,
    },
    ObjectIndex {
        plane: usize,
        object: u32,
    },
    PitchTooSmall {
        plane: usize,
        pitch: u32,
        row: u32,
    },
    /// The plane's last byte lies past the end of its buffer object.
    PlaneOutsideObject {
        plane: usize,
        end: u64,
        size: u32,
    },
    /// The planes use different modifiers, which one GPU import cannot describe.
    MixedModifiers,
}

impl fmt::Display for PrimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::ObjectCount(n) => {
                write!(f, "the export names {n} buffer objects, not 1 to {SLOTS}")
            }
            Self::LayerCount(n) => write!(f, "the export has {n} layers, not one composed layer"),
            Self::Fourcc(c) => write!(f, "the surface fourcc {c:#010x} is not NV12"),
            Self::LayerFormat(c) => write!(f, "the layer format {c:#010x} is not NV12"),
            Self::PlaneCount(n) => write!(f, "the layer has {n} planes, not NV12's 2"),
            Self::Size { expected, got } => write!(
                f,
                "the export is {}x{}, but the decoder made a {}x{} picture",
                got.0, got.1, expected.0, expected.1
            ),
            Self::NegativeFd { object } => write!(f, "object {object} has a negative fd"),
            Self::DuplicateFd { object } => {
                write!(f, "object {object} repeats an earlier object's fd")
            }
            Self::UnknownObjectSize { object } => write!(f, "object {object} has no size"),
            Self::ObjectIndex { plane, object } => write!(
                f,
                "plane {plane} names object {object}, which does not exist"
            ),
            Self::PitchTooSmall { plane, pitch, row } => {
                write!(
                    f,
                    "plane {plane} has pitch {pitch}, shorter than its {row}-byte row"
                )
            }
            Self::PlaneOutsideObject { plane, end, size } => {
                write!(
                    f,
                    "plane {plane} ends at byte {end}, past its {size}-byte object"
                )
            }
            Self::MixedModifiers => write!(f, "the planes use different format modifiers"),
        }
    }
}

impl std::error::Error for PrimeError {}

/// Check a driver's export of a `width` x `height` NV12 surface, without touching its fds.
///
/// # Errors
///
/// [`PrimeError`] names the first number that is out of range: counts, formats, sizes, fds,
/// plane indices, pitches, or a plane that would reach past its buffer.
pub fn validate(raw: &RawDescriptor, width: u32, height: u32) -> Result<PrimeLayout, PrimeError> {
    let objects = objects(raw)?;
    for (index, object) in objects.iter().enumerate() {
        if object.fd < 0 {
            return Err(PrimeError::NegativeFd { object: index });
        }
        if objects
            .iter()
            .take(index)
            .any(|earlier| earlier.fd == object.fd)
        {
            return Err(PrimeError::DuplicateFd { object: index });
        }
        if object.size == 0 {
            return Err(PrimeError::UnknownObjectSize { object: index });
        }
    }
    if raw.fourcc != NV12 {
        return Err(PrimeError::Fourcc(raw.fourcc));
    }
    if (raw.width, raw.height) != (width, height) || width == 0 || height == 0 {
        return Err(PrimeError::Size {
            expected: (width, height),
            got: (raw.width, raw.height),
        });
    }
    if raw.num_layers != 1 {
        return Err(PrimeError::LayerCount(raw.num_layers));
    }
    let Some(layer) = raw.layers.first() else {
        return Err(PrimeError::LayerCount(raw.num_layers));
    };
    if layer.drm_format != NV12 {
        return Err(PrimeError::LayerFormat(layer.drm_format));
    }
    if layer.num_planes != 2 {
        return Err(PrimeError::PlaneCount(layer.num_planes));
    }

    // Chroma is half height, rounded up, and its rows hold one U and one V per two pixels.
    let chroma_row = width.div_ceil(2).saturating_mul(2);
    let shapes = [(width, height), (chroma_row, height.div_ceil(2))];
    let mut planes = [PrimePlane {
        object: 0,
        offset: 0,
        pitch: 0,
    }; 2];
    let mut modifier = None;
    for (plane, ((row, rows), out)) in shapes.into_iter().zip(planes.iter_mut()).enumerate() {
        let found = plane_in(layer, plane, objects, row, rows)?;
        let object = objects.get(found.object).map(|o| o.drm_format_modifier);
        match (modifier, object) {
            (None, Some(m)) => modifier = Some(m),
            (Some(a), Some(b)) if a != b => return Err(PrimeError::MixedModifiers),
            _ => {}
        }
        *out = found;
    }
    Ok(PrimeLayout {
        width,
        height,
        drm_format: layer.drm_format,
        modifier: modifier.unwrap_or_default(),
        planes,
    })
}

/// The objects the descriptor says it filled in.
fn objects(raw: &RawDescriptor) -> Result<&[RawObject], PrimeError> {
    usize::try_from(raw.num_objects)
        .ok()
        .filter(|n| (1..=SLOTS).contains(n))
        .and_then(|n| raw.objects.get(..n))
        .ok_or(PrimeError::ObjectCount(raw.num_objects))
}

/// Plane `plane` of `layer`, checked to hold `rows` rows of `row` bytes inside its object.
fn plane_in(
    layer: &RawLayer,
    plane: usize,
    objects: &[RawObject],
    row: u32,
    rows: u32,
) -> Result<PrimePlane, PrimeError> {
    let field = |values: &[u32; SLOTS]| values.get(plane).copied().unwrap_or_default();
    let (index, offset, pitch) = (
        field(&layer.object_index),
        field(&layer.offset),
        field(&layer.pitch),
    );
    let bad_index = PrimeError::ObjectIndex {
        plane,
        object: index,
    };
    let object = usize::try_from(index).map_err(|_| bad_index)?;
    let size = objects.get(object).ok_or(bad_index)?.size;
    if pitch < row {
        return Err(PrimeError::PitchTooSmall { plane, pitch, row });
    }
    // The last row need only be `row` long; the pitch padding after it may be absent.
    let end = u64::from(rows)
        .saturating_sub(1)
        .saturating_mul(u64::from(pitch))
        .saturating_add(u64::from(row))
        .saturating_add(u64::from(offset));
    if end > u64::from(size) {
        return Err(PrimeError::PlaneOutsideObject { plane, end, size });
    }
    Ok(PrimePlane {
        object,
        offset,
        pitch,
    })
}

/// A decoded picture's DMA-BUFs, owned, with a layout that has passed [`validate`].
#[derive(Debug)]
pub struct Exported {
    fds: Vec<OwnedFd>,
    layout: PrimeLayout,
}

impl Exported {
    /// Take ownership of every fd the driver put in `raw`, then check it.
    ///
    /// The fds are owned before anything is checked, so a refused export closes them rather
    /// than leaking them.
    ///
    /// # Errors
    ///
    /// [`PrimeError`] from [`validate`]; the fds are closed then.
    ///
    /// # Safety
    ///
    /// `raw` must be what a successful `vaExportSurfaceHandle` just wrote, so that each
    /// non-negative fd among its first `num_objects` objects is open and owned by the caller,
    /// and nothing else will close it.
    pub unsafe fn take(raw: &RawDescriptor, width: u32, height: u32) -> Result<Self, PrimeError> {
        let count = usize::try_from(raw.num_objects).unwrap_or(SLOTS).min(SLOTS);
        let mut fds: Vec<OwnedFd> = Vec::with_capacity(count);
        let mut seen: Vec<c_int> = Vec::with_capacity(count);
        for object in raw.objects.iter().take(count) {
            if object.fd >= 0 && !seen.contains(&object.fd) {
                seen.push(object.fd);
                // SAFETY: the caller promises this fd is open and ours (see `# Safety`), and
                // `seen` makes each fd owned once, so it is closed once.
                fds.push(unsafe { OwnedFd::from_raw_fd(object.fd) });
            }
        }
        let layout = validate(raw, width, height)?;
        Ok(Self { fds, layout })
    }

    #[must_use]
    pub const fn layout(&self) -> &PrimeLayout {
        &self.layout
    }

    /// The DMA-BUF of buffer object `object`, as [`PrimePlane::object`] names it.
    #[must_use]
    pub fn fd(&self, object: usize) -> Option<BorrowedFd<'_>> {
        self.fds.get(object).map(AsFd::as_fd)
    }

    /// Duplicates of every fd, in object order, for a holder that outlives this export's
    /// borrow.
    ///
    /// # Errors
    ///
    /// The `dup` failed, typically because the process is out of descriptors.
    pub fn try_clone_fds(&self) -> std::io::Result<Vec<OwnedFd>> {
        self.fds.iter().map(OwnedFd::try_clone).collect()
    }
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    clippy::range_plus_one
)]
mod tests {
    use super::*;

    const W: u32 = 1280;
    const H: u32 = 720;

    /// What a well-behaved driver exports for a 1280x720 NV12 surface: one object, luma
    /// then chroma, pitch padded to 1536.
    fn good() -> RawDescriptor {
        let mut raw = RawDescriptor {
            fourcc: NV12,
            width: W,
            height: H,
            num_objects: 1,
            num_layers: 1,
            ..RawDescriptor::default()
        };
        raw.objects[0] = RawObject {
            fd: 7,
            size: 1536 * (736 + 368),
            drm_format_modifier: 0x0200_0000_0001_0000,
        };
        raw.layers[0] = RawLayer {
            drm_format: NV12,
            num_planes: 2,
            object_index: [0, 0, 0, 0],
            offset: [0, 1536 * 736, 0, 0],
            pitch: [1536, 1536, 0, 0],
        };
        raw
    }

    #[test]
    fn the_struct_matches_the_c_layout() {
        // Measured from va/va_drmcommon.h (libva 2.24) with a C compiler.
        assert_eq!(size_of::<RawDescriptor>(), 312);
        assert_eq!(align_of::<RawDescriptor>(), 8);
        assert_eq!(std::mem::offset_of!(RawDescriptor, num_layers), 80);
        assert_eq!(std::mem::offset_of!(RawDescriptor, layers), 84);
    }

    #[test]
    fn a_well_formed_export_is_accepted() {
        let layout = validate(&good(), W, H).unwrap();
        assert_eq!(layout.modifier, 0x0200_0000_0001_0000);
        assert_eq!(layout.drm_format, NV12);
        assert_eq!(
            layout.planes[0],
            PrimePlane {
                object: 0,
                offset: 0,
                pitch: 1536
            }
        );
        assert_eq!(
            layout.planes[1],
            PrimePlane {
                object: 0,
                offset: 1536 * 736,
                pitch: 1536
            }
        );
    }

    fn refused(edit: impl FnOnce(&mut RawDescriptor)) -> PrimeError {
        let mut raw = good();
        edit(&mut raw);
        validate(&raw, W, H).unwrap_err()
    }

    #[test]
    fn counts_out_of_range_are_refused() {
        assert_eq!(refused(|r| r.num_objects = 0), PrimeError::ObjectCount(0));
        assert_eq!(refused(|r| r.num_objects = 5), PrimeError::ObjectCount(5));
        assert_eq!(
            refused(|r| r.num_objects = u32::MAX),
            PrimeError::ObjectCount(u32::MAX)
        );
        assert_eq!(refused(|r| r.num_layers = 2), PrimeError::LayerCount(2));
        assert_eq!(
            refused(|r| r.layers[0].num_planes = 3),
            PrimeError::PlaneCount(3)
        );
    }

    #[test]
    fn formats_other_than_nv12_are_refused() {
        let p010 = u32::from_le_bytes(*b"P010");
        assert_eq!(refused(|r| r.fourcc = p010), PrimeError::Fourcc(p010));
        assert_eq!(
            refused(|r| r.layers[0].drm_format = p010),
            PrimeError::LayerFormat(p010)
        );
    }

    #[test]
    fn a_size_other_than_the_surface_is_refused() {
        assert!(matches!(
            refused(|r| r.height = 1088),
            PrimeError::Size { .. }
        ));
        assert!(matches!(
            validate(&good(), 0, 0),
            Err(PrimeError::Size { .. })
        ));
    }

    #[test]
    fn bad_fds_are_refused() {
        assert_eq!(
            refused(|r| r.objects[0].fd = -1),
            PrimeError::NegativeFd { object: 0 }
        );
        let twice = refused(|r| {
            r.num_objects = 2;
            r.objects[1] = r.objects[0];
        });
        assert_eq!(twice, PrimeError::DuplicateFd { object: 1 });
        assert_eq!(
            refused(|r| r.objects[0].size = 0),
            PrimeError::UnknownObjectSize { object: 0 }
        );
    }

    #[test]
    fn a_plane_naming_a_missing_object_is_refused() {
        assert_eq!(
            refused(|r| r.layers[0].object_index[1] = 1),
            PrimeError::ObjectIndex {
                plane: 1,
                object: 1
            }
        );
        assert_eq!(
            refused(|r| r.layers[0].object_index[0] = u32::MAX),
            PrimeError::ObjectIndex {
                plane: 0,
                object: u32::MAX
            }
        );
    }

    #[test]
    fn a_pitch_shorter_than_a_row_is_refused() {
        assert_eq!(
            refused(|r| r.layers[0].pitch[0] = W - 1),
            PrimeError::PitchTooSmall {
                plane: 0,
                pitch: W - 1,
                row: W
            }
        );
    }

    #[test]
    fn a_plane_past_its_object_is_refused() {
        assert!(matches!(
            refused(|r| r.layers[0].offset[1] = 1536 * (736 + 368) - 100),
            PrimeError::PlaneOutsideObject { plane: 1, .. }
        ));
        assert!(matches!(
            refused(|r| r.layers[0].pitch[0] = u32::MAX),
            PrimeError::PlaneOutsideObject { plane: 0, .. }
        ));
    }

    #[test]
    fn planes_with_different_modifiers_are_refused() {
        let mixed = refused(|r| {
            r.num_objects = 2;
            r.objects[1] = RawObject {
                fd: 8,
                ..r.objects[0]
            };
            r.objects[1].drm_format_modifier = 0;
            r.layers[0].object_index[1] = 1;
            r.layers[0].offset[1] = 0;
        });
        assert_eq!(mixed, PrimeError::MixedModifiers);
    }

    #[test]
    fn planes_may_live_in_separate_objects() {
        let mut raw = good();
        raw.num_objects = 2;
        raw.objects[1] = RawObject {
            fd: 8,
            ..raw.objects[0]
        };
        raw.layers[0].object_index[1] = 1;
        raw.layers[0].offset[1] = 0;
        assert_eq!(validate(&raw, W, H).unwrap().planes[1].object, 1);
    }

    #[test]
    fn an_odd_size_rounds_chroma_up() {
        let mut raw = good();
        raw.width = 641;
        raw.height = 361;
        // Chroma of a 641-wide picture holds 321 pairs: 642 bytes a row, 181 rows.
        raw.layers[0].pitch = [641, 642, 0, 0];
        raw.layers[0].offset = [0, 641 * 361, 0, 0];
        raw.objects[0].size = 641 * 361 + 642 * 180 + 642;
        assert!(validate(&raw, 641, 361).is_ok());
        raw.objects[0].size -= 1;
        assert!(matches!(
            validate(&raw, 641, 361),
            Err(PrimeError::PlaneOutsideObject { plane: 1, .. })
        ));
    }

    /// A small, seeded generator, so a failure names the seed that reproduces it.
    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        /// Mostly edge values, which is where bounds checks break.
        fn value(&mut self) -> u32 {
            let edges = [
                0,
                1,
                2,
                3,
                4,
                5,
                641,
                720,
                1280,
                1536,
                1088,
                u32::MAX,
                u32::MAX - 1,
                1 << 31,
            ];
            let pick = self.next();
            let index = usize::try_from(pick % 16).unwrap();
            edges
                .get(index)
                .copied()
                .unwrap_or_else(|| u32::try_from(pick >> 32).unwrap())
        }
    }

    /// Recompute, in wide arithmetic and from the raw struct, that an accepted layout is in bounds.
    fn in_bounds(raw: &RawDescriptor, layout: &PrimeLayout) -> bool {
        let rows = [
            u128::from(layout.height),
            u128::from(layout.height.div_ceil(2)),
        ];
        let row = [
            u128::from(layout.width),
            u128::from(layout.width.div_ceil(2) * 2),
        ];
        layout
            .planes
            .iter()
            .zip(rows)
            .zip(row)
            .all(|((plane, rows), row)| {
                let object = &raw.objects[plane.object];
                let end = u128::from(plane.offset) + (rows - 1) * u128::from(plane.pitch) + row;
                plane.object < usize::try_from(raw.num_objects).unwrap()
                    && object.fd >= 0
                    && u128::from(plane.pitch) >= row
                    && end <= u128::from(object.size)
            })
    }

    /// The fuzz target for [`validate`]: random edits to a good export, many times, from a
    /// fixed seed. Whatever is accepted must be in bounds, and nothing may panic.
    #[test]
    fn random_exports_are_refused_or_in_bounds() {
        let mut random = XorShift(0x9e37_79b9_7f4a_7c15);
        let mut accepted = 0_u32;
        for _ in 0..200_000 {
            let mut raw = good();
            for _ in 0..1 + random.next() % 4 {
                let v = random.value();
                let slot = usize::try_from(random.next() % 4).unwrap();
                match random.next() % 12 {
                    0 => raw.num_objects = v,
                    1 => raw.num_layers = v,
                    2 => raw.layers[0].num_planes = v,
                    3 => raw.layers[0].object_index[slot] = v,
                    4 => raw.layers[0].offset[slot] = v,
                    5 => raw.layers[0].pitch[slot] = v,
                    6 => raw.objects[slot].size = v,
                    7 => raw.objects[slot].fd = c_int::from_ne_bytes(v.to_ne_bytes()),
                    8 => raw.objects[slot].drm_format_modifier = u64::from(v),
                    9 => raw.width = v,
                    10 => raw.height = v,
                    _ => raw.objects[slot] = raw.objects[0],
                }
            }
            if let Ok(layout) = validate(&raw, raw.width, raw.height) {
                assert!(
                    in_bounds(&raw, &layout),
                    "accepted an export out of bounds: {raw:?}"
                );
                accepted += 1;
            }
        }
        assert!(
            accepted > 1_000,
            "the fuzzing should reach accepted exports too, got {accepted}"
        );
    }
}
