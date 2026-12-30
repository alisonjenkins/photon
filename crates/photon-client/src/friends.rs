//! The people this account keeps as friends (backlog B109).
//!
//! Matrix has no friends, so the list is Photon's own account data: every device of the account
//! follows it, and nobody else is told who is on it.

use matrix_sdk::ruma::events::{AnyGlobalAccountDataEventContent, GlobalAccountDataEventType};
use matrix_sdk::ruma::serde::Raw;
use matrix_sdk::ruma::UserId;
use serde_json::{Map, Value};

use crate::SignedIn;

/// The account data that holds the list.
pub const FRIENDS: &str = photon_types::extension_name!("friends");

/// Where in it the people are, by their ids.
const PEOPLE: &str = "people";

/// Why the list was not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum FriendsError {
    #[error("{user_id} is not a Matrix user id")]
    InvalidUserId { user_id: String },
    #[error("nobody is their own friend")]
    OwnUserId,
    #[error("the homeserver did not answer")]
    Request(#[source] matrix_sdk::Error),
    #[error("the list of friends does not read")]
    Unreadable,
}

/// The ids of this account's friends, sorted.
///
/// # Errors
/// [`FriendsError::Request`] when the homeserver refuses or cannot be reached, and
/// [`FriendsError::Unreadable`] when what it keeps is not such a list.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "friends.read", skip_all, fields(session_id = %signed_in.session_id))]
pub async fn friends(signed_in: &SignedIn) -> Result<Vec<String>, FriendsError> {
    let mut list = fetch(signed_in).await?;
    Ok(ids(people(&mut list)?))
}

/// Make `user_id` a friend, or no longer one, and return the ids of the friends then, sorted.
///
/// # Errors
/// [`FriendsError::InvalidUserId`] and [`FriendsError::OwnUserId`] before anything is sent; the
/// rest as for [`friends`]. Nothing is changed when the list cannot be read.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "friends.set", skip_all, fields(session_id = %signed_in.session_id, friend))]
pub async fn set_friend(
    signed_in: &SignedIn,
    user_id: &str,
    friend: bool,
) -> Result<Vec<String>, FriendsError> {
    let user = UserId::parse(user_id).map_err(|_| FriendsError::InvalidUserId {
        user_id: user_id.to_owned(),
    })?;
    if signed_in.client.user_id() == Some(&*user) {
        return Err(FriendsError::OwnUserId);
    }
    // Read afresh: another device, or the last change, may be ahead of what sync brought.
    let mut list = fetch(signed_in).await?;
    let people = people(&mut list)?;
    let changed = if friend {
        let there = people.contains_key(user_id);
        people
            .entry(user_id)
            .or_insert_with(|| Value::Object(Map::new()));
        !there
    } else {
        people.remove(user_id).is_some()
    };
    let ids = ids(people);
    if changed {
        let content = Raw::new(&list)
            .map_err(|_| FriendsError::Unreadable)?
            .cast_unchecked::<AnyGlobalAccountDataEventContent>();
        signed_in
            .client
            .account()
            .set_account_data_raw(GlobalAccountDataEventType::from(FRIENDS), content)
            .await
            .map_err(FriendsError::Request)?;
        tracing::info!("changed who is a friend");
    }
    Ok(ids)
}

/// The account data as it is, so that what a newer Photon keeps in it stays.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn fetch(signed_in: &SignedIn) -> Result<Map<String, Value>, FriendsError> {
    signed_in
        .client
        .account()
        .fetch_account_data(GlobalAccountDataEventType::from(FRIENDS))
        .await
        .map_err(FriendsError::Request)?
        .map_or_else(
            || Ok(Map::new()),
            |list| {
                list.deserialize_as_unchecked::<Map<String, Value>>()
                    .map_err(|_| FriendsError::Unreadable)
            },
        )
}

/// The people of `list`, by id.
fn people(list: &mut Map<String, Value>) -> Result<&mut Map<String, Value>, FriendsError> {
    list.entry(PEOPLE)
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or(FriendsError::Unreadable)
}

fn ids(people: &Map<String, Value>) -> Vec<String> {
    let mut ids: Vec<String> = people.keys().cloned().collect();
    ids.sort_unstable();
    ids
}
