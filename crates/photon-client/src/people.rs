//! Finding people in the homeserver's user directory.

use std::cmp::Reverse;
use std::collections::HashSet;

use matrix_sdk::RoomState;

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

/// The people the account has direct chats with, the one with the newest message first, from this
/// device's store.
///
/// A bot that keeps a chat going, such as a bridge's, is not one of them.
/// Someone the store cannot tell about is there by their user id alone.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "people.chat_partners", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn chat_partners(signed_in: &SignedIn) -> Vec<FoundUser> {
    let mut chats: Vec<_> = signed_in
        .client
        .rooms()
        .into_iter()
        .filter(|room| room.state() == RoomState::Joined && room.direct_targets_length() > 0)
        .collect();
    chats.sort_by_cached_key(|room| Reverse(room.latest_event_timestamp()));
    let mut seen = HashSet::new();
    let mut partners = Vec::new();
    for chat in chats {
        let bots = chat.service_members().unwrap_or_default();
        for target in chat.direct_targets() {
            let Some(user_id) = target.as_user_id().filter(|id| !bots.contains(*id)) else {
                continue;
            };
            if !seen.insert(user_id.to_owned()) {
                continue;
            }
            let member = chat
                .get_member_no_sync(user_id)
                .await
                .unwrap_or_else(|error| {
                    tracing::debug!(%error, "cannot read who a direct chat is with");
                    None
                });
            partners.push(FoundUser {
                user_id: user_id.to_string(),
                display_name: member
                    .as_ref()
                    .and_then(|member| member.display_name().map(ToOwned::to_owned)),
                avatar: member
                    .as_ref()
                    .and_then(|member| member.avatar_url().map(ToString::to_string)),
            });
        }
    }
    tracing::debug!(count = partners.len(), "chat partners read");
    partners
}
