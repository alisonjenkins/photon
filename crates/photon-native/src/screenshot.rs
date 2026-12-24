//! Taking a picture of the screen to send, through the desktop portal.
//!
//! The desktop shows its own way of choosing a screen, a window or an area, and asks the user
//! before anything is handed over. The desktop also writes the picture where it keeps
//! screenshots; that file is the user's, and stays. The portal is Linux only: [`AVAILABLE`]
//! says whether a GUI should offer this at all.

use photon_api::drafts::DraftAttachment;
use photon_core::client_port::ClientPortError;

/// Whether this platform can take one.
pub const AVAILABLE: bool = cfg!(target_os = "linux");

/// What the picture is called when it is sent. The desktop's own name says when it was taken
/// and in which language the desktop is.
#[cfg(target_os = "linux")]
const NAME: &str = "screenshot.png";

#[cfg(target_os = "linux")]
fn failed(error: impl std::error::Error + Send + Sync + 'static) -> ClientPortError {
    ClientPortError::Failed {
        operation: "Taking a screenshot",
        source: Box::new(error),
    }
}

/// Ask the desktop for a picture of the screen, or a part the user picks, as an attachment.
/// `Ok(None)` when the user closes it without one.
///
/// # Errors
/// [`ClientPortError`] when the desktop has no way to take one, refuses, or the picture is
/// over `limit` bytes.
#[cfg(target_os = "linux")]
#[tracing::instrument(name = "screenshot.take", skip_all)]
pub async fn take_screenshot(limit: u64) -> Result<Option<DraftAttachment>, ClientPortError> {
    let taken = match ask_portal(true).await {
        // Some desktops have no way to pick an area, and fail instead of taking the whole
        // screen.
        Err(error) if !is_no(&error) => {
            tracing::info!(%error, "the desktop cannot ask what to take; taking the screen");
            ask_portal(false).await
        }
        taken => taken,
    };
    let uri = match taken {
        Ok(uri) => uri,
        Err(error) if is_no(&error) => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    let path = photon_core::file_uri::path_from_uri(&uri).ok_or_else(|| {
        failed(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the desktop did not hand over a local file",
        ))
    })?;
    let file = crate::files::read_file(path).await?;
    // Decoding a big screen for the preview takes a moment.
    tokio::task::spawn_blocking(move || crate::clipboard::from_file(NAME, file.bytes, limit))
        .await
        .map_err(failed)?
        .map(Some)
}

/// Whether the user said no.
#[cfg(target_os = "linux")]
const fn is_no(error: &ashpd::Error) -> bool {
    matches!(
        error,
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled)
    )
}

/// The address of the picture's file. `asking` lets the user pick what to take.
#[cfg(target_os = "linux")]
async fn ask_portal(asking: bool) -> ashpd::Result<String> {
    let shot = ashpd::desktop::screenshot::Screenshot::request()
        .interactive(asking)
        .modal(true)
        .send()
        .await?
        .response()?;
    Ok(shot.uri().as_str().to_owned())
}

/// No portal here.
///
/// # Errors
/// None; the same shape as on Linux.
#[cfg(not(target_os = "linux"))]
#[allow(clippy::unused_async, reason = "same shape as on Linux")]
pub async fn take_screenshot(_limit: u64) -> Result<Option<DraftAttachment>, ClientPortError> {
    Ok(None)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use ashpd::desktop::ResponseError;

    use super::*;

    #[test]
    fn only_closing_it_counts_as_a_no() {
        assert!(is_no(&ashpd::Error::Response(ResponseError::Cancelled)));
        assert!(!is_no(&ashpd::Error::Response(ResponseError::Other)));
    }
}
