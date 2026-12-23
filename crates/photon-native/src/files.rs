//! Choosing a file to attach, through the desktop portal; and where saved files go and what
//! opens them.
//!
//! Any front end asks for one file and gets its name and bytes, or `None` when the chooser is
//! closed without a file. The portal is Linux only; elsewhere the answer is "unsupported".
//! [`downloads_dir`] and [`open_with_desktop`] are what each GUI hands the core's
//! `use_downloads`, so every GUI saves to the same folder and opens files the same way.

use photon_core::client_port::ClientPortError;
#[cfg(target_os = "linux")]
use photon_core::file_uri::path_from_uri;

/// The largest file the chooser will attach. Matrix servers commonly refuse uploads past
/// 50 to 100 MiB, and the whole file is held in memory while it is sent.
pub const MAX_ATTACH_BYTES: u64 = 100 * 1024 * 1024;

/// A chosen file, read into memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenFile {
    pub filename: String,
    pub bytes: Vec<u8>,
}

#[cfg(target_os = "linux")]
fn failed(error: impl std::error::Error + Send + Sync + 'static) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Attaching a file",
        source: Box::new(error),
    }
}

/// Ask the desktop portal for one local file, of the `kinds` given if any. `Ok(None)` when the
/// chooser is closed without a file.
#[cfg(target_os = "linux")]
pub(crate) async fn ask_for_file(
    title: &str,
    accept: &str,
    kinds: Option<ashpd::desktop::file_chooser::FileFilter>,
) -> Result<Option<std::path::PathBuf>, ClientPortError> {
    use ashpd::desktop::ResponseError;
    use ashpd::desktop::file_chooser::SelectedFiles;

    let request = SelectedFiles::open_file()
        .title(title)
        .accept_label(accept)
        .modal(true)
        .multiple(false)
        .filters(kinds)
        .send()
        .await
        .map_err(failed)?;
    let files = match request.response() {
        Ok(files) => files,
        Err(ashpd::Error::Response(ResponseError::Cancelled)) => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    let Some(uri) = files.uris().first() else {
        return Ok(None);
    };
    path_from_uri(uri.as_str()).map(Some).ok_or_else(|| {
        failed(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("the chooser returned {uri}, which is not a local file"),
        ))
    })
}

/// Ask the desktop portal for one file and read it. `Ok(None)` when the chooser is closed
/// without a file.
///
/// # Errors
/// [`ClientPortError`] when the portal fails, the file is not local, or it is over
/// [`MAX_ATTACH_BYTES`].
#[cfg(target_os = "linux")]
pub async fn choose_file() -> Result<Option<ChosenFile>, ClientPortError> {
    let Some(path) = ask_for_file("Attach a file", "Attach", None).await? else {
        return Ok(None);
    };
    let filename = path.file_name().map_or_else(
        || "file".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    let size = tokio::fs::metadata(&path).await.map_err(failed)?.len();
    if size > MAX_ATTACH_BYTES {
        return Err(ClientPortError::FileTooLarge {
            filename,
            limit_mib: MAX_ATTACH_BYTES / (1024 * 1024),
        });
    }
    let bytes = tokio::fs::read(&path).await.map_err(failed)?;
    Ok(Some(ChosenFile { filename, bytes }))
}

/// This target has no file chooser.
///
/// # Errors
/// Always [`ClientPortError::Unsupported`].
#[cfg(not(target_os = "linux"))]
#[allow(clippy::unused_async, reason = "same shape as the portal chooser")]
pub async fn choose_file() -> Result<Option<ChosenFile>, ClientPortError> {
    Err(ClientPortError::Unsupported {
        operation: "Attaching a file",
    })
}

/// The folder saved files go in: the desktop's Downloads folder, or `~/Downloads`.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn downloads_dir() -> Option<std::path::PathBuf> {
    dirs::download_dir().or_else(|| dirs::home_dir().map(|home| home.join("Downloads")))
}

/// A browser has no folder to save to.
#[cfg(target_arch = "wasm32")]
#[must_use]
pub const fn downloads_dir() -> Option<std::path::PathBuf> {
    None
}

/// Open a saved file with the desktop's default app, without waiting for it.
///
/// # Errors
/// The desktop's error when it could not start an app; always an error in a browser.
#[cfg(not(target_arch = "wasm32"))]
pub fn open_with_desktop(path: &std::path::Path) -> std::io::Result<()> {
    open::that_detached(path)
}

/// A browser cannot open a saved file.
///
/// # Errors
/// Always [`std::io::ErrorKind::Unsupported`].
#[cfg(target_arch = "wasm32")]
pub fn open_with_desktop(_path: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "opening files is not available in the browser",
    ))
}
