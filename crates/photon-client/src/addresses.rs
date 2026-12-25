//! A room's addresses and its place in the homeserver's room directory.
//!
//! The homeserver is asked each time: the room's own list goes to its members, but the server's
//! list and the directory do not.

use std::collections::BTreeSet;

use matrix_sdk::ruma::api::client::directory::{get_room_visibility, set_room_visibility};
use matrix_sdk::ruma::api::client::room::{Visibility, aliases};
use matrix_sdk::ruma::api::client::state::get_state_event_for_key;
use matrix_sdk::ruma::api::error::ErrorKind;
use matrix_sdk::ruma::events::StateEventType;
use matrix_sdk::ruma::events::room::canonical_alias::RoomCanonicalAliasEventContent;
use matrix_sdk::ruma::{OwnedRoomAliasId, RoomAliasId, RoomId};
use matrix_sdk::{HttpError, Room};

use crate::SignedIn;

/// A room's addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomAddresses {
    pub main: Option<String>,
    /// The others, sorted.
    pub others: Vec<String>,
    /// The account's homeserver lists the room for anyone to find.
    pub listed: bool,
}

/// One change to a room's addresses, each a whole one: `#name:server`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressEdit {
    /// The main address of a room without one.
    Add(String),
    Remove(String),
    MakeMain(String),
    List(bool),
}

/// How a change to a room's addresses ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressChange {
    Made,
    /// A room already has the address to add.
    Taken,
    /// The homeserver does not let the account do that, such as one that lists no rooms.
    Refused,
}

/// Why a room's addresses were not read or changed.
#[derive(Debug, thiserror::Error)]
pub enum AddressError {
    #[error("{room_id} is not a room this account knows")]
    UnknownRoom { room_id: String },
    #[error("that is not a room address")]
    BadAddress,
    #[error("the homeserver did not answer or refused")]
    Request(#[source] matrix_sdk::Error),
}

impl AddressError {
    /// The homeserver answered that the account may not do that.
    fn is_refusal(&self) -> bool {
        matches!(self, Self::Request(error) if error
            .as_client_api_error()
            .is_some_and(|error| error.status_code.as_u16() == 403))
    }
}

impl From<HttpError> for AddressError {
    fn from(source: HttpError) -> Self {
        Self::Request(source.into())
    }
}

fn room_of(signed_in: &SignedIn, room_id: &str) -> Result<Room, AddressError> {
    RoomId::parse(room_id)
        .ok()
        .and_then(|id| signed_in.client.get_room(&id))
        .ok_or_else(|| AddressError::UnknownRoom {
            room_id: room_id.to_owned(),
        })
}

/// The addresses the room itself names, from the homeserver, as another client may just have
/// changed them.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn named(room: &Room) -> Result<RoomCanonicalAliasEventContent, AddressError> {
    let request = get_state_event_for_key::v3::Request::new(
        room.room_id().to_owned(),
        StateEventType::RoomCanonicalAlias,
        String::new(),
    );
    match room.client().send(request).await {
        Ok(response) => serde_json::from_str(response.event_or_content.get())
            .map_err(|error| AddressError::Request(error.into())),
        Err(error) if matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) => {
            Ok(RoomCanonicalAliasEventContent::new())
        }
        Err(error) => Err(error.into()),
    }
}

/// The addresses of `room_id`.
///
/// # Errors
/// [`AddressError::UnknownRoom`] for a room this account does not know;
/// [`AddressError::Request`] when the homeserver cannot be asked.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.addresses", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn room_addresses(
    signed_in: &SignedIn,
    room_id: &str,
) -> Result<RoomAddresses, AddressError> {
    let room = room_of(signed_in, room_id)?;
    let named = named(&room).await?;
    let client = room.client();
    let on_server = client
        .send(aliases::v3::Request::new(room.room_id().to_owned()))
        .await?
        .aliases;
    let directory = get_room_visibility::v3::Request::new(room.room_id().to_owned());
    let listed = client.send(directory).await?.visibility == Visibility::Public;
    let others: BTreeSet<String> = named
        .alt_aliases
        .iter()
        .chain(&on_server)
        .filter(|address| Some(*address) != named.alias.as_ref())
        .map(ToString::to_string)
        .collect();
    Ok(RoomAddresses {
        main: named.alias.map(|address| address.to_string()),
        others: others.into_iter().collect(),
        listed,
    })
}

/// Make `edit` to the addresses of `room_id`.
///
/// # Errors
/// [`AddressError::UnknownRoom`] and [`AddressError::BadAddress`] before anything is sent;
/// [`AddressError::Request`] when the homeserver refuses or cannot be reached.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
#[tracing::instrument(name = "room.change_addresses", skip_all, fields(session_id = %signed_in.session_id, room_id))]
pub async fn change_addresses(
    signed_in: &SignedIn,
    room_id: &str,
    edit: AddressEdit,
) -> Result<AddressChange, AddressError> {
    match make(signed_in, room_id, edit).await {
        Err(error) if error.is_refusal() => {
            tracing::warn!(%error, "the homeserver does not allow the change");
            Ok(AddressChange::Refused)
        }
        made => made,
    }
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn make(
    signed_in: &SignedIn,
    room_id: &str,
    edit: AddressEdit,
) -> Result<AddressChange, AddressError> {
    let room = room_of(signed_in, room_id)?;
    let client = room.client();
    match edit {
        AddressEdit::List(listed) => {
            let visibility = if listed {
                Visibility::Public
            } else {
                Visibility::Private
            };
            let request =
                set_room_visibility::v3::Request::new(room.room_id().to_owned(), visibility);
            client.send(request).await?;
        }
        AddressEdit::Add(address) => {
            let address = parse(&address)?;
            if let Err(error) = client.create_room_alias(&address, room.room_id()).await {
                let taken = error
                    .as_client_api_error()
                    .is_some_and(|error| error.status_code.as_u16() == 409);
                if taken {
                    return Ok(AddressChange::Taken);
                }
                return Err(error.into());
            }
            let named = named(&room).await?;
            name(&room, with(named, address)).await?;
        }
        AddressEdit::MakeMain(address) => {
            let address = parse(&address)?;
            let named = named(&room).await?;
            name(&room, led_by(named, address)).await?;
        }
        AddressEdit::Remove(address) => {
            let address = parse(&address)?;
            let named = named(&room).await?;
            // The room stops naming it first, so it never names an address that leads nowhere.
            if named.alias.as_ref() == Some(&address) || named.alt_aliases.contains(&address) {
                name(&room, without(named, &address)).await?;
            }
            if address.server_name() == room.own_user_id().server_name() {
                match client.remove_room_alias(&address).await {
                    Err(error)
                        if !matches!(error.client_api_error_kind(), Some(ErrorKind::NotFound)) =>
                    {
                        return Err(error.into());
                    }
                    _ => {}
                }
            }
        }
    }
    tracing::info!("room addresses changed");
    Ok(AddressChange::Made)
}

fn parse(address: &str) -> Result<OwnedRoomAliasId, AddressError> {
    RoomAliasId::parse(address).map_err(|_| AddressError::BadAddress)
}

#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
async fn name(room: &Room, named: RoomCanonicalAliasEventContent) -> Result<(), AddressError> {
    room.privacy_settings()
        .update_canonical_alias(named.alias, named.alt_aliases)
        .await
        .map_err(AddressError::Request)
}

/// `named` and `address` too: as the main one, if there was none.
fn with(
    mut named: RoomCanonicalAliasEventContent,
    address: OwnedRoomAliasId,
) -> RoomCanonicalAliasEventContent {
    if named.alias.is_none() {
        named.alt_aliases.retain(|other| *other != address);
        named.alias = Some(address);
    } else if named.alias.as_ref() != Some(&address) && !named.alt_aliases.contains(&address) {
        named.alt_aliases.push(address);
    }
    named
}

/// `named` with `address` as the main one; the one before stays an address.
fn led_by(
    mut named: RoomCanonicalAliasEventContent,
    address: OwnedRoomAliasId,
) -> RoomCanonicalAliasEventContent {
    named.alt_aliases.retain(|other| *other != address);
    let before = named.alias.replace(address);
    if let Some(before) = before
        && named.alias.as_ref() != Some(&before)
        && !named.alt_aliases.contains(&before)
    {
        named.alt_aliases.push(before);
    }
    named
}

/// `named` without `address`.
fn without(
    mut named: RoomCanonicalAliasEventContent,
    address: &RoomAliasId,
) -> RoomCanonicalAliasEventContent {
    named.alias = named.alias.filter(|main| main != address);
    named.alt_aliases.retain(|other| other != address);
    named
}

#[cfg(test)]
mod tests {
    use matrix_sdk::ruma::{owned_room_alias_id, room_alias_id};

    use super::*;

    fn named(
        alias: Option<OwnedRoomAliasId>,
        alt: Vec<OwnedRoomAliasId>,
    ) -> RoomCanonicalAliasEventContent {
        let mut named = RoomCanonicalAliasEventContent::new();
        named.alias = alias;
        named.alt_aliases = alt;
        named
    }

    #[test]
    fn the_first_address_is_the_main_one_and_the_next_is_not() {
        let a = owned_room_alias_id!("#a:example.org");
        let b = owned_room_alias_id!("#b:example.org");
        let one = with(RoomCanonicalAliasEventContent::new(), a.clone());
        assert_eq!((&one.alias, one.alt_aliases.len()), (&Some(a.clone()), 0));
        let two = with(with(one, b.clone()), b.clone());
        assert_eq!((two.alias, two.alt_aliases), (Some(a), vec![b]));
    }

    #[test]
    fn a_new_main_address_keeps_the_one_before() {
        let a = owned_room_alias_id!("#a:example.org");
        let b = owned_room_alias_id!("#b:example.org");
        let now = led_by(named(Some(a.clone()), vec![b.clone()]), b.clone());
        assert_eq!((&now.alias, &now.alt_aliases), (&Some(b.clone()), &vec![a.clone()]));
        let again = led_by(now, b.clone());
        assert_eq!((again.alias, again.alt_aliases), (Some(b), vec![a]));
    }

    #[test]
    fn a_removed_address_leaves_the_others() {
        let a = owned_room_alias_id!("#a:example.org");
        let b = owned_room_alias_id!("#b:example.org");
        let both = named(Some(a.clone()), vec![b.clone()]);
        let left = without(both.clone(), room_alias_id!("#a:example.org"));
        assert_eq!((left.alias, left.alt_aliases), (None, vec![b]));
        let left = without(both, room_alias_id!("#b:example.org"));
        assert_eq!((left.alias, left.alt_aliases), (Some(a), vec![]));
    }
}
