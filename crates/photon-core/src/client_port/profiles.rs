//! People's profiles (spec 018).

#![allow(
    clippy::wildcard_imports,
    reason = "a feature trait shares the plain types and imports of the port module"
)]

use photon_platform::BoxFuture;
use serde_json::{Map, Value};

use super::*;

/// People's profiles.
/// Part of [`ClientPort`].
pub trait ProfilesPort {
    /// Every field of `user_id`'s profile, unchecked: [`crate::profile::Profile::from_fields`]
    /// reads them. Ports that cannot fetch profiles say so.
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        let _ = user_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading a profile",
            })
        })
    }

    /// The ids of the rooms this account and `user_id` have both joined, from what this
    /// device knows, never asking the server. Ports that cannot tell return none.
    fn mutual_rooms(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let _ = user_id;
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The name `user_id` goes by in `room_id`, from this device's store, or `None` when they
    /// set none there. Ports that cannot tell return none.
    fn room_name_of(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        let _ = (room_id, user_id);
        Box::pin(async { Ok(None) })
    }

    /// Set the signed-in user's own profile field `key` to `value`, or remove it for `None`.
    /// The core checks the value first. Ports that cannot save profiles say so.
    fn save_profile_field(
        &self,
        key: &'static str,
        value: Option<Value>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = (key, value);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Saving your profile",
            })
        })
    }

    /// Make the file `picture`, already known to be one, the signed-in user's own picture, or
    /// take their picture away for `None`. Ports that cannot say so.
    fn set_own_picture(
        &self,
        picture: Option<Vec<u8>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = picture;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing your picture",
            })
        })
    }

    /// `user_id`'s presence, asked of their server once. Ports that cannot read presence say so.
    fn fetch_presence(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<photon_client::SeenPresence, ClientPortError>> {
        let _ = user_id;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading a presence",
            })
        })
    }

    /// Set the signed-in user's presence; returns what was sent, which is online in place of
    /// busy on a server without busy presence. Ports that cannot set presence say so.
    fn set_presence(
        &self,
        presence: photon_client::OwnPresence,
    ) -> BoxFuture<'static, Result<photon_client::OwnPresence, ClientPortError>> {
        let _ = presence;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Setting your presence",
            })
        })
    }

    /// The people this device knows: those the account has direct chats with, the newest chat
    /// first, then those in its other rooms. With `fetch` the server is first asked who is in
    /// the small rooms, and without it never. Ports that cannot tell return none.
    fn known_people(
        &self,
        fetch: bool,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        let _ = fetch;
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The people the homeserver's directory finds for `term`, best first, at most `limit`.
    fn find_people(
        &self,
        term: String,
        limit: u32,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        let _ = (term, limit);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Finding people",
            })
        })
    }

    /// The ids of the account's friends, asked of the homeserver. Ports that cannot say so.
    fn friends(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading your friends",
            })
        })
    }

    /// Make `user_id` a friend, or no longer one; returns the ids of the friends then.
    fn set_friend(
        &self,
        user_id: String,
        friend: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let _ = (user_id, friend);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing your friends",
            })
        })
    }

    /// The ids of the people the account ignores, asked of the homeserver. Ports that cannot
    /// say so.
    fn ignored_people(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Reading who you ignore",
            })
        })
    }

    /// Ignore `user_id`, or stop ignoring them; returns the ids then ignored.
    fn set_ignored(
        &self,
        user_id: String,
        ignored: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        let _ = (user_id, ignored);
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing who you ignore",
            })
        })
    }

    /// Whether the account refuses every invite; `None` when its homeserver cannot. Ports that
    /// cannot tell answer the same.
    fn invites_blocked(&self) -> BoxFuture<'static, Result<Option<bool>, ClientPortError>> {
        Box::pin(async { Ok(None) })
    }

    /// Refuse every invite, or take them again.
    fn block_invites(&self, block: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = block;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing who may invite you",
            })
        })
    }

    /// Which pictures the account wants shown: what this device last knew, or when `ask` is set,
    /// what the homeserver says now. Ports that keep no choice show them all.
    fn show_media(
        &self,
        ask: bool,
    ) -> BoxFuture<'static, Result<photon_client::ShowMedia, ClientPortError>> {
        let _ = ask;
        Box::pin(async { Ok(photon_client::ShowMedia::Always) })
    }

    /// Choose which pictures the account wants shown.
    fn set_show_media(
        &self,
        choice: photon_client::ShowMedia,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        let _ = choice;
        Box::pin(async {
            Err(ClientPortError::Unsupported {
                operation: "Changing which pictures show",
            })
        })
    }
}

impl<T: ProfilesPort + ?Sized> ProfilesPort for std::sync::Arc<T> {
    fn fetch_profile(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Map<String, Value>, ClientPortError>> {
        (**self).fetch_profile(user_id)
    }

    fn mutual_rooms(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).mutual_rooms(user_id)
    }

    fn room_name_of(
        &self,
        room_id: String,
        user_id: String,
    ) -> BoxFuture<'static, Result<Option<String>, ClientPortError>> {
        (**self).room_name_of(room_id, user_id)
    }

    fn save_profile_field(
        &self,
        key: &'static str,
        value: Option<Value>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).save_profile_field(key, value)
    }

    fn set_own_picture(
        &self,
        picture: Option<Vec<u8>>,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_own_picture(picture)
    }

    fn set_presence(
        &self,
        presence: photon_client::OwnPresence,
    ) -> BoxFuture<'static, Result<photon_client::OwnPresence, ClientPortError>> {
        (**self).set_presence(presence)
    }

    fn fetch_presence(
        &self,
        user_id: String,
    ) -> BoxFuture<'static, Result<photon_client::SeenPresence, ClientPortError>> {
        (**self).fetch_presence(user_id)
    }

    fn find_people(
        &self,
        term: String,
        limit: u32,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        (**self).find_people(term, limit)
    }

    fn known_people(
        &self,
        fetch: bool,
    ) -> BoxFuture<'static, Result<Vec<photon_client::FoundUser>, ClientPortError>> {
        (**self).known_people(fetch)
    }

    fn friends(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).friends()
    }

    fn set_friend(
        &self,
        user_id: String,
        friend: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).set_friend(user_id, friend)
    }

    fn ignored_people(&self) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).ignored_people()
    }

    fn set_ignored(
        &self,
        user_id: String,
        ignored: bool,
    ) -> BoxFuture<'static, Result<Vec<String>, ClientPortError>> {
        (**self).set_ignored(user_id, ignored)
    }

    fn invites_blocked(&self) -> BoxFuture<'static, Result<Option<bool>, ClientPortError>> {
        (**self).invites_blocked()
    }

    fn block_invites(&self, block: bool) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).block_invites(block)
    }

    fn show_media(
        &self,
        ask: bool,
    ) -> BoxFuture<'static, Result<photon_client::ShowMedia, ClientPortError>> {
        (**self).show_media(ask)
    }

    fn set_show_media(
        &self,
        choice: photon_client::ShowMedia,
    ) -> BoxFuture<'static, Result<(), ClientPortError>> {
        (**self).set_show_media(choice)
    }
}
