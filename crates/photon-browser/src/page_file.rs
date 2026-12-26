//! Files served beside the page, such as the fonts a browser build ships.

use js_sys::Uint8Array;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::Response;

/// Why a file beside the page could not be read. The payload is the browser's error value.
#[derive(Debug, thiserror::Error)]
pub enum PageFileError {
    #[error("no window is available to read a file")]
    NoWindow,
    #[error("the request failed: {0:?}")]
    Request(JsValue),
    #[error("the server answered {0}")]
    Status(u16),
}

/// The bytes of the file at `path`, which is relative to the page.
///
/// # Errors
/// [`PageFileError`] when the request fails or the server has no such file.
pub async fn read(path: &str) -> Result<Vec<u8>, PageFileError> {
    let window = web_sys::window().ok_or(PageFileError::NoWindow)?;
    let response = JsFuture::from(window.fetch_with_str(path))
        .await
        .map_err(PageFileError::Request)?
        .dyn_into::<Response>()
        .map_err(PageFileError::Request)?;
    if !response.ok() {
        return Err(PageFileError::Status(response.status()));
    }
    let body = response.array_buffer().map_err(PageFileError::Request)?;
    let bytes = JsFuture::from(body).await.map_err(PageFileError::Request)?;
    Ok(Uint8Array::new(&bytes).to_vec())
}
