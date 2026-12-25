//! Fetching a large public file, such as the speech model (spec 021 B16).

use std::time::Duration;

use matrix_sdk::Client;

use crate::http::reason;

/// A file that is not here by now never comes. The client's own limit is for short answers.
const LONGEST: Duration = Duration::from_hours(2);

/// Why a file was not fetched.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DownloadError {
    #[error("{url} is no address")]
    Address { url: String },
    #[error("the server answered {status}")]
    Refused { status: u16 },
    #[error("{reason}")]
    Lost { reason: &'static str },
    #[error("it was stopped")]
    Stopped,
}

/// Hands the file at `url` to `take`, piece by piece, until that returns `false`. The request
/// says nothing of the account; it goes through the proxy the client uses.
///
/// # Errors
/// [`DownloadError`] when not all of it came, or `take` had enough.
#[tracing::instrument(name = "client.download", skip_all)]
pub async fn download(
    client: &Client,
    url: &str,
    mut take: impl FnMut(&[u8]) -> bool,
) -> Result<(), DownloadError> {
    let lost = |error: reqwest::Error| DownloadError::Lost {
        reason: reason(&error),
    };
    let address = url::Url::parse(url).map_err(|_| DownloadError::Address {
        url: url.to_owned(),
    })?;
    let http = client.http_client().raw();
    let answer = http.get(address).timeout(LONGEST).send().await;
    let mut answer = answer.map_err(lost)?;
    if !answer.status().is_success() {
        return Err(DownloadError::Refused {
            status: answer.status().as_u16(),
        });
    }
    while let Some(piece) = answer.chunk().await.map_err(lost)? {
        if !take(&piece) {
            return Err(DownloadError::Stopped);
        }
    }
    Ok(())
}
