//! Finding people in the homeserver's user directory.

use std::cmp::Reverse;
use std::collections::HashMap;

use futures_util::StreamExt;
use futures_util::future::join;
use futures_util::stream;
use matrix_sdk::Room;
use matrix_sdk::RoomMemberships;
use matrix_sdk::room::RoomMember;
use matrix_sdk::ruma::OwnedUserId;
use matrix_sdk::ruma::UserId;

use serde_json::Value;

use crate::SignedIn;
use crate::profile::fetch_profile;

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
/// room with the account or are in a public one. So when `term` can be a username, whoever has
/// it on the account's own homeserver is found too, by their profile.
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
    let search = signed_in.client.search_users(term, u64::from(limit));
    let (found, named) = join(search, by_username(signed_in, term)).await;
    let found = found.map_err(FindPeopleError)?;
    tracing::info!(
        count = found.results.len(),
        username = named.is_some(),
        "user directory searched"
    );
    let mut people: Vec<FoundUser> = found
        .results
        .into_iter()
        .map(|user| FoundUser {
            user_id: user.user_id.to_string(),
            display_name: user.display_name,
            avatar: user.avatar_url.map(|uri| uri.to_string()),
        })
        .collect();
    if let Some(named) = named.filter(|named| people.iter().all(|p| p.user_id != named.user_id)) {
        people.insert(0, named);
    }
    Ok(people)
}

/// Whoever has the username `term` on the account's homeserver.
async fn by_username(signed_in: &SignedIn, term: &str) -> Option<FoundUser> {
    let username = term.strip_prefix('@').unwrap_or(term).to_lowercase();
    let allowed = |c: char| c.is_ascii_alphanumeric() || "._=-/+".contains(c);
    if username.is_empty() || !username.chars().all(allowed) {
        return None;
    }
    let server = signed_in.client.user_id()?.server_name();
    let user_id = UserId::parse(format!("@{username}:{server}")).ok()?;
    match fetch_profile(signed_in, user_id.as_str()).await {
        Ok(fields) => {
            let text = |key| fields.get(key).and_then(Value::as_str).map(ToOwned::to_owned);
            Some(FoundUser {
                user_id: user_id.to_string(),
                display_name: text("displayname"),
                avatar: text("avatar_url"),
            })
        }
        Err(error) => {
            // Mostly that nobody has it.
            tracing::debug!(%error, "no profile for the text as a username");
            None
        }
    }
}

/// The people this device knows: those the account has direct chats with, the one with the newest
/// message first, then those in the other rooms it is in, unless a room is a crowd.
///
/// Sync names few of a room's members. With `fetch` the homeserver is first asked for the
/// members of the small rooms where some are missing. Without it nothing is sent.
///
/// A bot that keeps a room going, such as a bridge's, is not one of them.
/// Someone the store cannot tell about is there by their user id alone.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "people.known", skip_all, fields(session_id = %signed_in.session_id, fetch))]
pub async fn known_people(signed_in: &SignedIn, fetch: bool) -> Vec<FoundUser> {
    let mut rooms = signed_in.client.joined_rooms();
    rooms.sort_by_cached_key(|room| {
        let direct = room.direct_targets_length() > 0;
        (!direct, Reverse(room.latest_event_timestamp()))
    });
    if fetch {
        fetch_members(&rooms).await;
    }
    let mut people = People::default();
    for room in rooms {
        let bots = room.service_members().unwrap_or_default();
        for target in room.direct_targets() {
            let Some(user_id) = target.as_user_id().filter(|id| !bots.contains(*id)) else {
                continue;
            };
            let member = room
                .get_member_no_sync(user_id)
                .await
                .unwrap_or_else(|error| {
                    tracing::debug!(%error, "cannot read who a direct chat is with");
                    None
                });
            people.add(user_id, member.as_ref());
        }
        if room.active_members_count() > CROWD {
            continue;
        }
        match room.members_no_sync(RoomMemberships::JOIN).await {
            Ok(members) => {
                for member in members {
                    if !bots.contains(member.user_id()) {
                        people.add(member.user_id(), Some(&member));
                    }
                }
            }
            Err(error) => tracing::debug!(%error, "cannot read who is in a room"),
        }
    }
    tracing::debug!(count = people.found.len(), "known people read");
    people.found
}

/// The most members a room can have for them to count as people the account knows.
const CROWD: u64 = 500;

/// The most members a room can have for them to be asked for, only to find people.
const SMALL: u64 = 100;

/// How many rooms' members are asked for each time, and how many at once.
const FETCHED: usize = 20;
const AT_ONCE: usize = 4;

/// Ask the homeserver for the members of the first of `rooms` that are small and miss some.
async fn fetch_members(rooms: &[Room]) {
    let missing = rooms
        .iter()
        .filter(|room| !room.are_members_synced() && room.active_members_count() <= SMALL)
        .take(FETCHED);
    stream::iter(missing)
        .for_each_concurrent(AT_ONCE, |room| async move {
            if let Err(error) = room.sync_members().await {
                tracing::debug!(%error, "cannot ask who is in a room");
            }
        })
        .await;
}

/// People in the order they were first added, each once.
#[derive(Default)]
struct People {
    found: Vec<FoundUser>,
    places: HashMap<OwnedUserId, usize>,
}

impl People {
    /// Add `user_id` as `member` has them. One who is there already only gets the name or
    /// picture that was missing.
    fn add(&mut self, user_id: &UserId, member: Option<&RoomMember>) {
        let name = member.and_then(|member| member.display_name().map(ToOwned::to_owned));
        let avatar = member.and_then(|member| member.avatar_url().map(ToString::to_string));
        let known = self
            .places
            .get(user_id)
            .and_then(|place| self.found.get_mut(*place));
        if let Some(known) = known {
            known.display_name = known.display_name.take().or(name);
            known.avatar = known.avatar.take().or(avatar);
            return;
        }
        self.places.insert(user_id.to_owned(), self.found.len());
        self.found.push(FoundUser {
            user_id: user_id.to_string(),
            display_name: name,
            avatar,
        });
    }
}
