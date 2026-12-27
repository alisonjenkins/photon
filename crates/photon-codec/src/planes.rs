//! Taking a picture out of a decoder's own memory in one copy.

use photon_types::I420Frame;

/// One plane as a decoder keeps it: its rows are `stride` bytes apart, of which the first
/// ones are the picture.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    pub bytes: &'a [u8],
    pub stride: usize,
}

impl Plane<'_> {
    /// Append the first `width` bytes of each of `rows` rows. `None` if the plane is smaller.
    fn append_to(self, out: &mut Vec<u8>, width: usize, rows: usize) -> Option<()> {
        for row in 0..rows {
            let start = row.checked_mul(self.stride)?;
            out.extend_from_slice(self.bytes.get(start..start.checked_add(width)?)?);
        }
        Some(())
    }
}

/// The Y, U and V planes as a picture without padding, or `None` if they are too small for
/// `width` x `height`.
pub fn packed([y, u, v]: [Plane<'_>; 3], width: u32, height: u32) -> Option<I420Frame> {
    let columns = usize::try_from(width).ok()?;
    let rows = usize::try_from(height).ok()?;
    // An odd side has a chroma sample for its last column or row too.
    let (uv_w, uv_h) = (columns.div_ceil(2), rows.div_ceil(2));
    let bytes = uv_w
        .checked_mul(uv_h)?
        .checked_mul(2)?
        .checked_add(columns.checked_mul(rows)?)?;
    // One allocation, written once: this runs for every picture of every camera.
    let mut data = Vec::with_capacity(bytes);
    y.append_to(&mut data, columns, rows)?;
    u.append_to(&mut data, uv_w, uv_h)?;
    v.append_to(&mut data, uv_w, uv_h)?;
    // Decoders give no time of their own: a picture's comes with its packet, and one made up
    // here would be a second clock that disagrees.
    I420Frame::from_padded(width, height, data, columns, uv_w, 0)
}

#[cfg(test)]
mod tests {
    use super::{Plane, packed};

    const fn plane(bytes: &[u8], stride: usize) -> Plane<'_> {
        Plane { bytes, stride }
    }

    #[test]
    fn padding_is_left_out_and_odd_sides_keep_their_chroma() {
        let y = [1, 2, 3, 0, 4, 5, 6, 0, 7, 8, 9];
        let u = [10, 11, 0, 12, 13];
        let v = [20, 21, 0, 0, 22, 23, 0, 0];
        let picture = packed([plane(&y, 4), plane(&u, 3), plane(&v, 4)], 3, 3)
            .map(|picture| (picture.y_stride(), picture.uv_stride(), picture.into_data()));
        let expected = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 20, 21, 22, 23];
        assert_eq!(picture, Some((3, 2, expected)));
    }

    #[test]
    fn a_plane_that_is_too_small_is_no_picture() {
        let (y, uv) = ([0; 16], [0; 4]);
        for [y_len, u_len, v_len] in [[15, 4, 4], [16, 3, 4], [16, 4, 3]] {
            let planes = [
                plane(y.get(..y_len).unwrap_or_default(), 4),
                plane(uv.get(..u_len).unwrap_or_default(), 2),
                plane(uv.get(..v_len).unwrap_or_default(), 2),
            ];
            assert!(packed(planes, 4, 4).is_none(), "{y_len} {u_len} {v_len}");
        }
    }

    #[test]
    fn a_stride_that_overflows_is_no_picture() {
        let huge = plane(&[0; 16], usize::MAX);
        assert!(packed([huge; 3], 4, 4).is_none());
    }
}
