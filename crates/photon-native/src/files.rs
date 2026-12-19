//! Choosing a file to attach, through the desktop portal.
//!
//! Any front end asks for one file and gets its name and bytes, or `None` when the chooser is
//! closed without a file. The portal is Linux only; elsewhere the answer is "unsupported".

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

/// Ask the desktop portal for one file and read it. `Ok(None)` when the chooser is closed
/// without a file.
///
/// # Errors
/// [`ClientPortError`] when the portal fails, the file is not local, or it is over
/// [`MAX_ATTACH_BYTES`].
#[cfg(target_os = "linux")]
pub async fn choose_file() -> Result<Option<ChosenFile>, ClientPortError> {
    use ashpd::desktop::ResponseError;
    use ashpd::desktop::file_chooser::SelectedFiles;

    let request = SelectedFiles::open_file()
        .title("Attach a file")
        .accept_label("Attach")
        .modal(true)
        .multiple(false)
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
    let path = path_from_uri(uri.as_str()).ok_or_else(|| {
        failed(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!("the chooser returned {uri}, which is not a local file"),
        ))
    })?;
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
