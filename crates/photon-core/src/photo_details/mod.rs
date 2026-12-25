//! Removing where and how a photo or video was taken, before it is sent.
//!
//! A phone writes the place, the time and the device into its pictures, in more than one spot:
//! EXIF, XMP, a second picture or a short clip after the first. So a picture keeps what draws it
//! (its pixels, colours and which way up it goes) and loses the rest, rather than this looking
//! for each spot a place can be. Nothing is encoded again, so nothing looks different.

mod boxes;
mod exif;
mod jpeg;
mod png;
mod read;
mod samples;
mod webp;

use std::io::Read;
use std::io::Seek;

/// A picture or video whose details could not be found, so they may still be there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the file is damaged or of an unknown make, so its details could not be removed")]
pub struct Unreadable;

/// `bytes` without the place, time and device they were made with. A video keeps its pictures and
/// sound, and loses its other tracks.
///
/// Knows JPEG, PNG, WebP, HEIC, AVIF, MP4 and MOV by their content, whatever they are called. Any
/// other file comes back as it is.
///
/// # Errors
///
/// [`Unreadable`] for one of those that cannot be followed to its end.
pub fn without_details(mut bytes: Vec<u8>) -> Result<Vec<u8>, Unreadable> {
    if bytes.starts_with(jpeg::START) {
        jpeg::strip(&bytes)
    } else if bytes.starts_with(png::START) {
        png::strip(&bytes)
    } else if webp::is(&bytes) {
        webp::strip(&bytes)
    } else if boxes::is_picture_or_video(&bytes) {
        boxes::strip(&mut bytes)?;
        Ok(bytes)
    } else {
        Ok(bytes)
    }
}

/// What to blank in a file too large to hold, so that it goes without the place, time and
/// device it was made with.
#[derive(Debug, Default)]
pub struct Blanks(boxes::Blanks);

impl Blanks {
    /// Look for the details of `file`. Another file than a picture or a video has none.
    ///
    /// # Errors
    ///
    /// [`Unreadable`] as for [`without_details`], and for a JPEG, PNG or WebP picture, which
    /// would get shorter.
    pub fn find(file: &mut (impl Read + Seek)) -> Result<Self, Unreadable> {
        let mut start = Vec::new();
        file.rewind().map_err(|_| Unreadable)?;
        file.take(16).read_to_end(&mut start).map_err(|_| Unreadable)?;
        if start.starts_with(jpeg::START) || start.starts_with(png::START) || webp::is(&start) {
            Err(Unreadable)
        } else if boxes::is_picture_or_video(&start) {
            boxes::Blanks::find(file).map(Self)
        } else {
            Ok(Self::default())
        }
    }

    /// Blank what of it is in `bytes`, which stand at `at` in the file.
    pub fn lay(&self, at: usize, bytes: &mut [u8]) {
        self.0.lay(at, bytes);
    }
}

#[cfg(test)]
mod tests;
