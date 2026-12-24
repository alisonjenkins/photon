//! The people this account ignores (spec 021 S9).
//!
//! The list is account data, so every device follows it. The homeserver stops sending what an
//! ignored person writes and their invites; the SDK drops what it has kept of theirs once sync
//! brings the change.

use matrix_sdk::ruma::events::ignored_user_list::{IgnoredUser, IgnoredUserListEventContent};
use matrix_sdk::ruma::{OwnedUserId, UserId};

use crate::SignedIn;

/// Why the list was not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum IgnoreError {
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("nobody can ignore themselves")]
    OwnUserId,
    #[error("the homeserver did not answer")]
    Request(#[source] matrix_sdk::Error),
    #[error("the list of ignored people does not read")]
    Unreadable(#[source] serde_json::Error),
}

/// The ids of the people this account ignores, sorted.
///
/// # Errors
/// [`IgnoreError::Request`] when the homeserver refuses or cannot be reached, and
/// [`IgnoreError::Unreadable`] when what it keeps is not such a list.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "ignore.read", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn ignored_people(signed_in: &SignedIn) -> Result<Vec<String>, IgnoreError> {
    Ok(ids(&fetch(signed_in).await?))
}

/// Ignore `user_id`, or stop ignoring them, and return the ids then ignored, sorted.
///
/// # Errors
/// [`IgnoreError::InvalidUserId`] and [`IgnoreError::OwnUserId`] before anything is sent; the
/// rest as for [`ignored_people`]. Nothing is changed when the list cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "ignore.set", skip_all, fields(session_id = %signed_in.session_id, ignored))]
pub async fn set_ignored(
    signed_in: &SignedIn,
    user_id: &str,
    ignored: bool,
) -> Result<Vec<String>, IgnoreError> {
    let user = UserId::parse(user_id).map_err(|_| IgnoreError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    if signed_in.client.user_id() == Some(&*user) {
        return Err(IgnoreError::OwnUserId);
    }
    // Not the SDK's own ignore_user: it adds to the list sync last brought, so two changes in
    // quick succession would lose the first.
    let mut list = fetch(signed_in).await?;
    if change(&mut list, user, ignored) {
        signed_in
            .client
            .account()
            .set_account_data(list.clone())
            .await
            .map_err(IgnoreError::Request)?;
        tracing::info!("changed who is ignored");
    }
    Ok(ids(&list))
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn fetch(signed_in: &SignedIn) -> Result<IgnoredUserListEventContent, IgnoreError> {
    signed_in
        .client
        .account()
        .fetch_account_data_static::<IgnoredUserListEventContent>()
        .await
        .map_err(IgnoreError::Request)?
        .map(|list| list.deserialize())
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(IgnoreError::Unreadable)
}

/// Put `user` on the list or take them off; whether that changed it.
fn change(list: &mut IgnoredUserListEventContent, user: OwnedUserId, ignored: bool) -> bool {
    if ignored {
        list.ignored_users.insert(user, IgnoredUser::new()).is_none()
    } else {
        list.ignored_users.remove(&user).is_some()
    }
}

/// The ids on `list`, in its own order, which is sorted.
fn ids(list: &IgnoredUserListEventContent) -> Vec<String> {
    list.ignored_users.keys().map(ToString::to_string).collect()
}
