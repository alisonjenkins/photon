//! Opens a link outside Photon: the system browser or mail app on the desktop, a new tab in
//! the browser build. Every GUI opens links the same way through [`open_external`].
//!
//! Only call it with a link the core has classified (`LinksApi::classify_link`), which refuses
//! unsafe schemes.

/// Opens one link outside Photon. Tests swap in one that only records.
pub type OpenExternal = dyn Fn(&str) -> std::io::Result<()> + Send + Sync;

/// Opens `href` in the system browser or mail app, without waiting for it.
///
/// # Errors
///
/// When the desktop has no app for the link or refuses to start it.
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn open_external(href: &str) -> std::io::Result<()> {
    open::that_detached(href)
}

/// Opens the web page `href` in the phone's browser, without waiting for it.
///
/// # Errors
///
/// When `href` is no web page, or no browser takes it.
#[cfg(target_os = "android")]
pub fn open_external(href: &str) -> std::io::Result<()> {
    photon_core::runtime::open_in_browser(href)
}

/// Opens `href` in a new tab, with no way back to this page.
///
/// # Errors
///
/// When there is no browser window or it refuses to open the tab.
#[cfg(target_arch = "wasm32")]
pub fn open_external(href: &str) -> std::io::Result<()> {
    let window = web_sys::window().ok_or_else(|| std::io::Error::other("no browser window"))?;
    window
        .open_with_url_and_target_and_features(href, "_blank", "noopener,noreferrer")
        .map(|_| ())
        .map_err(|_| std::io::Error::other("the browser refused to open the link"))
}
