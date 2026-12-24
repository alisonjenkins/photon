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

#[cfg(test)]
mod tests;
