//! Where the person is in a frame, as a segmenter sees it.

/// How sure a segmenter is, pixel by pixel, that each part of a frame is the person: 255 is
/// the person, 0 the background.
///
/// It is usually far smaller than the frame (256 x 144, say)
/// and covers all of it; the compositor stretches it to fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

impl Mask {
    /// A mask of `width` x `height`, row by row with no padding.
    ///
    /// # Errors
    ///
    /// Returns `None` if either side is zero or `alpha` does not hold exactly one byte per
    /// pixel: a mask that disagrees with its size cannot say where anything is.
    #[must_use]
    pub fn new(width: u32, height: u32, alpha: Vec<u8>) -> Option<Self> {
        Self::from_parts(
            usize::try_from(width).ok()?,
            usize::try_from(height).ok()?,
            alpha,
        )
    }

    /// [`Mask::new`], for sizes already in pixels.
    pub(crate) fn from_parts(width: usize, height: usize, alpha: Vec<u8>) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        (width.checked_mul(height)? == alpha.len()).then_some(Self {
            width,
            height,
            alpha,
        })
    }

    /// A mask that says the same everywhere.
    #[must_use]
    pub fn filled(width: u32, height: u32, alpha: u8) -> Option<Self> {
        let pixels = usize::try_from(width)
            .ok()?
            .checked_mul(usize::try_from(height).ok()?)?;
        Self::new(width, height, vec![alpha; pixels])
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// One byte per pixel, row by row.
    #[must_use]
    pub fn alpha(&self) -> &[u8] {
        &self.alpha
    }
}

#[cfg(test)]
mod tests {
    use super::Mask;

    #[test]
    fn a_mask_must_hold_one_byte_per_pixel() {
        assert!(Mask::new(2, 2, vec![0; 4]).is_some());
        assert!(Mask::new(2, 2, vec![0; 3]).is_none());
        assert!(Mask::new(0, 2, Vec::new()).is_none());
        assert_eq!(
            Mask::filled(3, 2, 7).map(|m| m.alpha().to_vec()),
            Some(vec![7; 6])
        );
    }
}
