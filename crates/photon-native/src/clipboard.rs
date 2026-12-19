//! Reading a picture off the clipboard to attach, as Discord and Slack do with Ctrl+V.
//!
//! Every GUI reads the same way: the desktop through `arboard` (pure Rust: the Wayland
//! data-control protocol, or X11) on a blocking thread, since a large screenshot takes a moment
//! to encode as PNG; the browser through the page's async Clipboard API. A picture comes back
//! as the file to upload and a small preview the GUI turns into its own texture.

use photon_api::media::{Picture, format_size};
use photon_core::client_port::ClientPortError;

/// The preview's longest side, in pixels. Small, so a pasted 4K screenshot does not keep a
/// full-size texture around while it waits to be sent.
pub const PREVIEW_SIDE: u32 = 240;

/// What a picture read from the clipboard is called: Discord's and Slack's name for it.
pub const PASTED_NAME: &str = "image.png";

/// A picture taken off the clipboard, ready to upload.
#[derive(Clone, PartialEq, Eq)]
pub struct PastedImage {
    pub filename: String,
    /// The file to upload: PNG for the desktop's clipboard pixels, the original file in the
    /// browser.
    pub bytes: Vec<u8>,
    /// A small copy to show before sending; `None` when the bytes do not decode here.
    pub preview: Option<Picture>,
}

// The bytes stay out of logs.
impl std::fmt::Debug for PastedImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PastedImage")
            .field("filename", &self.filename)
            .field("bytes", &self.bytes.len())
            .field("preview", &self.preview)
            .finish()
    }
}

fn failed(error: impl std::error::Error + Send + Sync + 'static) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Pasting a picture",
        source: Box::new(error),
    }
}

fn too_large(filename: &str, limit: u64) -> ClientPortError {
    ClientPortError::FileTooLarge {
        filename: filename.to_owned(),
        limit_mib: limit / (1024 * 1024),
    }
}

/// A decoded picture as the preview every GUI draws.
fn preview_of(picture: &image::DynamicImage) -> Picture {
    let small = picture.thumbnail(PREVIEW_SIDE, PREVIEW_SIDE).into_rgba8();
    let (width, height) = small.dimensions();
    Picture {
        width,
        height,
        rgba: small.into_raw().into(),
    }
}

/// Clipboard pixels (packed RGBA, row by row) as a PNG to upload, with a preview.
///
/// # Errors
/// [`ClientPortError::Failed`] when `rgba` does not fill `width` by `height`, or the PNG
/// cannot be written; [`ClientPortError::FileTooLarge`] when the PNG is over `limit` bytes.
pub fn from_rgba(
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    limit: u64,
) -> Result<PastedImage, ClientPortError> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let pixels = image::RgbaImage::from_raw(width, height, rgba).ok_or_else(|| {
        failed(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the clipboard's pixels do not fill the picture",
        ))
    })?;
    let mut bytes = Vec::new();
    // Fast: a screenshot is mostly flat colour and still packs well, and the user is waiting.
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(&pixels, width, height, image::ExtendedColorType::Rgba8)
        .map_err(failed)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(too_large(PASTED_NAME, limit));
    }
    Ok(PastedImage {
        filename: PASTED_NAME.to_owned(),
        bytes,
        preview: Some(preview_of(&image::DynamicImage::ImageRgba8(pixels))),
    })
}

/// A picture file pasted in the browser, as it is, with a preview when it decodes.
///
/// # Errors
/// [`ClientPortError::FileTooLarge`] when `bytes` is over `limit`.
pub fn from_file(name: &str, bytes: Vec<u8>, limit: u64) -> Result<PastedImage, ClientPortError> {
    let filename = if name.is_empty() { PASTED_NAME } else { name };
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(too_large(filename, limit));
    }
    let preview = photon_core::picture::decode_within(&bytes, PREVIEW_SIDE)
        .ok()
        .map(|picture| preview_of(&picture));
    Ok(PastedImage {
        filename: filename.to_owned(),
        bytes,
        preview,
    })
}

/// The preview's line: the file's name, its size, and the keys that act on it.
#[must_use]
pub fn attachment_label(image: &PastedImage) -> String {
    let size = u64::try_from(image.bytes.len()).unwrap_or(u64::MAX);
    format!(
        "{} \u{b7} {} \u{b7} Enter to send, Esc to remove",
        image.filename,
        format_size(size)
    )
}

/// The clipboard's picture: `Ok(None)` when it holds none (text, files, or nothing).
///
/// # Errors
/// [`ClientPortError`] when the clipboard cannot be read, or its picture is over `limit`.
#[cfg(not(target_arch = "wasm32"))]
pub async fn read_clipboard(limit: u64) -> Result<Option<PastedImage>, ClientPortError> {
    tokio::task::spawn_blocking(move || read_system_clipboard(limit))
        .await
        .map_err(failed)?
}

#[cfg(not(target_arch = "wasm32"))]
#[tracing::instrument(name = "paste.read_clipboard", skip_all)]
fn read_system_clipboard(limit: u64) -> Result<Option<PastedImage>, ClientPortError> {
    let mut clipboard = arboard::Clipboard::new().map_err(failed)?;
    let image = match clipboard.get_image() {
        Ok(image) => image,
        // Text, files, or nothing: not a picture.
        Err(arboard::Error::ContentNotAvailable) => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    let width = u32::try_from(image.width).map_err(failed)?;
    let height = u32::try_from(image.height).map_err(failed)?;
    tracing::debug!(width, height, "picture on the clipboard");
    from_rgba(width, height, image.bytes.into_owned(), limit).map(Some)
}

/// The page's clipboard picture, through the async Clipboard API. The browser may ask the
/// user first; a refusal attaches nothing.
///
/// # Errors
/// [`ClientPortError`] when the picture cannot be read, or is over `limit`.
#[cfg(target_arch = "wasm32")]
pub async fn read_clipboard(limit: u64) -> Result<Option<PastedImage>, ClientPortError> {
    use wasm_bindgen::JsCast;
    use wasm_bindgen_futures::JsFuture;

    #[allow(clippy::needless_pass_by_value, reason = "used with map_err")]
    fn js_failed(value: wasm_bindgen::JsValue) -> ClientPortError {
        failed(std::io::Error::other(format!("{value:?}")))
    }

    let Some(window) = web_sys::window() else {
        return Ok(None);
    };
    let Ok(items) = JsFuture::from(window.navigator().clipboard().read()).await else {
        tracing::debug!("the page may not read the clipboard");
        return Ok(None);
    };
    let Ok(items) = items.dyn_into::<js_sys::Array>() else {
        return Ok(None);
    };
    for item in items.iter() {
        let Ok(item) = item.dyn_into::<web_sys::ClipboardItem>() else {
            continue;
        };
        let Some(kind) = item
            .types()
            .iter()
            .filter_map(|kind| kind.as_string())
            .find(|kind| kind.starts_with("image/"))
        else {
            continue;
        };
        let blob = JsFuture::from(item.get_type(&kind))
            .await
            .map_err(js_failed)?
            .dyn_into::<web_sys::Blob>()
            .map_err(js_failed)?;
        let name = format!("image.{}", extension(&kind));
        #[allow(
            clippy::as_conversions,
            clippy::cast_precision_loss,
            reason = "a blob's size is an f64 in the browser"
        )]
        if blob.size() > limit as f64 {
            return Err(too_large(&name, limit));
        }
        let buffer = JsFuture::from(blob.array_buffer())
            .await
            .map_err(js_failed)?;
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        return from_file(&name, bytes, limit).map(Some);
    }
    Ok(None)
}

/// The file extension for a picture's media type, such as "png" for `image/png`.
#[must_use]
pub fn extension(kind: &str) -> &str {
    match kind {
        "image/jpeg" => "jpg",
        "image/svg+xml" => "svg",
        other => other.strip_prefix("image/").unwrap_or("png"),
    }
}
