//! People's profiles: every field their server returns for them (spec 018).
//!
//! Since Matrix 1.16 (MSC4133) a profile is an open set of JSON fields, so this returns them
//! all, unchecked. `photon-core` decides which it trusts.

use matrix_sdk::ruma::UserId;
use serde_json::{Map, Value};

use crate::SignedIn;

/// Why a profile was not read.
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("the profile could not be fetched")]
    Fetch(#[source] matrix_sdk::Error),
}

/// Every field of `user_id`'s profile, as their homeserver returns it.
///
/// # Errors
/// [`ProfileError::InvalidUserId`] for text that is not a user id; [`ProfileError::Fetch`]
/// when the server cannot be asked, or will not say (an unknown user, or one the server
/// keeps private).
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "profile.fetch", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn fetch_profile(
    signed_in: &SignedIn,
    user_id: &str,
) -> Result<Map<String, Value>, ProfileError> {
    let id = UserId::parse(user_id).map_err(|_| ProfileError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    let response = signed_in
        .client
        .account()
        .fetch_user_profile_of(&id)
        .await
        .map_err(ProfileError::Fetch)?;
    let fields: Map<String, Value> = response
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    tracing::debug!(fields = fields.len(), "profile read");
    Ok(fields)
}
