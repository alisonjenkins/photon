//! Choosing a file to attach, through the desktop's chooser; and where saved files go and what
//! opens them.
//!
//! Any front end asks for one file and gets its name and bytes, or `None` when the chooser is
//! closed without a file. Linux asks through the desktop portal, Windows opens its own dialog,
//! and a page has the browser's own chooser (`page_files.rs`); elsewhere the answer is
//! "unsupported".
//! [`downloads_dir`] and [`open_with_desktop`] are what each GUI hands the core's
//! `use_downloads`, so every GUI saves to the same folder and opens files the same way.

#[cfg(not(target_arch = "wasm32"))]
use std::path::Path;
use std::path::PathBuf;

#[cfg(not(target_arch = "wasm32"))]
use photon_core::client_port::ClientPortError;
#[cfg(target_os = "linux")]
use photon_core::file_uri::path_from_uri;
#[cfg(not(target_arch = "wasm32"))]
use photon_text::tr;

#[cfg(target_arch = "wasm32")]
pub use crate::page_files::{
    Drops, choose_file, choose_files, find_file, find_file_of_any_size, read_file,
};

/// The largest file the chooser will attach. Matrix servers commonly refuse uploads past
/// 50 to 100 MiB, and the whole file is held in memory while it is sent.
pub const MAX_ATTACH_BYTES: u64 = 100 * 1024 * 1024;

/// A chosen file, read into memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenFile {
    pub filename: String,
    pub bytes: Vec<u8>,
}

#[cfg(not(target_arch = "wasm32"))]
fn failed(error: impl std::error::Error + Send + Sync + 'static) -> ClientPortError {
    ClientPortError::Failed {
        operation: tr!("Attaching a file"),
        source: Box::new(error),
    }
}

/// Ask the desktop's chooser for one file and read it. `Ok(None)` when the chooser is closed
/// without a file.
///
/// # Errors
/// [`ClientPortError`] when the chooser fails, the file is not local, or it is over
/// [`MAX_ATTACH_BYTES`].
#[cfg(not(target_arch = "wasm32"))]
pub async fn choose_file() -> Result<Option<ChosenFile>, ClientPortError> {
    let Some(path) = ask_for_file(tr!("Attach a file"), tr!("Attach"), None).await? else {
        return Ok(None);
    };
    read_file(path).await.map(Some)
}

/// Ask the desktop's chooser for any number of files: where they are, or none when the chooser is
/// closed.
///
/// # Errors
/// [`ClientPortError`] when the chooser fails or a file is not local.
#[cfg(not(target_arch = "wasm32"))]
pub async fn choose_files() -> Result<Vec<PathBuf>, ClientPortError> {
    ask_desktop(tr!("Attach files"), tr!("Attach"), true, None).await
}

/// Ask the desktop's chooser for one local file, of the `kinds` given if any. `Ok(None)` when
/// the chooser is closed without a file.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) async fn ask_for_file(
    title: &str,
    accept: &str,
    kinds: Option<FileKinds>,
) -> Result<Option<PathBuf>, ClientPortError> {
    let files = ask_desktop(title, accept, false, kinds).await?;
    Ok(files.into_iter().next())
}

/// The kinds of file a chooser offers.
#[cfg(not(target_arch = "wasm32"))]
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "only the portal asks by MIME type")
)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct FileKinds {
    /// What the chooser calls them.
    pub name: &'static str,
    pub mime_types: &'static [&'static str],
    /// Without the dot.
    pub extensions: &'static [&'static str],
}

#[cfg(target_os = "linux")]
async fn ask_desktop(
    title: &str,
    accept: &str,
    several: bool,
    kinds: Option<FileKinds>,
) -> Result<Vec<PathBuf>, ClientPortError> {
    use ashpd::desktop::ResponseError;
    use ashpd::desktop::file_chooser::{FileFilter, SelectedFiles};

    let filter = kinds.map(|kinds| {
        let named = FileFilter::new(kinds.name);
        let typed = kinds.mime_types.iter().copied().fold(named, FileFilter::mimetype);
        kinds
            .extensions
            .iter()
            .fold(typed, |filter, ending| filter.glob(&format!("*.{ending}")))
    });
    let request = SelectedFiles::open_file()
        .title(title)
        .accept_label(accept)
        .modal(true)
        .multiple(several)
        .filters(filter)
        .send()
        .await
        .map_err(failed)?;
    let files = match request.response() {
        Ok(files) => files,
        Err(ashpd::Error::Response(ResponseError::Cancelled)) => return Ok(Vec::new()),
        Err(error) => return Err(failed(error)),
    };
    files
        .uris()
        .iter()
        .map(|uri| {
            path_from_uri(uri.as_str()).ok_or_else(|| {
                failed(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("the chooser returned {uri}, which is not a local file"),
                ))
            })
        })
        .collect()
}

/// Windows labels the button itself. The dialog runs on a thread of its own, so nothing waits
/// on the caller's.
#[cfg(target_os = "windows")]
async fn ask_desktop(
    title: &str,
    _accept: &str,
    several: bool,
    kinds: Option<FileKinds>,
) -> Result<Vec<PathBuf>, ClientPortError> {
    let mut dialog = rfd::AsyncFileDialog::new().set_title(title);
    if let Some(kinds) = kinds {
        dialog = dialog.add_filter(kinds.name, kinds.extensions);
    }
    let files = if several {
        dialog.pick_files().await.unwrap_or_default()
    } else {
        dialog.pick_file().await.into_iter().collect()
    };
    Ok(files.into_iter().map(PathBuf::from).collect())
}

/// This target has no file chooser.
#[cfg(not(any(target_os = "linux", target_os = "windows", target_arch = "wasm32")))]
#[allow(clippy::unused_async, reason = "same shape as the other choosers")]
async fn ask_desktop(
    _title: &str,
    _accept: &str,
    _several: bool,
    _kinds: Option<FileKinds>,
) -> Result<Vec<PathBuf>, ClientPortError> {
    Err(ClientPortError::Unsupported {
        operation: tr!("Attaching a file"),
    })
}

/// A file on this device that can be attached, not read yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundFile {
    pub path: PathBuf,
    pub filename: String,
    pub bytes: u64,
}

#[cfg(not(target_arch = "wasm32"))]
fn name_of(path: &Path) -> String {
    path.file_name().map_or_else(
        || "file".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// The name and size of the file at `path`, if it can be attached.
///
/// # Errors
/// [`ClientPortError`] when there is no file, it is a folder or a device, or it is over
/// [`MAX_ATTACH_BYTES`].
#[cfg(not(target_arch = "wasm32"))]
pub async fn find_file(path: PathBuf) -> Result<FoundFile, ClientPortError> {
    let found = find_file_of_any_size(path).await?;
    if found.bytes > MAX_ATTACH_BYTES {
        return Err(ClientPortError::FileTooLarge {
            filename: found.filename,
            limit_mib: MAX_ATTACH_BYTES / (1024 * 1024),
        });
    }
    Ok(found)
}

/// The name and size of the file at `path`, however large it is.
///
/// # Errors
/// [`ClientPortError`] when there is no file, or it is a folder or a device.
#[cfg(not(target_arch = "wasm32"))]
pub async fn find_file_of_any_size(path: PathBuf) -> Result<FoundFile, ClientPortError> {
    let filename = name_of(&path);
    let about = tokio::fs::metadata(&path).await.map_err(failed)?;
    if !about.is_file() {
        // Reading a device or a pipe might never end.
        return Err(failed(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("{filename} is not a file"),
        )));
    }
    Ok(FoundFile {
        path,
        filename,
        bytes: about.len(),
    })
}

/// Read the file at `path`.
///
/// # Errors
/// What [`find_file`] refuses, and a file that cannot be read.
#[cfg(not(target_arch = "wasm32"))]
pub async fn read_file(path: PathBuf) -> Result<ChosenFile, ClientPortError> {
    let found = find_file(path).await?;
    let bytes = tokio::fs::read(&found.path).await.map_err(failed)?;
    Ok(ChosenFile {
        filename: found.filename,
        bytes,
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
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
pub fn open_with_desktop(path: &std::path::Path) -> std::io::Result<()> {
    open::that_detached(path)
}

/// Another app cannot read this app's files, so there is nothing to open one with yet.
///
/// # Errors
/// Always.
#[cfg(target_os = "android")]
pub fn open_with_desktop(_path: &std::path::Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// Show the file at `path` in the desktop's file manager, without waiting for it.
///
/// # Errors
/// The error when nothing could be started to do so; always an error in a browser.
#[cfg(target_os = "linux")]
pub fn show_in_folder(path: &Path) -> std::io::Result<()> {
    let path = path.to_owned();
    // Asking may start the file manager first, which takes a moment.
    std::thread::Builder::new()
        .name("show-in-folder".to_owned())
        .spawn(move || {
            let Err(error) = select_in_file_manager(&path) else {
                return;
            };
            tracing::info!(%error, "no file manager to select the file in; opening its folder");
            if let Some(folder) = path.parent()
                && let Err(error) = open_with_desktop(folder)
            {
                tracing::warn!(%error, "the folder of a saved file was not opened");
            }
        })
        .map(drop)
}

/// Ask the desktop's file manager to open the folder of `path` with the file selected
/// (freedesktop's file manager D-Bus interface).
#[cfg(target_os = "linux")]
fn select_in_file_manager(path: &Path) -> zbus::Result<()> {
    let uri = photon_core::file_uri::uri_from_path(path)
        .ok_or_else(|| zbus::Error::Failure("the file has no whole path".to_owned()))?;
    zbus::block_on(async {
        let desktop = zbus::Connection::session().await?;
        desktop
            .call_method(
                Some("org.freedesktop.FileManager1"),
                "/org/freedesktop/FileManager1",
                Some("org.freedesktop.FileManager1"),
                "ShowItems",
                &([uri.as_str()].as_slice(), ""),
            )
            .await
            .map(drop)
    })
}

/// Show the file at `path` in the Finder, without waiting for it.
///
/// # Errors
/// The error when the Finder could not be asked.
#[cfg(target_os = "macos")]
pub fn show_in_folder(path: &Path) -> std::io::Result<()> {
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map(drop)
}

/// Open the folder of the file at `path`, without waiting for it.
///
/// # Errors
/// The desktop's error when it could not open the folder; always an error in a browser.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub fn show_in_folder(path: &std::path::Path) -> std::io::Result<()> {
    path.parent().map_or_else(
        || Err(std::io::Error::from(std::io::ErrorKind::NotFound)),
        open_with_desktop,
    )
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
