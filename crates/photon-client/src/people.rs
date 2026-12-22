//! Finding people in the homeserver's user directory.

use crate::SignedIn;

/// One person the user directory lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundUser {
    pub user_id: String,
    pub display_name: Option<String>,
    /// An `mxc://` URI.
    pub avatar: Option<String>,
}

/// The homeserver did not answer a search of its user directory.
#[derive(Debug, thiserror::Error)]
#[error("the homeserver did not search its user directory")]
pub struct FindPeopleError(#[source] matrix_sdk::HttpError);

/// The people whose name or user id matches `term`, best first, at most `limit`.
///
/// Which people the directory knows is the homeserver's choice; most know those who share a
/// room with the account or are in a public one.
///
/// # Errors
/// [`FindPeopleError`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
// The term is what the user typed, so it stays out of the span.
#[tracing::instrument(name = "people.find", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn find_people(
    signed_in: &SignedIn,
    term: &str,
    limit: u32,
) -> Result<Vec<FoundUser>, FindPeopleError> {
    let found = signed_in
        .client
        .search_users(term, u64::from(limit))
        .await
        .map_err(FindPeopleError)?;
    tracing::debug!(count = found.results.len(), "user directory searched");
    Ok(found
        .results
        .into_iter()
        .map(|user| FoundUser {
            user_id: user.user_id.to_string(),
            display_name: user.display_name,
            avatar: user.avatar_url.map(|uri| uri.to_string()),
        })
        .collect())
}
