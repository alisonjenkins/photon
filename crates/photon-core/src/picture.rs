//! Turning a downloaded picture's bytes into pixels a GUI can upload, within limits.
//!
//! Remote pictures are untrusted: a small file can claim a huge size, so every decode runs
//! under a memory cap, and a decoded picture is shrunk to the longest side the caller will
//! draw. The pixels come back as a [`DynamicImage`] so each GUI converts them to its own
//! texture type.

use std::io::Cursor;

pub use image::DynamicImage;

/// The most memory one decode may take. Stops a small file that claims a huge size.
pub const MAX_DECODE_BYTES: u64 = 64 * 1024 * 1024;

/// Why bytes are not a picture.
#[derive(Debug, thiserror::Error)]
pub enum DecodeError {
    #[error("reading the picture's format: {0}")]
    Format(#[from] std::io::Error),
    #[error("decoding the picture: {0}")]
    Decode(#[from] image::ImageError),
}

/// Decode `bytes` into a picture no wider or taller than `max_side`, keeping its shape.
///
/// # Errors
/// [`DecodeError`] when the bytes are not PNG, JPEG, WebP or GIF, are damaged, or need more
/// than [`MAX_DECODE_BYTES`] to decode.
pub fn decode_within(bytes: &[u8], max_side: u32) -> Result<DynamicImage, DecodeError> {
    decode_bounded(bytes, max_side, MAX_DECODE_BYTES)
}

/// [`decode_within`] with `max_bytes` of memory to decode in place of [`MAX_DECODE_BYTES`].
///
/// # Errors
/// As [`decode_within`].
pub fn decode_bounded(
    bytes: &[u8],
    max_side: u32,
    max_bytes: u64,
) -> Result<DynamicImage, DecodeError> {
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(max_bytes);
    reader.limits(limits);
    let decoded = reader.decode()?;
    Ok(
        if decoded.width() > max_side || decoded.height() > max_side {
            decoded.thumbnail(max_side, max_side)
        } else {
            decoded
        },
    )
}
