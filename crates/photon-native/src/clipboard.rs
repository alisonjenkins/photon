//! Reading a picture off the clipboard to attach, as Discord and Slack do with Ctrl+V.
//!
//! Every GUI reads the same way: the desktop through `arboard` (pure Rust: the Wayland
//! data-control protocol, or X11) on a blocking thread, since a large screenshot takes a moment
//! to encode as PNG; the browser through the page's async Clipboard API. A picture comes back
//! as a draft's attachment: the file to upload and a small preview the GUI turns into its
//! own texture.

use std::path::PathBuf;

use photon_api::drafts::DraftAttachment;
use photon_api::encryption::RecoveryKey;
use photon_api::media::Picture;
use photon_core::client_port::ClientPortError;

// The bind macro writes its types without a lifetime; that is its style, not a mistake here.
#[cfg(target_os = "android")]
#[allow(elided_lifetimes_in_paths)]
mod android;

/// The preview's longest side, in pixels. Small, so a pasted 4K screenshot does not keep a
/// full-size texture around while it waits to be sent.
pub const PREVIEW_SIDE: u32 = 240;

/// What a picture read from the clipboard is called: Discord's and Slack's name for it.
pub const PASTED_NAME: &str = "image.png";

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

/// `rgba` (packed, row by row) as a PNG file.
fn png_of(rgba: &[u8], width: u32, height: u32) -> image::ImageResult<Vec<u8>> {
    use image::ImageEncoder;
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};

    let mut bytes = Vec::new();
    // Fast: a screenshot is mostly flat colour and still packs well, and the user is waiting.
    PngEncoder::new_with_quality(&mut bytes, CompressionType::Fast, FilterType::Adaptive)
        .write_image(rgba, width, height, image::ExtendedColorType::Rgba8)?;
    Ok(bytes)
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
) -> Result<DraftAttachment, ClientPortError> {
    let pixels = image::RgbaImage::from_raw(width, height, rgba).ok_or_else(|| {
        failed(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the clipboard's pixels do not fill the picture",
        ))
    })?;
    let bytes = png_of(&pixels, width, height).map_err(failed)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(too_large(PASTED_NAME, limit));
    }
    Ok(DraftAttachment {
        filename: PASTED_NAME.into(),
        bytes: bytes.into(),
        preview: Some(preview_of(&image::DynamicImage::ImageRgba8(pixels))),
    })
}

/// A picture file pasted in the browser, as it is, with a preview when it decodes.
///
/// # Errors
/// [`ClientPortError::FileTooLarge`] when `bytes` is over `limit`.
pub fn from_file(name: &str, bytes: Vec<u8>, limit: u64) -> Result<DraftAttachment, ClientPortError> {
    let filename = if name.is_empty() { PASTED_NAME } else { name };
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > limit {
        return Err(too_large(filename, limit));
    }
    let preview = photon_core::picture::decode_within(&bytes, PREVIEW_SIDE)
        .ok()
        .map(|picture| preview_of(&picture));
    Ok(DraftAttachment {
        filename: filename.into(),
        bytes: bytes.into(),
        preview,
    })
}

/// The clipboard's picture: `Ok(None)` when it holds none (text, files, or nothing).
///
/// # Errors
/// [`ClientPortError`] when the clipboard cannot be read, or its picture is over `limit`.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub async fn read_clipboard(limit: u64) -> Result<Option<DraftAttachment>, ClientPortError> {
    tokio::task::spawn_blocking(move || read_system_clipboard(limit))
        .await
        .map_err(failed)?
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[tracing::instrument(name = "paste.read_clipboard", skip_all)]
fn read_system_clipboard(limit: u64) -> Result<Option<DraftAttachment>, ClientPortError> {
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

/// The clipboard this app last wrote a picture to. X11 asks the app that copied for the
/// picture each time something pastes it, so it stays open.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
static WRITTEN: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);

/// Why a picture was not copied.
fn not_copied(error: impl std::error::Error + Send + Sync + 'static) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Copying a picture",
        source: Box::new(error),
    }
}

/// Put `picture` on the clipboard, for this app and others to paste.
///
/// # Errors
/// [`ClientPortError::Failed`] when the clipboard does not take it.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub async fn write_picture(picture: &Picture) -> Result<(), ClientPortError> {
    let picture = picture.clone();
    tokio::task::spawn_blocking(move || write_system_clipboard(&picture))
        .await
        .map_err(not_copied)?
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[tracing::instrument(name = "copy.write_clipboard", skip_all)]
fn write_system_clipboard(picture: &Picture) -> Result<(), ClientPortError> {
    let image = arboard::ImageData {
        width: usize::try_from(picture.width).map_err(not_copied)?,
        height: usize::try_from(picture.height).map_err(not_copied)?,
        bytes: std::borrow::Cow::Borrowed(&*picture.rgba),
    };
    let mut held = WRITTEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut clipboard = match held.take() {
        Some(clipboard) => clipboard,
        None => arboard::Clipboard::new().map_err(not_copied)?,
    };
    // A clipboard that failed is dropped, so the next copy opens a new one.
    clipboard.set_image(image).map_err(not_copied)?;
    *held = Some(clipboard);
    drop(held);
    Ok(())
}

/// Put `secret` on the clipboard, and ask the programs that keep what was copied to leave it
/// out.
///
/// # Errors
/// [`ClientPortError::Failed`] when the clipboard does not take it.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub async fn write_secret(secret: RecoveryKey) -> Result<(), ClientPortError> {
    tokio::task::spawn_blocking(move || write_system_secret(&secret))
        .await
        .map_err(secret_not_copied)?
}

#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
#[tracing::instrument(name = "copy.write_secret", skip_all)]
fn write_system_secret(secret: &RecoveryKey) -> Result<(), ClientPortError> {
    #[cfg(target_os = "macos")]
    use arboard::SetExtApple as _;
    #[cfg(all(unix, not(target_os = "macos")))]
    use arboard::SetExtLinux as _;
    #[cfg(windows)]
    use arboard::SetExtWindows as _;

    let mut held = WRITTEN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut clipboard = match held.take() {
        Some(clipboard) => clipboard,
        None => arboard::Clipboard::new().map_err(secret_not_copied)?,
    };
    let set = clipboard.set();
    #[cfg(windows)]
    let set = set.exclude_from_monitoring();
    #[cfg(not(windows))]
    let set = set.exclude_from_history();
    set.text(secret.expose()).map_err(secret_not_copied)?;
    *held = Some(clipboard);
    drop(held);
    Ok(())
}

/// Android's clipboard: a picture the system hands out as a `content` URI is read, up to
/// `limit`. Other clips hold no picture.
///
/// # Errors
/// [`ClientPortError::Failed`] when the system does not answer or the stream cannot be read.
#[cfg(target_os = "android")]
pub async fn read_clipboard(limit: u64) -> Result<Option<DraftAttachment>, ClientPortError> {
    let picture = tokio::task::spawn_blocking(move || android::read_picture(limit))
        .await
        .map_err(failed)?
        .map_err(failed)?;
    picture
        .map(|(name, bytes)| from_file(&name, bytes, limit))
        .transpose()
}

/// Android has no way yet to hand another app a picture: that needs a content provider, which
/// Photon does not have.
///
/// # Errors
/// [`ClientPortError::Failed`], always.
#[cfg(target_os = "android")]
#[allow(clippy::unused_async, reason = "same shape as on a desktop")]
pub async fn write_picture(_picture: &Picture) -> Result<(), ClientPortError> {
    Err(not_copied(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "Photon cannot copy a picture on Android yet",
    )))
}

/// Put `secret` on the clipboard, marked sensitive, so Android hides it from previews.
///
/// # Errors
/// [`ClientPortError::Failed`] when the clipboard does not take it.
#[cfg(target_os = "android")]
pub async fn write_secret(secret: RecoveryKey) -> Result<(), ClientPortError> {
    tokio::task::spawn_blocking(move || android::write_secret(&secret))
        .await
        .map_err(secret_not_copied)?
        .map_err(secret_not_copied)
}

/// Put `secret` on the page's clipboard. The browser may refuse, as for a picture.
///
/// # Errors
/// [`ClientPortError::Failed`] when the browser refuses it.
#[cfg(target_arch = "wasm32")]
pub async fn write_secret(secret: RecoveryKey) -> Result<(), ClientPortError> {
    let window = web_sys::window()
        .ok_or_else(|| secret_not_copied(std::io::Error::other("there is no page")))?;
    let written = window.navigator().clipboard().write_text(secret.expose());
    wasm_bindgen_futures::JsFuture::from(written)
        .await
        .map(|_| ())
        .map_err(|error| secret_not_copied(std::io::Error::other(format!("{error:?}"))))
}

/// Why a secret was not copied.
fn secret_not_copied(error: impl std::error::Error + Send + Sync + 'static) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Copying the key",
        source: Box::new(error),
    }
}

/// Put `picture` on the page's clipboard. The browser may refuse, such as when the page is not
/// the one in front.
///
/// # Errors
/// [`ClientPortError::Failed`] when the browser refuses it.
#[cfg(target_arch = "wasm32")]
pub async fn write_picture(picture: &Picture) -> Result<(), ClientPortError> {
    use wasm_bindgen_futures::JsFuture;

    #[allow(clippy::needless_pass_by_value, reason = "used with map_err")]
    fn js_failed(value: wasm_bindgen::JsValue) -> ClientPortError {
        not_copied(std::io::Error::other(format!("{value:?}")))
    }

    let window = web_sys::window()
        .ok_or_else(|| not_copied(std::io::Error::other("there is no page")))?;
    let png = png_of(&picture.rgba, picture.width, picture.height).map_err(not_copied)?;
    let kind = web_sys::BlobPropertyBag::new();
    kind.set_type("image/png");
    let parts = js_sys::Array::of1(&js_sys::Uint8Array::from(png.as_slice()));
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &kind)
        .map_err(js_failed)?;
    let forms = js_sys::Object::new();
    js_sys::Reflect::set(
        &forms,
        &"image/png".into(),
        &js_sys::Promise::resolve(&blob),
    )
    .map_err(js_failed)?;
    let item = web_sys::ClipboardItem::new_with_record_from_str_to_blob_promise(&forms)
        .map_err(js_failed)?;
    JsFuture::from(
        window
            .navigator()
            .clipboard()
            .write(&js_sys::Array::of1(&item)),
    )
    .await
    .map_err(js_failed)?;
    Ok(())
}

/// The files a file manager copied to the clipboard; none when it holds anything else.
///
/// # Errors
/// [`ClientPortError`] when the clipboard cannot be read.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub async fn read_clipboard_files() -> Result<Vec<PathBuf>, ClientPortError> {
    tokio::task::spawn_blocking(|| {
        let mut clipboard = arboard::Clipboard::new().map_err(failed)?;
        match clipboard.get().file_list() {
            Ok(files) => Ok(files),
            Err(arboard::Error::ContentNotAvailable) => Ok(Vec::new()),
            Err(error) => Err(failed(error)),
        }
    })
    .await
    .map_err(failed)?
}

/// A page is not told where copied files are, and Android does not read copied files yet.
///
/// # Errors
/// None; the same shape as on a desktop.
#[cfg(any(target_arch = "wasm32", target_os = "android"))]
#[allow(clippy::unused_async, reason = "same shape as on a desktop")]
pub async fn read_clipboard_files() -> Result<Vec<PathBuf>, ClientPortError> {
    Ok(Vec::new())
}

/// The page's clipboard picture, through the async Clipboard API. The browser may ask the
/// user first; a refusal attaches nothing.
///
/// # Errors
/// [`ClientPortError`] when the picture cannot be read, or is over `limit`.
#[cfg(target_arch = "wasm32")]
pub async fn read_clipboard(limit: u64) -> Result<Option<DraftAttachment>, ClientPortError> {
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
